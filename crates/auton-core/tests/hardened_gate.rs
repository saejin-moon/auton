//! mutation-hardening tests for `auton-core`
//!
//! equivalent / unreachable mutants:
//! - m09 (`ids` `self.slots.len() >= u32::MAX as usize` -> `>`): allocating `u32::MAX` slots needs tens of gib
//! - m14 (`math` `lnf(k.max(1) as f32)` -> `lnf(k as f32)`): equivalent since `lnf(0.0) == lnf(1.0) == 0.0`
//! - m16 (`rng` `if p.is_nan() || p <= 0.0` -> `< 0.0`): equivalent since `next_f32()` is in `[0.0, 1.0)`

use auton_core::config::{ConfigError, ScaleConfig};
use auton_core::ids::{AgentMarker, PoolError, SlotPool};
use auton_core::rng::DetRng;
use auton_core::snapshot::{decode_snapshot, encode_snapshot, SnapshotError, SnapshotLimits};
use serde::Serialize;

#[derive(Serialize)]
struct RawSlot<T> {
    generation: u32,
    value: Option<T>,
}

#[derive(Serialize)]
struct RawSlotPool<T> {
    slots: Vec<RawSlot<T>>,
    free_list: Vec<u32>,
    live_count: usize,
}

/// m07: reject duplicate `free_list` index even when `free_list.len() + live_count == slots.len()`
#[test]
fn m07_slot_pool_validate_rejects_duplicate_free_list_index() {
    let raw = RawSlotPool::<u32> {
        slots: vec![
            RawSlot {
                generation: 1,
                value: None,
            },
            RawSlot {
                generation: 1,
                value: None,
            },
        ],
        free_list: vec![0, 0],
        live_count: 0,
    };
    let bytes = bincode::serialize(&raw).expect("serialize raw slot pool");
    let pool: SlotPool<AgentMarker, u32> =
        bincode::deserialize(&bytes).expect("deserialize raw slot pool");

    let err = pool
        .validate()
        .expect_err("duplicate free_list index must fail validation");
    assert!(
        matches!(err, PoolError::InvalidState(_)),
        "expected PoolError::InvalidState, got {err:?}"
    );
}

/// m08: reject desynced `live_count` even when counts still sum to `slots.len()`
#[test]
fn m08_slot_pool_validate_rejects_desynced_live_count() {
    let raw = RawSlotPool::<u32> {
        slots: vec![
            RawSlot {
                generation: 1,
                value: None,
            },
            RawSlot {
                generation: 1,
                value: None,
            },
        ],
        free_list: vec![0],
        live_count: 1,
    };
    let bytes = bincode::serialize(&raw).expect("serialize raw slot pool");
    let pool: SlotPool<AgentMarker, u32> =
        bincode::deserialize(&bytes).expect("deserialize raw slot pool");

    let err = pool
        .validate()
        .expect_err("desynced live_count must fail validation");
    assert!(
        matches!(err, PoolError::InvalidState(_)),
        "expected PoolError::InvalidState, got {err:?}"
    );
}

/// m15: rejection sampling avoids modulo bias
/// with `upper = 0xc000_0000`: unbiased gives p(v < 0x4000_0000) = 1/3 (~333/1000); biased gives ~1/2 (~500/1000)
#[test]
fn m15_gen_range_u32_avoids_modulo_bias() {
    let mut rng = DetRng::new(1, 2, 3);
    let upper = 0xC000_0000u32;
    let bucket_cutoff = 0x4000_0000u32;
    let samples = 1_000usize;

    let mut low_count = 0usize;
    for _ in 0..samples {
        let v = rng.gen_range_u32(upper).expect("upper > 0");
        assert!(v < upper);
        if v < bucket_cutoff {
            low_count += 1;
        }
    }

    assert!(
        low_count < 410,
        "low bucket count {low_count}/{samples} indicates modulo bias (expected ~333)"
    );
}

/// m19: `chunk_size == 2` allows `max_move <= 1`, rejects `2`
#[test]
fn m19_scale_config_accepts_chunk_size_two_boundary() {
    let valid = ScaleConfig {
        tile_meters: 4.0,
        chunk_size: 2,
        max_move_tiles_per_tick: 1,
    };
    assert!(valid.validate().is_ok());

    let invalid_move = ScaleConfig {
        tile_meters: 4.0,
        chunk_size: 2,
        max_move_tiles_per_tick: 2,
    };
    assert_eq!(
        invalid_move.validate(),
        Err(ConfigError::MoveExceedsHaloLimit {
            max_move: 2,
            limit: 1,
        })
    );
}

/// m26: accept `max_decompressed_bytes == exact_len`, reject `exact_len - 1`
#[test]
fn m26_decode_snapshot_exact_size_limit_boundary() {
    let value: Vec<u32> = vec![1, 2, 3, 4];
    let exact_len = bincode::serialized_size(&value).expect("serialized size");

    let mut buf = Vec::new();
    encode_snapshot(&mut buf, &value, 1).expect("encode snapshot");

    let decoded: Vec<u32> = decode_snapshot(
        &buf[..],
        SnapshotLimits {
            max_decompressed_bytes: exact_len,
        },
    )
    .expect("exact max_decompressed_bytes must be accepted");
    assert_eq!(decoded, value);

    let err = decode_snapshot::<Vec<u32>, _>(
        &buf[..],
        SnapshotLimits {
            max_decompressed_bytes: exact_len - 1,
        },
    )
    .expect_err("exact_len - 1 must be rejected");
    assert!(
        matches!(err, SnapshotError::PayloadTooLarge { limit } if limit == exact_len - 1),
        "expected PayloadTooLarge {{ limit: {} }}, got {err:?}",
        exact_len - 1
    );
}

/// m27: zstd decoder tries to parse trailing bytes as a second frame and errors before the eof check
#[test]
fn m27_decode_snapshot_rejects_trailing_bytes_after_zstd_frame() {
    let value: u64 = 42;
    let mut buf = Vec::new();
    encode_snapshot(&mut buf, &value, 1).expect("encode snapshot");
    buf.extend_from_slice(&[0xDE, 0xAD]);

    let err = decode_snapshot::<u64, _>(&buf[..], SnapshotLimits::default())
        .expect_err("trailing bytes after zstd frame must fail");
    assert!(
        matches!(err, SnapshotError::TrailingBytes | SnapshotError::Io(_)),
        "expected TrailingBytes or Io error for trailing bytes, got {err:?}"
    );
}

/// m29: frame header descriptor at `44 + 4` must set content_checksum_flag (`0x04`)
#[test]
fn m29_encode_snapshot_sets_zstd_content_checksum_flag() {
    let value: u64 = 12345;
    let mut buf = Vec::new();
    encode_snapshot(&mut buf, &value, 1).expect("encode snapshot");

    assert!(
        buf.len() > 44 + 4,
        "encoded snapshot too short to contain zstd frame header descriptor"
    );
    let descriptor = buf[44 + 4];
    assert_ne!(
        descriptor & 0x04,
        0,
        "expected zstd Content_Checksum_flag (0x04) set in descriptor {descriptor:#04x}"
    );
}
