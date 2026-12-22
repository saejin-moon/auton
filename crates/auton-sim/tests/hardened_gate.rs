//! Targeted regression tests for Stage 3B mutation-hardening (`auton-sim`).
//!
//! Mutant mapping:
//! - M2  (`world.rs:1029`): Reschedule dedup sort order (`(id, tick)` vs `(id, Reverse(tick))`).
//!       Documented below: the public `WorldSim` facade does not expose a way to inject
//!       duplicate pending wakes or inspect individual agents' scheduled wake ticks.
//! - M3  (`world.rs:370`): `WorldSim::new` zero-dimension guard (`||` vs `&&`).
//! - M4  (`world.rs:382`): `WorldSim::new` calling `config.validate()`.
//! - M6  (`archive.rs:81`): `decode_keyframe_zst` schema version validation.
//! - M7  (`archive.rs:98`): `ArchiveLimits::max_decompressed_bytes` exact-boundary check (`>` vs `>=`).
//! - M8  (`archive.rs:107`): `decode_keyframe_zst` trailing bytes after zstd stream.
//! - M9  (`archive.rs:112`): `decode_keyframe_zst` BLAKE3 digest verification.
//! - M10 (`archive.rs:129`): `decode_keyframe_zst` trailing bytes inside bincode payload.
//! - M12 (`provenance.rs:96`): `ProvenanceRing::with_start_id(_, _, 0)` clamping start ID to `1`.

use auton_core::{ProfileConfig, ScaleConfig, Tick};
use auton_sim::{
    ARCHIVE_SCHEMA_VERSION, ArchiveError, ArchiveLimits, DynamicWorldKeyframe, ProvenanceRing,
    SimError, WorldSim, decode_keyframe_zst, encode_keyframe_zst,
};
use std::io::Cursor;

fn sample_keyframe() -> DynamicWorldKeyframe {
    DynamicWorldKeyframe {
        config: ProfileConfig::research_default(42, 32),
        tick: Tick::new(7),
        grid_width: 32,
        grid_height: 32,
        payload: vec![1, 2, 3, 4, 5],
    }
}

fn build_framed_keyframe(magic: &[u8; 8], schema_version: u32, raw_payload: &[u8]) -> Vec<u8> {
    let digest = blake3::hash(raw_payload);
    let compressed =
        zstd::encode_all(Cursor::new(raw_payload), 0).expect("zstd compress sample payload");
    let mut out = Vec::with_capacity(44 + compressed.len());
    out.extend_from_slice(magic);
    out.extend_from_slice(&schema_version.to_le_bytes());
    out.extend_from_slice(digest.as_bytes());
    out.extend_from_slice(&compressed);
    out
}

// ---------------------------------------------------------------------------
// M2: reschedule dedup sort order
//
// `WorldSim` exposes no public method to inject duplicate reschedules for the
// same agent in the same tick or to inspect per-agent next-wake ticks.
// As a blind test-hardener without white-box access or a golden hash, M2 is
// not directly killable via the public API alone.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// M3: WorldSim::new rejects single zero dimension (|| vs &&)
// ---------------------------------------------------------------------------

#[test]
fn m3_world_sim_rejects_zero_width() {
    let mut cfg = ProfileConfig::research_default(1, 32);
    cfg.grid_width = 0;
    cfg.grid_height = 32;
    let err = WorldSim::new(cfg, 0).err().expect("zero width must fail");
    assert!(
        matches!(
            err,
            SimError::InvalidGridDimensions {
                width: 0,
                height: 32
            }
        ),
        "unexpected error for width=0, height=32: {err}"
    );
}

#[test]
fn m3_world_sim_rejects_zero_height() {
    let mut cfg = ProfileConfig::research_default(1, 32);
    cfg.grid_width = 32;
    cfg.grid_height = 0;
    let err = WorldSim::new(cfg, 0).err().expect("zero height must fail");
    assert!(
        matches!(
            err,
            SimError::InvalidGridDimensions {
                width: 32,
                height: 0
            }
        ),
        "unexpected error for width=32, height=0: {err}"
    );
}

#[test]
fn m3_world_sim_rejects_both_zero_dimensions() {
    let mut cfg = ProfileConfig::research_default(1, 32);
    cfg.grid_width = 0;
    cfg.grid_height = 0;
    let err = WorldSim::new(cfg, 0)
        .err()
        .expect("zero width and height must fail");
    assert!(
        matches!(
            err,
            SimError::InvalidGridDimensions {
                width: 0,
                height: 0
            }
        ),
        "unexpected error for width=0, height=0: {err}"
    );
}

// ---------------------------------------------------------------------------
// M4: WorldSim::new validates ScaleConfig via config.validate()
// ---------------------------------------------------------------------------

#[test]
fn m4_world_sim_rejects_negative_tile_meters() {
    let mut cfg = ProfileConfig::research_default(1, 32);
    cfg.scale = ScaleConfig {
        tile_meters: -1.0,
        chunk_size: 32,
        max_move_tiles_per_tick: 16,
    };
    let err = WorldSim::new(cfg, 0)
        .err()
        .expect("negative tile_meters must fail");
    assert!(
        matches!(err, SimError::Config(_)),
        "expected SimError::Config, got: {err}"
    );
}

#[test]
fn m4_world_sim_rejects_excessive_max_move_tiles() {
    let mut cfg = ProfileConfig::research_default(1, 32);
    cfg.scale = ScaleConfig {
        tile_meters: 4.0,
        chunk_size: 32,
        max_move_tiles_per_tick: 100,
    };
    let err = WorldSim::new(cfg, 0)
        .err()
        .expect("max_move_tiles_per_tick exceeding limit must fail");
    assert!(
        matches!(err, SimError::Config(_)),
        "expected SimError::Config, got: {err}"
    );
}

#[test]
fn m4_world_sim_rejects_chunk_size_below_two() {
    let mut cfg = ProfileConfig::research_default(1, 32);
    cfg.scale = ScaleConfig {
        tile_meters: 4.0,
        chunk_size: 1,
        max_move_tiles_per_tick: 0,
    };
    let err = WorldSim::new(cfg, 0)
        .err()
        .expect("chunk_size < 2 must fail");
    assert!(
        matches!(err, SimError::Config(_)),
        "expected SimError::Config, got: {err}"
    );
}

// ---------------------------------------------------------------------------
// M6: decode_keyframe_zst rejects wrong schema version
// ---------------------------------------------------------------------------

#[test]
fn m6_decode_keyframe_rejects_wrong_schema_version() {
    let kf = sample_keyframe();
    let mut framed = encode_keyframe_zst(&kf, 0).expect("encode valid keyframe");
    let bad_version = ARCHIVE_SCHEMA_VERSION.wrapping_add(1);
    framed[8..12].copy_from_slice(&bad_version.to_le_bytes());

    let err = decode_keyframe_zst(&framed, ArchiveLimits::default())
        .expect_err("wrong schema version must fail");
    assert!(
        matches!(
            err,
            ArchiveError::UnsupportedSchemaVersion {
                found,
                expected: ARCHIVE_SCHEMA_VERSION,
            } if found == bad_version
        ),
        "expected UnsupportedSchemaVersion, got: {err}"
    );
}

// ---------------------------------------------------------------------------
// M7: ArchiveLimits exact-boundary check (> vs >=)
// ---------------------------------------------------------------------------

#[test]
fn m7_decode_keyframe_respects_exact_decompression_limit_boundary() {
    let kf = sample_keyframe();
    let raw_len = bincode::serialize(&kf)
        .expect("serialize keyframe")
        .len();
    assert!(raw_len > 0);
    let framed = encode_keyframe_zst(&kf, 0).expect("encode valid keyframe");

    // Exact boundary: max_decompressed_bytes == raw_len must succeed.
    let decoded = decode_keyframe_zst(
        &framed,
        ArchiveLimits {
            max_decompressed_bytes: raw_len,
        },
    )
    .expect("exact decompression limit must succeed");
    assert_eq!(decoded.tick, kf.tick);
    assert_eq!(decoded.payload, kf.payload);

    // One byte below boundary: max_decompressed_bytes == raw_len - 1 must fail.
    let err = decode_keyframe_zst(
        &framed,
        ArchiveLimits {
            max_decompressed_bytes: raw_len - 1,
        },
    )
    .expect_err("one byte under limit must fail");
    assert!(
        matches!(
            err,
            ArchiveError::DecompressionLimitExceeded { limit_bytes } if limit_bytes == raw_len - 1
        ),
        "expected DecompressionLimitExceeded, got: {err}"
    );
}

// ---------------------------------------------------------------------------
// M8: decode_keyframe_zst rejects trailing bytes after zstd stream
// ---------------------------------------------------------------------------

#[test]
fn m8_decode_keyframe_rejects_trailing_bytes_after_zstd_stream() {
    let kf = sample_keyframe();
    let mut framed = encode_keyframe_zst(&kf, 0).expect("encode valid keyframe");
    framed.extend_from_slice(&[0xDE, 0xAD]);

    let err = decode_keyframe_zst(&framed, ArchiveLimits::default())
        .expect_err("trailing bytes after zstd stream must fail");
    assert!(
        matches!(
            err,
            ArchiveError::TrailingBytes { .. } | ArchiveError::Codec(_)
        ),
        "expected TrailingBytes or Codec error for trailing garbage after zstd stream, got: {err}"
    );
}

// ---------------------------------------------------------------------------
// M9: decode_keyframe_zst verifies BLAKE3 digest header
// ---------------------------------------------------------------------------

#[test]
fn m9_decode_keyframe_rejects_corrupted_blake3_digest() {
    let kf = sample_keyframe();
    let mut framed = encode_keyframe_zst(&kf, 0).expect("encode valid keyframe");
    // Flip a bit in the header's BLAKE3 digest (bytes[12..44]); zstd stream stays valid.
    framed[12] ^= 0x01;

    let err = decode_keyframe_zst(&framed, ArchiveLimits::default())
        .expect_err("corrupted BLAKE3 digest must fail");
    assert!(
        matches!(err, ArchiveError::ChecksumMismatch),
        "expected ChecksumMismatch, got: {err}"
    );
}

// ---------------------------------------------------------------------------
// M10: decode_keyframe_zst rejects trailing bytes inside bincode payload
// ---------------------------------------------------------------------------

#[test]
fn m10_decode_keyframe_rejects_trailing_bytes_inside_bincode_payload() {
    let kf = sample_keyframe();
    let valid_framed = encode_keyframe_zst(&kf, 0).expect("encode valid keyframe");
    let magic: [u8; 8] = valid_framed[0..8].try_into().expect("8-byte magic");

    let mut raw_payload = bincode::serialize(&kf).expect("serialize keyframe");
    raw_payload.push(0x42);

    let framed = build_framed_keyframe(&magic, ARCHIVE_SCHEMA_VERSION, &raw_payload);
    let err = decode_keyframe_zst(&framed, ArchiveLimits::default())
        .expect_err("trailing byte inside bincode payload must fail");
    assert!(
        matches!(err, ArchiveError::TrailingBytes { .. }),
        "expected TrailingBytes, got: {err}"
    );
}

// ---------------------------------------------------------------------------
// M12: ProvenanceRing::with_start_id clamps 0 to 1
// ---------------------------------------------------------------------------

#[test]
fn m12_provenance_ring_with_start_id_zero_clamps_to_one() {
    let mut ring = ProvenanceRing::with_start_id(16, None, 0);
    let first_id = ring
        .record(Tick::new(1), 10, 1, 20, 0)
        .expect("record first edge");
    assert_eq!(first_id, 1, "start_edge_id=0 must clamp to 1");

    let second_id = ring
        .record(Tick::new(2), 10, 2, 21, first_id)
        .expect("record second edge");
    assert_eq!(second_id, 2);
}

#[test]
fn m12_provenance_ring_with_start_id_nonzero_preserved() {
    let mut ring = ProvenanceRing::with_start_id(16, None, 42);
    let first_id = ring
        .record(Tick::new(1), 10, 1, 20, 0)
        .expect("record first edge");
    assert_eq!(first_id, 42);
}
