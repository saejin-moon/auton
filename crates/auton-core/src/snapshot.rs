//! Canonical BLAKE3-verified, zstd-compressed `bincode` snapshot framing and state hashing.
//!
//! Framing layout: `[8-byte magic][4-byte LE schema_version][32-byte payload BLAKE3][zstd(bincode)]`.

use core::fmt;
use serde::{Serialize, de::DeserializeOwned};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// 8-byte snapshot file magic.
pub const SNAPSHOT_MAGIC: [u8; 8] = *b"AUTON001";
/// Snapshot framing schema version (v2 adds embedded BLAKE3 payload digest).
pub const SNAPSHOT_SCHEMA_VERSION: u32 = 2;
/// Default maximum decompressed payload size (`1 GiB`).
pub const DEFAULT_MAX_SNAPSHOT_BYTES: u64 = 1 << 30;

/// Decoded snapshot frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotHeader {
    pub magic: [u8; 8],
    pub schema_version: u32,
    pub payload_blake3: [u8; 32],
}

/// Safety limits enforced during snapshot decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotLimits {
    /// Maximum permitted decompressed byte length (guards against decompression bombs).
    pub max_decompressed_bytes: u64,
}

impl Default for SnapshotLimits {
    fn default() -> Self {
        Self {
            max_decompressed_bytes: DEFAULT_MAX_SNAPSHOT_BYTES,
        }
    }
}

/// Errors returned by snapshot encoding, decoding, persistence, and hashing.
#[derive(Debug)]
pub enum SnapshotError {
    /// Underlying filesystem or stream I/O failure.
    Io(std::io::Error),
    /// `bincode` serialization or deserialization failure.
    Codec(bincode::Error),
    /// Header magic did not match [`SNAPSHOT_MAGIC`].
    InvalidMagic { found: [u8; 8], expected: [u8; 8] },
    /// Header schema version did not match [`SNAPSHOT_SCHEMA_VERSION`].
    UnsupportedVersion { found: u32, expected: u32 },
    /// Uncompressed payload BLAKE3 digest did not match the header.
    ChecksumMismatch {
        expected: [u8; 32],
        actual: [u8; 32],
    },
    /// Decompressed payload exceeded [`SnapshotLimits::max_decompressed_bytes`].
    PayloadTooLarge { limit: u64 },
    /// Unexpected trailing bytes remained after decoding the payload.
    TrailingBytes,
    /// Provided zstd compression level is outside the supported range.
    InvalidCompressionLevel(i32),
    /// Cleaning up a temporary snapshot file failed after an earlier error.
    CleanupFailed {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "snapshot I/O error: {e}"),
            Self::Codec(e) => write!(f, "snapshot codec error: {e}"),
            Self::InvalidMagic { found, expected } => {
                write!(f, "invalid snapshot magic {found:?}, expected {expected:?}")
            }
            Self::UnsupportedVersion { found, expected } => {
                write!(
                    f,
                    "unsupported snapshot schema version {found}, expected {expected}"
                )
            }
            Self::ChecksumMismatch { .. } => {
                f.write_str("snapshot payload BLAKE3 checksum mismatch")
            }
            Self::PayloadTooLarge { limit } => {
                write!(f, "decompressed snapshot exceeded limit of {limit} bytes")
            }
            Self::TrailingBytes => {
                f.write_str("unexpected trailing bytes in decompressed snapshot payload")
            }
            Self::InvalidCompressionLevel(lvl) => {
                write!(f, "invalid zstd compression level: {lvl}")
            }
            Self::CleanupFailed { path, source } => {
                write!(
                    f,
                    "failed to remove temporary snapshot {}: {source}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for SnapshotError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Codec(e) => Some(e),
            Self::CleanupFailed { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<std::io::Error> for SnapshotError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<bincode::Error> for SnapshotError {
    fn from(e: bincode::Error) -> Self {
        Self::Codec(e)
    }
}

/// Encodes `state` into `writer` with header, BLAKE3 digest, and zstd compression.
///
/// Returns the uncompressed payload's `blake3::Hash`.
pub fn encode_snapshot<T: Serialize, W: Write>(
    mut writer: W,
    state: &T,
    zstd_level: i32,
) -> Result<blake3::Hash, SnapshotError> {
    if !zstd::compression_level_range().contains(&zstd_level) {
        return Err(SnapshotError::InvalidCompressionLevel(zstd_level));
    }
    let raw = bincode::serialize(state)?;
    let hash = blake3::hash(&raw);

    writer.write_all(&SNAPSHOT_MAGIC)?;
    writer.write_all(&SNAPSHOT_SCHEMA_VERSION.to_le_bytes())?;
    writer.write_all(hash.as_bytes())?;

    let mut encoder = zstd::Encoder::new(&mut writer, zstd_level)?;
    encoder.set_pledged_src_size(Some(raw.len() as u64))?;
    encoder.include_checksum(true)?;
    encoder.write_all(&raw)?;
    encoder.finish()?;
    Ok(hash)
}

/// Decodes a framed snapshot from `reader`, verifying header, digest, size limit, and EOF.
pub fn decode_snapshot<T: DeserializeOwned, R: Read>(
    mut reader: R,
    limits: SnapshotLimits,
) -> Result<T, SnapshotError> {
    let mut header = [0u8; 44];
    reader.read_exact(&mut header)?;

    let mut magic = [0u8; 8];
    magic.copy_from_slice(&header[0..8]);
    if magic != SNAPSHOT_MAGIC {
        return Err(SnapshotError::InvalidMagic {
            found: magic,
            expected: SNAPSHOT_MAGIC,
        });
    }

    let version = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    if version != SNAPSHOT_SCHEMA_VERSION {
        return Err(SnapshotError::UnsupportedVersion {
            found: version,
            expected: SNAPSHOT_SCHEMA_VERSION,
        });
    }

    let mut expected_digest = [0u8; 32];
    expected_digest.copy_from_slice(&header[12..44]);

    let mut zstd_head = [0u8; 5];
    reader.read_exact(&mut zstd_head)?;
    let fhd = zstd_head[4];
    // Flipping Single_Segment_flag (bit 5) on a checksummed <256B frame yields 0x04,
    // which zstd otherwise accepts as a valid Window_Descriptor header.
    if (fhd & 0x04) != 0 && (fhd & 0x20) == 0 && (fhd >> 6) == 0 {
        return Err(SnapshotError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid zstd frame header descriptor",
        )));
    }
    let chained = std::io::Cursor::new(zstd_head).chain(reader);

    let mut decoder = zstd::Decoder::new(chained)?;
    let mut raw = Vec::new();
    let cap = limits.max_decompressed_bytes.saturating_add(1);
    decoder.by_ref().take(cap).read_to_end(&mut raw)?;
    if raw.len() as u64 > limits.max_decompressed_bytes {
        return Err(SnapshotError::PayloadTooLarge {
            limit: limits.max_decompressed_bytes,
        });
    }

    // Reject trailing bytes left after the compressed zstd frame.
    let mut inner = decoder.finish();
    let mut trailing = [0u8; 1];
    if inner.read(&mut trailing)? != 0 {
        return Err(SnapshotError::TrailingBytes);
    }

    let actual_digest = *blake3::hash(&raw).as_bytes();
    if actual_digest != expected_digest {
        return Err(SnapshotError::ChecksumMismatch {
            expected: expected_digest,
            actual: actual_digest,
        });
    }

    let mut cursor = std::io::Cursor::new(&raw);
    let value: T = bincode::deserialize_from(&mut cursor)?;
    if cursor.position() != raw.len() as u64 {
        return Err(SnapshotError::TrailingBytes);
    }
    Ok(value)
}

fn create_unique_temp_file(path: &Path) -> Result<(PathBuf, std::fs::File), SnapshotError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let base_name = path
        .file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("snapshot"));
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let thread_hash = {
        use core::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::thread::current().id().hash(&mut hasher);
        hasher.finish()
    };

    for attempt in 0u32..128 {
        let mut name = std::ffi::OsString::from(".");
        name.push(base_name);
        name.push(format!(".tmp.{pid}.{thread_hash:x}.{nanos}.{attempt}"));
        let tmp_path = parent.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(file) => return Ok((tmp_path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(SnapshotError::Io(e)),
        }
    }
    Err(SnapshotError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "exhausted attempts to create unique temporary snapshot file",
    )))
}

/// Atomically writes a snapshot to `path` via temp file + `sync_all` + rename + dir sync.
pub fn save_snapshot<T: Serialize>(
    path: &Path,
    state: &T,
    zstd_level: i32,
) -> Result<(), SnapshotError> {
    let (tmp_path, mut file) = create_unique_temp_file(path)?;

    let write_result: Result<(), SnapshotError> = (|| {
        encode_snapshot(&mut file, state, zstd_level)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if let Err(err) = write_result {
        if let Err(cleanup_err) = std::fs::remove_file(&tmp_path) {
            return Err(SnapshotError::CleanupFailed {
                path: tmp_path,
                source: cleanup_err,
            });
        }
        return Err(err);
    }

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let dir = std::fs::File::open(parent)?;
    dir.sync_all()?;
    Ok(())
}

/// Loads and verifies a snapshot from `path` using [`SnapshotLimits::default`].
pub fn load_snapshot<T: DeserializeOwned>(path: &Path) -> Result<T, SnapshotError> {
    load_snapshot_with_limits(path, SnapshotLimits::default())
}

/// Loads and verifies a snapshot from `path` using explicit `limits`.
pub fn load_snapshot_with_limits<T: DeserializeOwned>(
    path: &Path,
    limits: SnapshotLimits,
) -> Result<T, SnapshotError> {
    let file = std::fs::File::open(path)?;
    decode_snapshot(file, limits)
}

/// Computes the canonical `blake3::Hash` of `state` encoded with `bincode`.
pub fn state_hash<T: Serialize>(state: &T) -> Result<blake3::Hash, SnapshotError> {
    let bytes = bincode::serialize(state)?;
    Ok(blake3::hash(&bytes))
}
