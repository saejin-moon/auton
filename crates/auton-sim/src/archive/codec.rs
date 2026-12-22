//! Framed Zstd/BLAKE3 codec and content-addressed shard encoding/decoding.

use crate::world::WorldSimInner;
use crate::{
    ARCHIVE_SCHEMA_VERSION, ArchiveError, ArchiveLimits, CHUNKS_PER_SHARD, DEFAULT_IFRAME_INTERVAL,
    DynamicWorldKeyframe, EncodedShard, ShardData, ShardedYearPayload,
};
use serde::{Serialize, de::DeserializeOwned};
use std::io::{Cursor, Read, Write};

pub(crate) const KEYFRAME_MAGIC: [u8; 8] = *b"AUTONKF1";
pub(crate) const HEADER_MAGIC: [u8; 8] = *b"AUTONHD1";
pub(crate) const SHARD_MAGIC: [u8; 8] = *b"AUTONSH1";

pub(crate) const FRAME_HEADER_LEN: usize = 8 + 4 + 32; // magic + schema_version (LE u32) + blake3 (32B)

pub(crate) fn encode_framed_zst<T: Serialize>(
    magic: [u8; 8],
    value: &T,
    level: i32,
) -> Result<Vec<u8>, ArchiveError> {
    let raw = bincode::serialize(value).map_err(|e| ArchiveError::Codec(e.to_string()))?;
    let digest = blake3::hash(&raw);
    let mut out = Vec::with_capacity(FRAME_HEADER_LEN + raw.len().min(64 * 1024));
    out.extend_from_slice(&magic);
    out.extend_from_slice(&ARCHIVE_SCHEMA_VERSION.to_le_bytes());
    out.extend_from_slice(digest.as_bytes());
    let mut enc = zstd::Encoder::new(&mut out, level).map_err(ArchiveError::Io)?;
    enc.set_pledged_src_size(Some(raw.len() as u64))
        .map_err(ArchiveError::Io)?;
    enc.include_checksum(true).map_err(ArchiveError::Io)?;
    enc.write_all(&raw).map_err(ArchiveError::Io)?;
    enc.finish().map_err(ArchiveError::Io)?;
    Ok(out)
}

pub(crate) fn decode_framed_zst_raw(
    expected_magic: [u8; 8],
    bytes: &[u8],
    limits: ArchiveLimits,
) -> Result<Vec<u8>, ArchiveError> {
    if bytes.len() < FRAME_HEADER_LEN {
        return Err(ArchiveError::InvalidMagic);
    }
    if bytes[0..8] != expected_magic {
        return Err(ArchiveError::InvalidMagic);
    }
    let found_ver = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if found_ver != ARCHIVE_SCHEMA_VERSION {
        return Err(ArchiveError::UnsupportedSchemaVersion {
            found: found_ver,
            expected: ARCHIVE_SCHEMA_VERSION,
        });
    }
    let mut expected_hash = [0u8; 32];
    expected_hash.copy_from_slice(&bytes[12..44]);

    let mut dec = zstd::Decoder::new(Cursor::new(&bytes[FRAME_HEADER_LEN..]))
        .map_err(ArchiveError::Io)?;
    let cap = limits.max_decompressed_bytes.saturating_add(1) as u64;
    let mut raw = Vec::new();
    dec.by_ref()
        .take(cap)
        .read_to_end(&mut raw)
        .map_err(|e| ArchiveError::Codec(e.to_string()))?;
    if raw.len() > limits.max_decompressed_bytes {
        return Err(ArchiveError::DecompressionLimitExceeded {
            limit_bytes: limits.max_decompressed_bytes,
        });
    }

    let mut inner = dec.finish();
    let mut tail = Vec::new();
    inner.read_to_end(&mut tail).map_err(ArchiveError::Io)?;
    if !tail.is_empty() {
        return Err(ArchiveError::TrailingBytes { count: tail.len() });
    }

    let actual_hash = *blake3::hash(&raw).as_bytes();
    if actual_hash != expected_hash {
        return Err(ArchiveError::ChecksumMismatch);
    }

    Ok(raw)
}

pub(crate) fn decode_framed_zst<T: DeserializeOwned>(
    expected_magic: [u8; 8],
    bytes: &[u8],
    limits: ArchiveLimits,
) -> Result<T, ArchiveError> {
    let raw = decode_framed_zst_raw(expected_magic, bytes, limits)?;
    let mut cursor = Cursor::new(&raw);
    let value: T = bincode::deserialize_from(&mut cursor)
        .map_err(|e| ArchiveError::Codec(e.to_string()))?;
    let consumed = cursor.position() as usize;
    if consumed < raw.len() {
        return Err(ArchiveError::TrailingBytes {
            count: raw.len() - consumed,
        });
    }
    Ok(value)
}

pub fn encode_keyframe_zst_inner(
    kf: &DynamicWorldKeyframe,
    level: i32,
) -> Result<Vec<u8>, ArchiveError> {
    encode_framed_zst(KEYFRAME_MAGIC, kf, level)
}

pub fn decode_keyframe_zst_inner(
    bytes: &[u8],
    limits: ArchiveLimits,
) -> Result<DynamicWorldKeyframe, ArchiveError> {
    decode_framed_zst(KEYFRAME_MAGIC, bytes, limits)
}

pub(crate) fn encode_shard_raw(
    raw: &[u8],
    dict: Option<&[u8]>,
    level: i32,
) -> Result<Vec<u8>, ArchiveError> {
    let mut out = Vec::new();
    let mut enc = if let Some(d) = dict {
        zstd::Encoder::with_dictionary(&mut out, level, d).map_err(ArchiveError::Io)?
    } else {
        zstd::Encoder::new(&mut out, level).map_err(ArchiveError::Io)?
    };
    enc.set_pledged_src_size(Some(raw.len() as u64))
        .map_err(ArchiveError::Io)?;
    enc.include_checksum(true).map_err(ArchiveError::Io)?;
    enc.write_all(raw).map_err(ArchiveError::Io)?;
    enc.finish().map_err(ArchiveError::Io)?;
    Ok(out)
}

pub(crate) fn decode_shard_raw(
    zstd_blob: &[u8],
    dict: Option<&[u8]>,
    limits: ArchiveLimits,
) -> Result<Vec<u8>, ArchiveError> {
    let mut raw = Vec::new();
    let cap = limits.max_decompressed_bytes.saturating_add(1) as u64;
    if let Some(d) = dict {
        let mut dec = zstd::Decoder::with_dictionary(Cursor::new(zstd_blob), d)
            .map_err(ArchiveError::Io)?;
        dec.by_ref()
            .take(cap)
            .read_to_end(&mut raw)
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;
        if raw.len() > limits.max_decompressed_bytes {
            return Err(ArchiveError::DecompressionLimitExceeded {
                limit_bytes: limits.max_decompressed_bytes,
            });
        }
        let mut inner = dec.finish();
        let mut tail = Vec::new();
        inner.read_to_end(&mut tail).map_err(ArchiveError::Io)?;
        if !tail.is_empty() {
            return Err(ArchiveError::TrailingBytes { count: tail.len() });
        }
    } else {
        let mut dec = zstd::Decoder::new(Cursor::new(zstd_blob)).map_err(ArchiveError::Io)?;
        dec.by_ref()
            .take(cap)
            .read_to_end(&mut raw)
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;
        if raw.len() > limits.max_decompressed_bytes {
            return Err(ArchiveError::DecompressionLimitExceeded {
                limit_bytes: limits.max_decompressed_bytes,
            });
        }
        let mut inner = dec.finish();
        let mut tail = Vec::new();
        inner.read_to_end(&mut tail).map_err(ArchiveError::Io)?;
        if !tail.is_empty() {
            return Err(ArchiveError::TrailingBytes { count: tail.len() });
        }
    }
    Ok(raw)
}

/// Retains latest I-frame raw shard bytes for Zstd dictionary P-frame encoding and BLAKE3 dedup.
#[derive(Debug, Clone)]
pub struct IframeStateInner {
    pub interval: u32,
    base_year: Option<u32>,
    base_raw_shards: Vec<Vec<u8>>,
}

impl IframeStateInner {
    pub fn new(interval: u32) -> Self {
        Self {
            interval: if interval == 0 {
                DEFAULT_IFRAME_INTERVAL
            } else {
                interval
            },
            base_year: None,
            base_raw_shards: Vec::new(),
        }
    }
}

pub fn encode_sharded_year_inner(
    sim: &WorldSimInner,
    year: u32,
    iframe: &mut IframeStateInner,
    level: i32,
) -> Result<ShardedYearPayload, ArchiveError> {
    let (header, raw_shards) = sim.export_header_and_shards()?;
    let header_blob = encode_framed_zst(HEADER_MAGIC, &header, level)?;

    let need_iframe = iframe.base_year.is_none()
        || iframe.base_raw_shards.len() != raw_shards.len()
        || year.is_multiple_of(iframe.interval);

    let mut encoded_shards = Vec::with_capacity(raw_shards.len());
    if need_iframe {
        let mut new_base = Vec::with_capacity(raw_shards.len());
        for (shard_id, shard_payload) in raw_shards {
            let sd = ShardData {
                shard_id,
                start_chunk: shard_id.saturating_mul(CHUNKS_PER_SHARD as u32),
                payload: shard_payload,
            };
            let raw = bincode::serialize(&sd).map_err(|e| ArchiveError::Codec(e.to_string()))?;
            let content_hash = *blake3::hash(&raw).as_bytes();
            let mut framed = Vec::with_capacity(FRAME_HEADER_LEN + raw.len().min(64 * 1024));
            framed.extend_from_slice(&SHARD_MAGIC);
            framed.extend_from_slice(&ARCHIVE_SCHEMA_VERSION.to_le_bytes());
            framed.extend_from_slice(&content_hash);
            let zstd_body = encode_shard_raw(&raw, None, level)?;
            framed.extend_from_slice(&zstd_body);

            encoded_shards.push(EncodedShard {
                shard_id,
                is_delta: false,
                base_year: year,
                content_hash,
                raw_len: raw.len() as u32,
                zstd_blob: framed,
            });
            new_base.push(raw);
        }
        iframe.base_year = Some(year);
        iframe.base_raw_shards = new_base;
    } else {
        let base_year = iframe.base_year.unwrap_or(year);
        for (shard_id, shard_payload) in raw_shards {
            let sd = ShardData {
                shard_id,
                start_chunk: shard_id.saturating_mul(CHUNKS_PER_SHARD as u32),
                payload: shard_payload,
            };
            let raw = bincode::serialize(&sd).map_err(|e| ArchiveError::Codec(e.to_string()))?;
            let raw_hash = *blake3::hash(&raw).as_bytes();
            let base_raw = &iframe.base_raw_shards[shard_id as usize];
            let base_hash = *blake3::hash(base_raw).as_bytes();

            if raw_hash == base_hash {
                encoded_shards.push(EncodedShard {
                    shard_id,
                    is_delta: false,
                    base_year,
                    content_hash: raw_hash,
                    raw_len: raw.len() as u32,
                    zstd_blob: Vec::new(), // reuse base blob
                });
            } else {
                let mut kh = blake3::Hasher::new();
                kh.update(&base_year.to_le_bytes());
                kh.update(&raw_hash);
                let content_hash = *kh.finalize().as_bytes();

                let mut framed = Vec::with_capacity(FRAME_HEADER_LEN + raw.len().min(64 * 1024));
                framed.extend_from_slice(&SHARD_MAGIC);
                framed.extend_from_slice(&ARCHIVE_SCHEMA_VERSION.to_le_bytes());
                framed.extend_from_slice(&raw_hash);
                let zstd_body = encode_shard_raw(&raw, Some(base_raw), level)?;
                framed.extend_from_slice(&zstd_body);

                encoded_shards.push(EncodedShard {
                    shard_id,
                    is_delta: true,
                    base_year,
                    content_hash,
                    raw_len: raw.len() as u32,
                    zstd_blob: framed,
                });
            }
        }
    }

    Ok(ShardedYearPayload {
        header_blob,
        shards: encoded_shards,
    })
}
