//! Deterministic Zstd-compressed binary snapshots with atomic writes, version headers,
//! and Blake3 state hashing.

use serde::{Serialize, de::DeserializeOwned};
use std::fmt;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Snapshot magic header (`UNOSIM05`).
pub const SNAPSHOT_MAGIC: [u8; 8] = *b"UNOSIM05";
/// Binary schema version bumped on incompatible layout changes.
pub const SNAPSHOT_SCHEMA_VERSION: u32 = 5;

#[derive(Debug)]
pub enum SnapshotError {
    Io(std::io::Error),
    Codec(bincode::Error),
    InvalidHeader(String),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "snapshot I/O error: {e}"),
            Self::Codec(e) => write!(f, "snapshot codec error: {e}"),
            Self::InvalidHeader(msg) => write!(f, "snapshot header error: {msg}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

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

/// Serialize a simulation state atomically to a Zstd-compressed binary file with header.
pub fn save_snapshot<T: Serialize>(path: &Path, state: &T, zstd_level: i32) -> Result<(), SnapshotError> {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.tmp.{}.{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("snapshot"),
        std::process::id(),
        seq
    );
    let tmp_path = path.with_file_name(tmp_name);
    let write_res: Result<(), SnapshotError> = (|| {
        let file = File::create(&tmp_path)?;
        let mut writer = BufWriter::new(file);
        writer.write_all(&SNAPSHOT_MAGIC)?;
        writer.write_all(&SNAPSHOT_SCHEMA_VERSION.to_le_bytes())?;
        let mut encoder = zstd::Encoder::new(writer, zstd_level)?;
        bincode::serialize_into(&mut encoder, state)?;
        let mut inner = encoder.finish()?;
        inner.flush()?;
        inner.get_ref().sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }
    Ok(())
}

/// Deserialize a simulation state from a versioned Zstd-compressed binary file.
pub fn load_snapshot<T: DeserializeOwned>(path: &Path) -> Result<T, SnapshotError> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut magic = [0u8; 8];
    reader.read_exact(&mut magic)?;
    if magic != SNAPSHOT_MAGIC {
        return Err(SnapshotError::InvalidHeader(format!(
            "unexpected magic {:?}, expected {:?}",
            magic, SNAPSHOT_MAGIC
        )));
    }
    let mut ver_bytes = [0u8; 4];
    reader.read_exact(&mut ver_bytes)?;
    let ver = u32::from_le_bytes(ver_bytes);
    if ver != SNAPSHOT_SCHEMA_VERSION {
        return Err(SnapshotError::InvalidHeader(format!(
            "snapshot schema version {ver} != expected {SNAPSHOT_SCHEMA_VERSION}"
        )));
    }
    let decoder = zstd::Decoder::new(reader)?;
    let state = bincode::deserialize_from(decoder)?;
    Ok(state)
}

/// Compute a canonical Blake3 hash over deterministic `bincode`-serialized state.
pub fn state_hash<T: Serialize>(state: &T) -> Result<blake3::Hash, SnapshotError> {
    let mut hasher = blake3::Hasher::new();
    bincode::serialize_into(&mut hasher, state)?;
    Ok(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DetRng, Tick};
    use serde::Deserialize;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct DummyState {
        tick: Tick,
        vals: Vec<u64>,
    }

    #[test]
    fn snapshot_roundtrip_preserves_blake3_hash() {
        let mut rng = DetRng::new(99, 12, 1);
        let state = DummyState {
            tick: Tick(144),
            vals: (0..32).map(|_| rng.next_u64()).collect(),
        };
        let dir = std::env::temp_dir();
        let path = dir.join(format!("unosim_snap_test_{}.zst", std::process::id()));

        save_snapshot(&path, &state, 3).expect("save snapshot");
        let loaded: DummyState = load_snapshot(&path).expect("load snapshot");
        let _ = std::fs::remove_file(&path);

        assert_eq!(state, loaded);
        assert_eq!(
            state_hash(&state).expect("hash original"),
            state_hash(&loaded).expect("hash loaded")
        );
    }
}
