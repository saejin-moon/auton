//! Stage 1A Blind Example-Based Tests (EBT) for `auton-core`.
//!
//! Written strictly from `SPEC.md` and `crates/auton-core/src/lib.rs`.
//! Covers all six public modules: `time`, `ids`, `math`, `rng`, `config`, and `snapshot`.

use auton_core::config::{
    AblationConfig, ConfigError, ProfileConfig, ProfileKind, ScaleConfig,
};
use auton_core::ids::{AgentId, AgentMarker, GenId, PoolError, SlotPool};
use auton_core::math;
use auton_core::rng::{DetRng, RngError, fast_unit_f32, quick_hash, quick_unit_and_param};
use auton_core::snapshot::{
    DEFAULT_MAX_SNAPSHOT_BYTES, SNAPSHOT_MAGIC, SNAPSHOT_SCHEMA_VERSION, SnapshotError,
    SnapshotLimits, decode_snapshot, encode_snapshot, load_snapshot, load_snapshot_with_limits,
    save_snapshot, state_hash,
};
use auton_core::time::{
    DAYS_PER_YEAR, MINUTES_PER_TICK, TICKS_PER_DAY, TICKS_PER_HOUR, TICKS_PER_YEAR, Tick,
    TimeError,
};
use core::num::NonZeroU32;
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const NEG_ZERO_BITS: u32 = (-0.0f32).to_bits();

fn assert_finite_not_neg_zero(val: f32, ctx: &str) {
    assert!(val.is_finite(), "{ctx}: expected finite, got {val}");
    assert_ne!(
        val.to_bits(),
        NEG_ZERO_BITS,
        "{ctx}: expected canonical +0.0, got -0.0"
    );
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct TestState {
    tick: u64,
    label: String,
    values: Vec<i32>,
}

impl TestState {
    fn sample() -> Self {
        Self {
            tick: 12345,
            label: "auton-core-ebt".to_string(),
            values: vec![1, -2, 3, 42, -999, 0],
        }
    }
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("{prefix}_{pid}_{nanos}_{id}"));
        std::fs::create_dir_all(&path).expect("failed to create unique temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.path.exists() {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

// ============================================================================
// time
// ============================================================================

#[test]
fn time_constants_match_spec() {
    assert_eq!(MINUTES_PER_TICK, 10);
    assert_eq!(TICKS_PER_HOUR, 6);
    assert_eq!(TICKS_PER_DAY, 144);
    assert_eq!(DAYS_PER_YEAR, 365);
    assert_eq!(TICKS_PER_YEAR, 52_560);
    assert_eq!(TICKS_PER_YEAR, TICKS_PER_DAY * DAYS_PER_YEAR);
}

#[test]
fn time_tick_zero_max_and_transitions() {
    assert_eq!(Tick::ZERO.get(), 0);
    assert_eq!(Tick::MAX.get(), u64::MAX);
    assert_eq!(Tick::new(42).get(), 42);

    assert_eq!(Tick::ZERO.checked_next(), Ok(Tick::new(1)));
    assert_eq!(Tick::MAX.checked_next(), Err(TimeError::Overflow));

    assert_eq!(Tick::ZERO.saturating_next(), Tick::new(1));
    assert_eq!(Tick::MAX.saturating_next(), Tick::MAX);

    assert_eq!(Tick::new(10).checked_add(0), Ok(Tick::new(10)));
    assert_eq!(Tick::new(10).checked_add(32), Ok(Tick::new(42)));
    assert_eq!(Tick::new(u64::MAX - 5).checked_add(5), Ok(Tick::MAX));
    assert_eq!(
        Tick::new(u64::MAX - 5).checked_add(6),
        Err(TimeError::Overflow)
    );
    assert_eq!(Tick::MAX.checked_add(1), Err(TimeError::Overflow));
}

#[test]
fn time_boundaries_and_decomposition() {
    let t0 = Tick::ZERO;
    assert!(t0.is_hour_boundary());
    assert!(t0.is_day_boundary());
    assert!(t0.is_year_boundary());
    assert_eq!(t0.year(), 0);
    assert_eq!(t0.day_of_year(), 0);
    assert_eq!(t0.tick_of_day(), 0);

    let t1 = Tick::new(1);
    assert!(!t1.is_hour_boundary());
    assert!(!t1.is_day_boundary());
    assert!(!t1.is_year_boundary());
    assert_eq!(t1.tick_of_day(), 1);

    let t_hour = Tick::new(TICKS_PER_HOUR);
    assert!(t_hour.is_hour_boundary());
    assert!(!t_hour.is_day_boundary());
    assert!(!t_hour.is_year_boundary());

    let t_day = Tick::new(TICKS_PER_DAY);
    assert!(t_day.is_hour_boundary());
    assert!(t_day.is_day_boundary());
    assert!(!t_day.is_year_boundary());
    assert_eq!(t_day.year(), 0);
    assert_eq!(t_day.day_of_year(), 1);
    assert_eq!(t_day.tick_of_day(), 0);

    let t_year = Tick::new(TICKS_PER_YEAR);
    assert!(t_year.is_hour_boundary());
    assert!(t_year.is_day_boundary());
    assert!(t_year.is_year_boundary());
    assert_eq!(t_year.year(), 1);
    assert_eq!(t_year.day_of_year(), 0);
    assert_eq!(t_year.tick_of_day(), 0);

    let t_mixed = Tick::new(3 * TICKS_PER_YEAR + 200 * TICKS_PER_DAY + 77);
    assert_eq!(t_mixed.year(), 3);
    assert_eq!(t_mixed.day_of_year(), 200);
    assert_eq!(t_mixed.tick_of_day(), 77);
    assert_eq!(
        t_mixed.year() * TICKS_PER_YEAR + t_mixed.day_of_year() * TICKS_PER_DAY + t_mixed.tick_of_day(),
        t_mixed.get()
    );
}

// ============================================================================
// ids
// ============================================================================

#[derive(Serialize, Deserialize)]
struct RawSlot<T> {
    generation: u32,
    value: Option<T>,
}

#[derive(Serialize, Deserialize)]
struct RawSlotPool<T> {
    slots: Vec<RawSlot<T>>,
    free_list: Vec<u32>,
    live_count: usize,
}

#[test]
fn ids_gen_id_layout_construction_and_packing() {
    assert_eq!(core::mem::size_of::<Option<GenId<AgentMarker>>>(), 8);

    assert_eq!(
        GenId::<AgentMarker>::try_new(0, 0),
        Err(PoolError::ZeroGeneration)
    );
    assert_eq!(
        GenId::<AgentMarker>::try_new(123, 0),
        Err(PoolError::ZeroGeneration)
    );

    let id = GenId::<AgentMarker>::try_new(7, 42).expect("non-zero generation must succeed");
    assert_eq!(id.index(), 7);
    assert_eq!(id.generation().get(), 42);
    assert_eq!(id.to_u64(), (42u64 << 32) | 7u64);

    let nz = NonZeroU32::new(9).unwrap();
    let id2 = AgentId::from_non_zero(0x1234_5678, nz);
    assert_eq!(id2.index(), 0x1234_5678);
    assert_eq!(id2.generation(), nz);
    assert_eq!(id2.to_u64(), (9u64 << 32) | 0x1234_5678u64);
}

#[test]
fn ids_slot_pool_crud_and_stale_rejection() {
    let mut pool: SlotPool<AgentMarker, &str> = SlotPool::with_capacity(4);
    assert!(pool.is_empty());
    assert_eq!(pool.len(), 0);

    let a = pool.insert("alpha").unwrap();
    let b = pool.insert("beta").unwrap();
    let c = pool.insert("gamma").unwrap();

    assert!(!pool.is_empty());
    assert_eq!(pool.len(), 3);
    assert!(pool.contains(a));
    assert!(pool.contains(b));
    assert!(pool.contains(c));
    assert_eq!(pool.get(a), Some(&"alpha"));
    assert_eq!(pool.get(b), Some(&"beta"));

    if let Some(v) = pool.get_mut(b) {
        *v = "beta-updated";
    }
    assert_eq!(pool.get(b), Some(&"beta-updated"));

    assert_eq!(pool.remove(b), Ok(Some("beta-updated")));
    assert_eq!(pool.len(), 2);
    assert!(!pool.contains(b));
    assert_eq!(pool.get(b), None);
    assert_eq!(pool.get_mut(b), None);
    assert_eq!(pool.remove(b), Ok(None));

    // Reusing freed slot must assign a new generation and keep old ID stale.
    let d = pool.insert("delta").unwrap();
    assert_eq!(d.index(), b.index());
    assert_ne!(d.generation(), b.generation());
    assert!(!pool.contains(b));
    assert_eq!(pool.get(b), None);
    assert_eq!(pool.remove(b), Ok(None));
    assert!(pool.contains(d));
    assert_eq!(pool.get(d), Some(&"delta"));
    assert_eq!(pool.len(), 3);

    pool.validate().expect("live pool must validate");
}

#[test]
fn ids_slot_pool_iter_and_iter_mut_ascending_index() {
    let mut pool: SlotPool<AgentMarker, i32> = SlotPool::new();
    let id0 = pool.insert(10).unwrap();
    let id1 = pool.insert(20).unwrap();
    let id2 = pool.insert(30).unwrap();
    let id3 = pool.insert(40).unwrap();

    // Create holes and refill in non-sequential order.
    assert_eq!(pool.remove(id1), Ok(Some(20)));
    assert_eq!(pool.remove(id2), Ok(Some(30)));
    let _id2_new = pool.insert(200).unwrap();

    let indices: Vec<u32> = pool.iter().map(|(id, _)| id.index()).collect();
    assert!(indices.windows(2).all(|w| w[0] < w[1]), "iter must yield ascending indices");
    assert_eq!(indices.len(), 3);
    assert!(pool.contains(id0));
    assert!(pool.contains(id3));

    for (_, v) in pool.iter_mut() {
        *v += 1;
    }
    let vals: Vec<(u32, i32)> = pool.iter().map(|(id, &v)| (id.index(), v)).collect();
    assert!(vals.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(pool.get(id0), Some(&11));
    assert_eq!(pool.get(id3), Some(&41));
}

#[test]
fn ids_slot_pool_generation_exhaustion_leaves_slot_live() {
    let raw = RawSlotPool {
        slots: vec![RawSlot {
            generation: u32::MAX,
            value: Some(777u64),
        }],
        free_list: vec![],
        live_count: 1,
    };
    let bytes = bincode::serialize(&raw).unwrap();
    let mut pool: SlotPool<AgentMarker, u64> = bincode::deserialize(&bytes).unwrap();
    pool.validate().unwrap();

    let id = GenId::<AgentMarker>::try_new(0, u32::MAX).unwrap();
    assert_eq!(
        pool.remove(id),
        Err(PoolError::GenerationExhausted { index: 0 })
    );
    // Slot must remain live and unchanged.
    assert!(pool.contains(id));
    assert_eq!(pool.get(id), Some(&777u64));
    assert_eq!(pool.len(), 1);
}

#[test]
fn ids_slot_pool_validate_rejects_corrupt_states() {
    // Desynced live_count
    let bad_count = RawSlotPool {
        slots: vec![RawSlot {
            generation: 1,
            value: Some(1u32),
        }],
        free_list: vec![],
        live_count: 2,
    };
    let pool: SlotPool<AgentMarker, u32> =
        bincode::deserialize(&bincode::serialize(&bad_count).unwrap()).unwrap();
    assert!(matches!(pool.validate(), Err(PoolError::InvalidState(_))));

    // Out-of-bounds free_list entry
    let oob_free = RawSlotPool::<u32> {
        slots: vec![RawSlot {
            generation: 1,
            value: None,
        }],
        free_list: vec![5],
        live_count: 0,
    };
    let pool: SlotPool<AgentMarker, u32> =
        bincode::deserialize(&bincode::serialize(&oob_free).unwrap()).unwrap();
    assert!(matches!(pool.validate(), Err(PoolError::InvalidState(_))));

    // Duplicate free_list entry
    let dup_free = RawSlotPool::<u32> {
        slots: vec![RawSlot {
            generation: 1,
            value: None,
        }],
        free_list: vec![0, 0],
        live_count: 0,
    };
    let pool: SlotPool<AgentMarker, u32> =
        bincode::deserialize(&bincode::serialize(&dup_free).unwrap()).unwrap();
    assert!(matches!(pool.validate(), Err(PoolError::InvalidState(_))));

    // Zero generation slot
    let zero_gen = RawSlotPool {
        slots: vec![RawSlot {
            generation: 0,
            value: Some(1u32),
        }],
        free_list: vec![],
        live_count: 1,
    };
    let pool: SlotPool<AgentMarker, u32> =
        bincode::deserialize(&bincode::serialize(&zero_gen).unwrap()).unwrap();
    assert!(matches!(pool.validate(), Err(PoolError::InvalidState(_))));
}

// ============================================================================
// math
// ============================================================================

#[test]
fn math_sanitize_f32_canonicalizes_inputs_and_fallback() {
    assert_eq!(math::sanitize_f32(3.5, 1.0), 3.5);
    assert_finite_not_neg_zero(math::sanitize_f32(-0.0, 1.0), "sanitize(-0.0)");
    assert_eq!(math::sanitize_f32(-0.0, 1.0), 0.0);

    assert_eq!(math::sanitize_f32(f32::NAN, 2.5), 2.5);
    assert_eq!(math::sanitize_f32(f32::INFINITY, 2.5), 2.5);
    assert_eq!(math::sanitize_f32(f32::NEG_INFINITY, 2.5), 2.5);

    // Unsanitized fallback must canonicalize to +0.0.
    for bad_fb in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.0] {
        let out = math::sanitize_f32(f32::NAN, bad_fb);
        assert_finite_not_neg_zero(out, "sanitize bad fallback");
        assert_eq!(out, 0.0);
    }
}

#[test]
fn math_clamp_finite_edges() {
    assert_eq!(math::clamp_finite(5.0, 0.0, 10.0), 5.0);
    assert_eq!(math::clamp_finite(-2.0, 0.0, 10.0), 0.0);
    assert_eq!(math::clamp_finite(12.0, 0.0, 10.0), 10.0);

    // NaN or non-finite x returns sanitized lo.
    assert_eq!(math::clamp_finite(f32::NAN, 1.5, 9.0), 1.5);
    assert_eq!(math::clamp_finite(f32::INFINITY, 1.5, 9.0), 1.5);
    assert_eq!(math::clamp_finite(f32::NEG_INFINITY, 1.5, 9.0), 1.5);

    // Inverted bounds (lo > hi) returns sanitized lo.
    assert_eq!(math::clamp_finite(5.0, 10.0, 2.0), 10.0);

    // Non-finite bounds are sanitized without returning NaN/Inf/-0.0.
    assert_finite_not_neg_zero(
        math::clamp_finite(5.0, f32::NAN, 10.0),
        "clamp NaN lo",
    );
    assert_finite_not_neg_zero(
        math::clamp_finite(5.0, 1.0, f32::INFINITY),
        "clamp Inf hi",
    );
    assert_finite_not_neg_zero(
        math::clamp_finite(-0.0, -0.0, 1.0),
        "clamp -0.0",
    );
}

#[test]
fn math_lnf_u16_samples() {
    assert_eq!(math::lnf_u16(0), 0.0);
    assert_eq!(math::lnf_u16(1), 0.0);
    assert!((math::lnf_u16(2) - core::f32::consts::LN_2).abs() < 1e-5);
    assert!((math::lnf_u16(64) - 64.0f32.ln()).abs() < 1e-5);
    assert!((math::lnf_u16(u16::MAX) - (u16::MAX as f32).ln()).abs() < 1e-4);
    for k in [0u16, 1, 2, 64, u16::MAX] {
        assert_finite_not_neg_zero(math::lnf_u16(k), "lnf_u16");
    }
}

#[test]
fn math_total_functions_special_values_and_no_neg_zero() {
    assert_eq!(math::expf(0.0), 1.0);
    assert_eq!(math::exp2f_det(0.0), 1.0);
    assert_eq!(math::lnf(1.0), 0.0);
    assert_eq!(math::sqrtf(9.0), 3.0);
    assert_eq!(math::sinf(0.0), 0.0);
    assert_eq!(math::cosf(0.0), 1.0);
    assert_eq!(math::ln_1pf(0.0), 0.0);
    assert_eq!(math::powf(2.0, 3.0), 8.0);
    assert_eq!(math::cbrtf(27.0), 3.0);
    assert_eq!(math::atan2f(0.0, 1.0), 0.0);

    let specials = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -0.0,
        0.0,
        -1.0,
        1.0,
        f32::MIN_POSITIVE,
        f32::from_bits(1), // smallest positive subnormal
    ];

    for &x in &specials {
        assert_finite_not_neg_zero(math::sinf(x), "sinf");
        assert_finite_not_neg_zero(math::cosf(x), "cosf");
        assert_finite_not_neg_zero(math::expf(x), "expf");
        assert_finite_not_neg_zero(math::exp2f_det(x), "exp2f_det");
        assert_finite_not_neg_zero(math::lnf(x), "lnf");
        assert_finite_not_neg_zero(math::ln_1pf(x), "ln_1pf");
        assert_finite_not_neg_zero(math::cbrtf(x), "cbrtf");
        assert_finite_not_neg_zero(math::sqrtf(x), "sqrtf");
        for &y in &specials {
            assert_finite_not_neg_zero(math::powf(x, y), "powf");
            assert_finite_not_neg_zero(math::atan2f(y, x), "atan2f");
        }
    }
}

#[test]
fn math_checked_variants_domain_enforcement() {
    // checked_lnf
    assert_eq!(math::checked_lnf(0.0), None);
    assert_eq!(math::checked_lnf(-0.0), None);
    assert_eq!(math::checked_lnf(-1.0), None);
    assert_eq!(math::checked_lnf(f32::NAN), None);
    assert_eq!(math::checked_lnf(f32::INFINITY), None);
    assert_eq!(math::checked_lnf(1.0), Some(0.0));
    assert_finite_not_neg_zero(math::checked_lnf(1.0).unwrap(), "checked_lnf(1.0)");

    // checked_ln_1pf
    assert_eq!(math::checked_ln_1pf(-1.0), None);
    assert_eq!(math::checked_ln_1pf(-2.0), None);
    assert_eq!(math::checked_ln_1pf(f32::NAN), None);
    assert_eq!(math::checked_ln_1pf(f32::INFINITY), None);
    assert_eq!(math::checked_ln_1pf(0.0), Some(0.0));
    assert_finite_not_neg_zero(math::checked_ln_1pf(0.0).unwrap(), "checked_ln_1pf(0.0)");

    // checked_sqrtf
    assert_eq!(math::checked_sqrtf(-0.001), None);
    assert_eq!(math::checked_sqrtf(f32::NAN), None);
    assert_eq!(math::checked_sqrtf(f32::INFINITY), None);
    assert_eq!(math::checked_sqrtf(0.0), Some(0.0));
    assert_eq!(math::checked_sqrtf(-0.0), Some(0.0));
    assert_finite_not_neg_zero(math::checked_sqrtf(-0.0).unwrap(), "checked_sqrtf(-0.0)");
    assert_eq!(math::checked_sqrtf(9.0), Some(3.0));

    // checked_powf
    assert_eq!(math::checked_powf(f32::NAN, 2.0), None);
    assert_eq!(math::checked_powf(2.0, f32::NAN), None);
    assert_eq!(math::checked_powf(f32::INFINITY, 2.0), None);
    assert_eq!(math::checked_powf(2.0, f32::INFINITY), None);
    assert_eq!(math::checked_powf(1e30, 10.0), None); // overflow to Inf
    assert_eq!(math::checked_powf(2.0, 3.0), Some(8.0));
}

// ============================================================================
// rng
// ============================================================================

#[derive(Serialize, Deserialize)]
struct RawDetRng {
    key: [u32; 8],
    counter: u64,
    block_words: [u32; 16],
    word_idx: u8,
}

#[test]
fn rng_determinism_and_domain_separation() {
    let mut a = DetRng::new(0xDEAD_BEEF, 100, 1);
    let mut b = DetRng::new(0xDEAD_BEEF, 100, 1);
    let seq_a: Vec<u64> = (0..16).map(|_| a.next_u64()).collect();
    let seq_b: Vec<u64> = (0..16).map(|_| b.next_u64()).collect();
    assert_eq!(seq_a, seq_b);

    // 1-bit flip in seed, tick, or domain must diverge.
    let mut flip_seed = DetRng::new(0xDEAD_BEEF ^ 1, 100, 1);
    let mut flip_tick = DetRng::new(0xDEAD_BEEF, 100 ^ 1, 1);
    let mut flip_dom = DetRng::new(0xDEAD_BEEF, 100, 1 ^ 1);

    let seq_seed: Vec<u64> = (0..16).map(|_| flip_seed.next_u64()).collect();
    let seq_tick: Vec<u64> = (0..16).map(|_| flip_tick.next_u64()).collect();
    let seq_dom: Vec<u64> = (0..16).map(|_| flip_dom.next_u64()).collect();

    assert_ne!(seq_a, seq_seed);
    assert_ne!(seq_a, seq_tick);
    assert_ne!(seq_a, seq_dom);
}

#[test]
fn rng_fork_vs_derive_child() {
    // derive_child must not mutate parent and must be order-independent.
    let parent = DetRng::new(42, 7, 99);
    let parent_snapshot = parent.clone();

    let mut c1_first = parent.derive_child(1);
    let mut c2_first = parent.derive_child(2);
    assert_eq!(parent, parent_snapshot);

    let mut c2_second = parent.derive_child(2);
    let mut c1_second = parent.derive_child(1);
    assert_eq!(parent, parent_snapshot);

    assert_eq!(c1_first.next_u64(), c1_second.next_u64());
    assert_eq!(c2_first.next_u64(), c2_second.next_u64());

    // fork advances self and produces distinct children on repeated calls.
    let mut forker = DetRng::new(42, 7, 99);
    let mut f1 = forker.fork(1);
    let mut f2 = forker.fork(1);
    assert_ne!(forker.counter(), parent_snapshot.counter());
    assert_ne!(f1.next_u64(), f2.next_u64());
}

#[test]
fn rng_gen_range_and_gen_bool_edges() {
    let mut rng = DetRng::new(1, 2, 3);
    assert_eq!(rng.gen_range_u32(0), Err(RngError::ZeroUpperBound));
    assert_eq!(rng.gen_range_u32(1), Ok(0));

    for _ in 0..64 {
        let v = rng.gen_range_u32(17).unwrap();
        assert!(v < 17);
    }

    let mut b_rng = DetRng::new(11, 22, 33);
    assert!(!b_rng.gen_bool(f32::NAN));
    assert!(!b_rng.gen_bool(-1.0));
    assert!(!b_rng.gen_bool(0.0));
    assert!(b_rng.gen_bool(1.0));
    assert!(b_rng.gen_bool(f32::INFINITY));
}

#[test]
fn rng_validate_rejects_invalid_word_idx() {
    let valid = DetRng::new(9, 8, 7);
    valid.validate().expect("fresh DetRng must validate");

    let raw_invalid = RawDetRng {
        key: [1; 8],
        counter: 0,
        block_words: [0; 16],
        word_idx: 17,
    };
    let bytes = bincode::serialize(&raw_invalid).unwrap();
    let bad: DetRng = bincode::deserialize(&bytes).unwrap();
    assert_eq!(bad.validate(), Err(RngError::InvalidWordIndex { index: 17 }));
}

#[test]
fn rng_stateless_hash_helpers() {
    let h1 = quick_hash(10, 20, 30);
    let h2 = quick_hash(10, 20, 30);
    let h3 = quick_hash(10, 20, 31);
    assert_eq!(h1, h2);
    assert_ne!(h1, h3);

    for tag in 0..32u64 {
        let u = fast_unit_f32(10, 20, tag);
        assert!(u.is_finite() && (0.0..1.0).contains(&u), "fast_unit_f32 out of [0,1): {u}");

        let (qu, qp) = quick_unit_and_param(10, 20, tag);
        assert!(
            qu.is_finite() && (0.0..1.0).contains(&qu),
            "quick_unit_and_param u out of [0,1): {qu}"
        );
        assert!(qp < 8, "quick_unit_and_param p out of 0..8: {qp}");
    }
}

// ============================================================================
// config
// ============================================================================

#[test]
fn config_defaults_validate() {
    let scale = ScaleConfig::default();
    assert_eq!(scale.tile_meters, 4.0);
    assert_eq!(scale.chunk_size, 32);
    assert_eq!(scale.max_move_tiles_per_tick, 16);
    scale.validate().expect("default ScaleConfig must validate");

    let profile = ProfileConfig::research_default(42, 64);
    assert_eq!(profile.profile, ProfileKind::ResearchSweep);
    assert_eq!(profile.world_seed, 42);
    assert_eq!(profile.grid_width, 64);
    assert_eq!(profile.grid_height, 64);
    assert_eq!(profile.ablations, AblationConfig::default());
    profile
        .validate()
        .expect("research_default ProfileConfig must validate");
}

#[test]
fn config_scale_validation_rejects_invalid_values() {
    for bad_tile in [0.0f32, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let cfg = ScaleConfig {
            tile_meters: bad_tile,
            ..ScaleConfig::default()
        };
        assert!(
            matches!(cfg.validate(), Err(ConfigError::InvalidTileMeters(_))),
            "expected InvalidTileMeters for {bad_tile}"
        );
    }

    for bad_chunk in [0u16, 1] {
        let cfg = ScaleConfig {
            chunk_size: bad_chunk,
            max_move_tiles_per_tick: 0,
            ..ScaleConfig::default()
        };
        assert_eq!(cfg.validate(), Err(ConfigError::InvalidChunkSize(bad_chunk)));
    }

    // max_move > 16 when chunk_size >= 32
    let over_cap = ScaleConfig {
        tile_meters: 4.0,
        chunk_size: 64,
        max_move_tiles_per_tick: 17,
    };
    assert_eq!(
        over_cap.validate(),
        Err(ConfigError::MoveExceedsHaloLimit {
            max_move: 17,
            limit: 16,
        })
    );

    // max_move > chunk_size / 2 when chunk_size < 32
    let over_half = ScaleConfig {
        tile_meters: 4.0,
        chunk_size: 16,
        max_move_tiles_per_tick: 9,
    };
    assert_eq!(
        over_half.validate(),
        Err(ConfigError::MoveExceedsHaloLimit {
            max_move: 9,
            limit: 8,
        })
    );
}

#[test]
fn config_profile_rejects_zero_grid_dimensions() {
    let mut cfg = ProfileConfig::research_default(1, 32);
    cfg.grid_width = 0;
    assert_eq!(
        cfg.validate(),
        Err(ConfigError::InvalidGridDimensions {
            width: 0,
            height: 32,
        })
    );

    let mut cfg = ProfileConfig::research_default(1, 32);
    cfg.grid_height = 0;
    assert_eq!(
        cfg.validate(),
        Err(ConfigError::InvalidGridDimensions {
            width: 32,
            height: 0,
        })
    );
}

// ============================================================================
// snapshot
// ============================================================================

#[test]
fn snapshot_constants_and_stream_roundtrip() {
    assert_eq!(SNAPSHOT_MAGIC, *b"AUTON001");
    assert_eq!(SNAPSHOT_SCHEMA_VERSION, 2);
    assert_eq!(DEFAULT_MAX_SNAPSHOT_BYTES, 1 << 30);

    let state = TestState::sample();
    let expected_hash = state_hash(&state).unwrap();

    let mut buf = Vec::new();
    let encoded_hash = encode_snapshot(&mut buf, &state, 3).unwrap();
    assert_eq!(encoded_hash, expected_hash);

    let decoded: TestState =
        decode_snapshot(Cursor::new(&buf), SnapshotLimits::default()).unwrap();
    assert_eq!(decoded, state);
    assert_eq!(state_hash(&decoded).unwrap(), expected_hash);
}

#[test]
fn snapshot_rejects_empty_and_truncated_headers() {
    for len in [0usize, 1, 7, 8, 11, 12, 43] {
        let data = vec![0u8; len];
        let res: Result<TestState, SnapshotError> =
            decode_snapshot(Cursor::new(data), SnapshotLimits::default());
        assert!(res.is_err(), "expected error for truncated length {len}");
    }
}

#[test]
fn snapshot_rejects_wrong_magic_and_schema_version() {
    let state = TestState::sample();
    let mut buf = Vec::new();
    encode_snapshot(&mut buf, &state, 1).unwrap();

    // Wrong magic
    let mut bad_magic = buf.clone();
    bad_magic[0] ^= 0xFF;
    let res: Result<TestState, SnapshotError> =
        decode_snapshot(Cursor::new(bad_magic), SnapshotLimits::default());
    assert!(matches!(res, Err(SnapshotError::InvalidMagic { .. })));

    // Wrong schema version (including legacy v1)
    for ver in [0u32, 1, 3, u32::MAX] {
        let mut bad_ver = buf.clone();
        bad_ver[8..12].copy_from_slice(&ver.to_le_bytes());
        let res: Result<TestState, SnapshotError> =
            decode_snapshot(Cursor::new(bad_ver), SnapshotLimits::default());
        assert!(
            matches!(
                res,
                Err(SnapshotError::UnsupportedVersion { found, expected: 2 }) if found == ver
            ),
            "expected UnsupportedVersion({ver}), got {res:?}"
        );
    }
}

#[test]
fn snapshot_rejects_corrupted_payload_size_limit_and_trailing_bytes() {
    let state = TestState::sample();
    let mut buf = Vec::new();
    encode_snapshot(&mut buf, &state, 1).unwrap();

    // Flip a bit in the compressed payload (after 44-byte header).
    let mut flipped = buf.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 0x01;
    let res: Result<TestState, SnapshotError> =
        decode_snapshot(Cursor::new(flipped), SnapshotLimits::default());
    assert!(
        matches!(
            res,
            Err(SnapshotError::ChecksumMismatch { .. } | SnapshotError::Io(_))
        ),
        "expected ChecksumMismatch or Io for flipped payload, got {res:?}"
    );

    // PayloadTooLarge via SnapshotLimits.
    let res: Result<TestState, SnapshotError> = decode_snapshot(
        Cursor::new(&buf),
        SnapshotLimits {
            max_decompressed_bytes: 4,
        },
    );
    assert!(matches!(
        res,
        Err(SnapshotError::PayloadTooLarge { limit: 4 })
    ));

    // TrailingBytes: craft valid frame with extra trailing byte after bincode payload.
    let mut raw_payload = bincode::serialize(&state).unwrap();
    raw_payload.push(0xAA);
    let digest = blake3::hash(&raw_payload);
    let compressed = zstd::encode_all(Cursor::new(&raw_payload), 1).unwrap();
    let mut framed = Vec::with_capacity(44 + compressed.len());
    framed.extend_from_slice(&SNAPSHOT_MAGIC);
    framed.extend_from_slice(&SNAPSHOT_SCHEMA_VERSION.to_le_bytes());
    framed.extend_from_slice(digest.as_bytes());
    framed.extend_from_slice(&compressed);

    let res: Result<TestState, SnapshotError> =
        decode_snapshot(Cursor::new(framed), SnapshotLimits::default());
    assert!(
        matches!(res, Err(SnapshotError::TrailingBytes)),
        "expected TrailingBytes, got {res:?}"
    );
}

#[test]
fn snapshot_rejects_invalid_zstd_level() {
    let state = TestState::sample();
    let mut buf = Vec::new();
    let res = encode_snapshot(&mut buf, &state, 999);
    assert!(matches!(
        res,
        Err(SnapshotError::InvalidCompressionLevel(999))
    ));
}

#[test]
fn snapshot_atomic_save_and_load_with_limits() {
    let dir = TempDirGuard::new("auton_core_ebt_snap");
    let path = dir.path().join("state.snap");
    let state = TestState::sample();

    save_snapshot(&path, &state, 1).unwrap();
    let loaded: TestState = load_snapshot(&path).unwrap();
    assert_eq!(loaded, state);

    let too_small: Result<TestState, SnapshotError> = load_snapshot_with_limits(
        &path,
        SnapshotLimits {
            max_decompressed_bytes: 2,
        },
    );
    assert!(matches!(
        too_small,
        Err(SnapshotError::PayloadTooLarge { limit: 2 })
    ));

    // Explicit cleanup before guard drop (guard also cleans up on panic).
    std::fs::remove_file(&path).unwrap();
}
