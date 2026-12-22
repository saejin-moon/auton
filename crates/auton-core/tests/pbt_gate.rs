//! Stage 1B Blind Property-Based Test (PBT) Gate for `auton-core`.
//!
//! Encodes the invariants from `SPEC.md` against the public contract in `src/lib.rs`.
//! Uses `proptest` 1.x. Note: tests are expected to panic with `todo!()` against Stage 0B stubs.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write};
use std::num::NonZeroU32;

use auton_core::config::{
    AblationConfig, ConfigError, ProfileConfig, ProfileKind, ScaleConfig,
};
use auton_core::ids::{AgentMarker, GenId, PoolError, SlotPool};
use auton_core::math;
use auton_core::rng::{DetRng, RngError, fast_unit_f32, quick_hash, quick_unit_and_param};
use auton_core::snapshot::{
    SNAPSHOT_MAGIC, SNAPSHOT_SCHEMA_VERSION, SnapshotError, SnapshotLimits, decode_snapshot,
    encode_snapshot, state_hash,
};
use auton_core::time::{
    DAYS_PER_YEAR, MINUTES_PER_TICK, TICKS_PER_DAY, TICKS_PER_HOUR, TICKS_PER_YEAR, Tick,
    TimeError,
};
use proptest::prelude::*;
use serde::{Deserialize, Serialize};

const NEG_ZERO_BITS: u32 = 0x8000_0000;

#[inline]
fn assert_finite_non_neg_zero(val: f32, context: &str) {
    assert!(
        val.is_finite(),
        "{context}: expected finite f32, got {val} (bits=0x{:08x})",
        val.to_bits()
    );
    assert_ne!(
        val.to_bits(),
        NEG_ZERO_BITS,
        "{context}: output must never be -0.0 (0x8000_0000)"
    );
}

fn any_f32_bits() -> impl Strategy<Value = f32> {
    prop_oneof![
        // Arbitrary IEEE-754 bit patterns (covers NaN payloads, subnormals, ±Inf, ±0.0).
        any::<u32>().prop_map(f32::from_bits),
        // Targeted edge values.
        Just(0.0_f32),
        Just(-0.0_f32),
        Just(1.0_f32),
        Just(-1.0_f32),
        Just(f32::MIN_POSITIVE),
        Just(-f32::MIN_POSITIVE),
        Just(f32::from_bits(1)), // smallest positive subnormal
        Just(f32::from_bits(0x8000_0001)), // smallest magnitude negative subnormal
        Just(f32::from_bits(0x007F_FFFF)), // largest positive subnormal
        Just(f32::MAX),
        Just(f32::MIN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        Just(f32::NAN),
    ]
}

// ============================================================================
// Whitelisted pure differential oracles (READ-ONLY copy from
// legacy_ref/auton-core/src/math.rs: `expf`, `exp2f_det`, `lnf` ONLY)
// ============================================================================

#[inline(always)]
fn oracle_sanitize_f32(x: f32, fallback: f32) -> f32 {
    if x.is_finite() { x + 0.0 } else { fallback }
}

#[inline(always)]
fn oracle_clamp_finite(x: f32, lo: f32, hi: f32) -> f32 {
    if x.is_finite() {
        x.max(lo).min(hi) + 0.0
    } else {
        lo
    }
}

fn oracle_expf(x: f32) -> f32 {
    let xc = oracle_clamp_finite(x, -80.0, 80.0);
    if xc == 0.0 {
        return 1.0;
    }
    let y = xc * core::f32::consts::LOG2_E;
    let kf = y.round();
    let f = y - kf;
    let t = f * core::f32::consts::LN_2;
    let p = 1.0
        + t * (1.0
            + t * (0.5
                + t * ((1.0 / 6.0)
                    + t * ((1.0 / 24.0) + t * ((1.0 / 120.0) + t * (1.0 / 720.0))))));
    let ki = kf as i32;
    let scale = f32::from_bits(((ki + 127) as u32) << 23);
    oracle_sanitize_f32(scale * p, 0.0)
}

fn oracle_exp2f_det(x: f32) -> f32 {
    let xc = oracle_clamp_finite(x, -120.0, 120.0);
    if xc == 0.0 {
        return 1.0;
    }
    let kf = xc.round();
    let t = (xc - kf) * core::f32::consts::LN_2;
    let p = 1.0
        + t * (1.0
            + t * (0.5
                + t * ((1.0 / 6.0)
                    + t * ((1.0 / 24.0) + t * ((1.0 / 120.0) + t * (1.0 / 720.0))))));
    let ki = kf as i32;
    let scale = f32::from_bits(((ki + 127) as u32) << 23);
    oracle_sanitize_f32(scale * p, 0.0)
}

fn oracle_lnf(x: f32) -> f32 {
    if !x.is_finite() || x <= 0.0 {
        return 0.0;
    }
    if x == 1.0 {
        return 0.0;
    }
    let mut bits = x.to_bits();
    let mut exp = ((bits >> 23) as i32) - 127;
    if exp == -127 {
        bits = (x * 8_388_608.0).to_bits();
        exp = ((bits >> 23) as i32) - 150;
    }
    let mut m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    if m > core::f32::consts::SQRT_2 {
        m *= 0.5;
        exp += 1;
    }
    let u = (m - 1.0) / (m + 1.0);
    let u2 = u * u;
    let poly = 1.0 + u2 * ((1.0 / 3.0) + u2 * (0.2 + u2 * ((1.0 / 7.0) + u2 * (1.0 / 9.0))));
    let ln_m = 2.0 * u * poly;
    oracle_sanitize_f32((exp as f32) * core::f32::consts::LN_2 + ln_m, 0.0)
}

// ============================================================================
// 1. `time` module properties
// ============================================================================

#[test]
fn time_constants_and_max_overflow() {
    assert_eq!(MINUTES_PER_TICK, 10);
    assert_eq!(TICKS_PER_HOUR, 6);
    assert_eq!(TICKS_PER_DAY, 144);
    assert_eq!(DAYS_PER_YEAR, 365);
    assert_eq!(TICKS_PER_YEAR, 52_560);
    assert_eq!(Tick::MAX.checked_next(), Err(TimeError::Overflow));
    assert_eq!(Tick::MAX.saturating_next(), Tick::MAX);
    assert_eq!(Tick::MAX.checked_add(1), Err(TimeError::Overflow));
}

proptest! {
    #[test]
    fn time_decomposition_and_bounds(raw in any::<u64>()) {
        let t = Tick::new(raw);
        let year = t.year();
        let day = t.day_of_year();
        let tod = t.tick_of_day();

        prop_assert!(day < DAYS_PER_YEAR);
        prop_assert!(tod < TICKS_PER_DAY);
        prop_assert_eq!(
            year * TICKS_PER_YEAR + day * TICKS_PER_DAY + tod,
            t.get()
        );
    }

    #[test]
    fn time_transitions_consistent(raw in any::<u64>(), delta in any::<u64>()) {
        let t = Tick::new(raw);
        match raw.checked_add(1) {
            Some(next) => {
                prop_assert_eq!(t.checked_next(), Ok(Tick::new(next)));
                prop_assert_eq!(t.checked_add(1), Ok(Tick::new(next)));
                prop_assert_eq!(t.saturating_next(), Tick::new(next));
            }
            None => {
                prop_assert_eq!(t.checked_next(), Err(TimeError::Overflow));
                prop_assert_eq!(t.checked_add(1), Err(TimeError::Overflow));
                prop_assert_eq!(t.saturating_next(), Tick::MAX);
            }
        }

        match raw.checked_add(delta) {
            Some(sum) => prop_assert_eq!(t.checked_add(delta), Ok(Tick::new(sum))),
            None => prop_assert_eq!(t.checked_add(delta), Err(TimeError::Overflow)),
        }
    }

    #[test]
    fn time_boundary_predicates(raw in any::<u64>()) {
        let t = Tick::new(raw);
        prop_assert_eq!(t.is_hour_boundary(), raw % TICKS_PER_HOUR == 0);
        prop_assert_eq!(t.is_day_boundary(), raw % TICKS_PER_DAY == 0);
        prop_assert_eq!(t.is_year_boundary(), raw % TICKS_PER_YEAR == 0);

        // Hierarchy: year boundary => day boundary => hour boundary.
        if t.is_year_boundary() {
            prop_assert!(t.is_day_boundary());
        }
        if t.is_day_boundary() {
            prop_assert!(t.is_hour_boundary());
        }
    }
}

// ============================================================================
// 2. `ids` module properties (GenId + stateful SlotPool model)
// ============================================================================

#[derive(Debug, Clone)]
enum PoolCmd {
    Insert(u64),
    RemoveLive(usize),
    RemoveStale(usize),
    GetLive(usize),
    GetStale(usize),
    GetMutLive(usize, u64),
    IterCheck,
}

fn pool_cmd_strategy() -> impl Strategy<Value = Vec<PoolCmd>> {
    let cmd = prop_oneof![
        3 => any::<u64>().prop_map(PoolCmd::Insert),
        2 => (0usize..64).prop_map(PoolCmd::RemoveLive),
        1 => (0usize..64).prop_map(PoolCmd::RemoveStale),
        2 => (0usize..64).prop_map(PoolCmd::GetLive),
        1 => (0usize..64).prop_map(PoolCmd::GetStale),
        2 => (0usize..64, any::<u64>()).prop_map(|(i, v)| PoolCmd::GetMutLive(i, v)),
        1 => Just(PoolCmd::IterCheck),
    ];
    prop::collection::vec(cmd, 0..120)
}

#[test]
fn ids_niche_and_zero_generation_rejected() {
    assert_eq!(core::mem::size_of::<Option<GenId<AgentMarker>>>(), 8);
    assert_eq!(
        GenId::<AgentMarker>::try_new(0, 0),
        Err(PoolError::ZeroGeneration)
    );
}

proptest! {
    #[test]
    fn ids_gen_id_to_u64_layout_and_injectivity(
        idx_a in any::<u32>(),
        gen_a in 1u32..=u32::MAX,
        idx_b in any::<u32>(),
        gen_b in 1u32..=u32::MAX,
    ) {
        let a = GenId::<AgentMarker>::try_new(idx_a, gen_a).unwrap();
        let b = GenId::<AgentMarker>::try_new(idx_b, gen_b).unwrap();

        prop_assert_eq!(a.index(), idx_a);
        prop_assert_eq!(a.generation().get(), gen_a);
        prop_assert_eq!(a.to_u64(), ((gen_a as u64) << 32) | (idx_a as u64));
        prop_assert_eq!(a.to_u64() == b.to_u64(), a == b);
    }

    #[test]
    fn ids_slot_pool_matches_btreemap_model(cmds in pool_cmd_strategy()) {
        let mut pool: SlotPool<AgentMarker, u64> = SlotPool::new();
        // Reference model maps slot index -> (generation, value).
        let mut model: BTreeMap<u32, (NonZeroU32, u64)> = BTreeMap::new();
        let mut live_ids: Vec<GenId<AgentMarker>> = Vec::new();
        let mut stale_ids: Vec<GenId<AgentMarker>> = Vec::new();
        let mut seen_ids: BTreeSet<u64> = BTreeSet::new();

        for cmd in cmds {
            match cmd {
                PoolCmd::Insert(val) => {
                    let id = pool.insert(val).expect("small test pool must not exhaust capacity");
                    prop_assert!(
                        seen_ids.insert(id.to_u64()),
                        "SlotPool must never reissue an identical GenId: {id:?}"
                    );
                    let prev = model.insert(id.index(), (id.generation(), val));
                    prop_assert!(prev.is_none(), "inserted into already live slot {}", id.index());
                    live_ids.push(id);
                    prop_assert_eq!(pool.get(id).copied(), Some(val));
                    prop_assert!(pool.contains(id));
                }
                PoolCmd::RemoveLive(pick) => {
                    if !live_ids.is_empty() {
                        let idx = pick % live_ids.len();
                        let id = live_ids.swap_remove(idx);
                        let expected = model.remove(&id.index()).map(|(_, v)| v);
                        let removed = pool.remove(id).expect("generation cannot exhaust in small test");
                        prop_assert_eq!(removed, expected);
                        prop_assert!(!pool.contains(id));
                        prop_assert_eq!(pool.get(id), None);
                        prop_assert_eq!(pool.get_mut(id), None);
                        prop_assert_eq!(pool.remove(id), Ok(None));
                        stale_ids.push(id);
                    }
                }
                PoolCmd::RemoveStale(pick) => {
                    if !stale_ids.is_empty() {
                        let id = stale_ids[pick % stale_ids.len()];
                        prop_assert_eq!(pool.remove(id), Ok(None));
                        prop_assert!(!pool.contains(id));
                    }
                }
                PoolCmd::GetLive(pick) => {
                    if !live_ids.is_empty() {
                        let id = live_ids[pick % live_ids.len()];
                        let expected = model.get(&id.index()).map(|(_, v)| *v);
                        prop_assert_eq!(pool.get(id).copied(), expected);
                        prop_assert!(pool.contains(id));
                    }
                }
                PoolCmd::GetStale(pick) => {
                    if !stale_ids.is_empty() {
                        let id = stale_ids[pick % stale_ids.len()];
                        prop_assert_eq!(pool.get(id), None);
                        prop_assert_eq!(pool.get_mut(id), None);
                        prop_assert!(!pool.contains(id));
                    }
                }
                PoolCmd::GetMutLive(pick, new_val) => {
                    if !live_ids.is_empty() {
                        let id = live_ids[pick % live_ids.len()];
                        let slot = pool.get_mut(id).expect("live id must be mutable");
                        *slot = new_val;
                        let entry = model.get_mut(&id.index()).expect("live id must exist in model");
                        prop_assert_eq!(entry.0, id.generation());
                        entry.1 = new_val;
                        prop_assert_eq!(pool.get(id).copied(), Some(new_val));
                    }
                }
                PoolCmd::IterCheck => {
                    let actual: Vec<(u32, u32, u64)> = pool
                        .iter()
                        .map(|(id, v)| (id.index(), id.generation().get(), *v))
                        .collect();
                    let expected: Vec<(u32, u32, u64)> = model
                        .iter()
                        .map(|(idx, (g, v))| (*idx, g.get(), *v))
                        .collect();
                    prop_assert_eq!(&actual, &expected);
                    for win in actual.windows(2) {
                        prop_assert!(win[0].0 < win[1].0, "iter must be strictly ascending by index");
                    }
                }
            }

            prop_assert_eq!(pool.len(), model.len());
            prop_assert_eq!(pool.is_empty(), model.is_empty());
            prop_assert_eq!(pool.validate(), Ok(()));
        }
    }
}

// ============================================================================
// 3. `math` module properties
// ============================================================================

#[test]
fn math_known_identities_and_subnormals() {
    assert_eq!(math::expf(0.0), 1.0);
    assert_eq!(math::exp2f_det(0.0), 1.0);
    assert_eq!(math::lnf(1.0), 0.0);
    assert_eq!(math::sqrtf(9.0), 3.0);

    // Exhaustive check across representative positive subnormal magnitudes.
    for shift in 0..23u32 {
        let x = f32::from_bits(1u32 << shift);
        assert_finite_non_neg_zero(math::lnf(x), "lnf(subnormal)");
        assert_eq!(math::lnf(x).to_bits(), oracle_lnf(x).to_bits());
    }
    let max_subnormal = f32::from_bits(0x007F_FFFF);
    assert_finite_non_neg_zero(math::lnf(max_subnormal), "lnf(max_subnormal)");
    assert_eq!(math::lnf(max_subnormal).to_bits(), oracle_lnf(max_subnormal).to_bits());
}

proptest! {
    #[test]
    fn math_all_unary_functions_finite_non_neg_zero(x in any_f32_bits(), fb in any_f32_bits()) {
        assert_finite_non_neg_zero(math::sanitize_f32(x, fb), "sanitize_f32");
        assert_finite_non_neg_zero(math::sinf(x), "sinf");
        assert_finite_non_neg_zero(math::cosf(x), "cosf");
        assert_finite_non_neg_zero(math::expf(x), "expf");
        assert_finite_non_neg_zero(math::exp2f_det(x), "exp2f_det");
        assert_finite_non_neg_zero(math::lnf(x), "lnf");
        assert_finite_non_neg_zero(math::ln_1pf(x), "ln_1pf");
        assert_finite_non_neg_zero(math::cbrtf(x), "cbrtf");
        assert_finite_non_neg_zero(math::sqrtf(x), "sqrtf");
    }

    #[test]
    fn math_all_binary_functions_finite_non_neg_zero(
        a in any_f32_bits(),
        b in any_f32_bits(),
        c in any_f32_bits(),
    ) {
        assert_finite_non_neg_zero(math::clamp_finite(a, b, c), "clamp_finite");
        assert_finite_non_neg_zero(math::powf(a, b), "powf");
        assert_finite_non_neg_zero(math::atan2f(a, b), "atan2f");
    }

    #[test]
    fn math_lnf_u16_finite_and_consistent(k in any::<u16>()) {
        let v = math::lnf_u16(k);
        assert_finite_non_neg_zero(v, "lnf_u16");
        let expected = math::lnf(k.max(1) as f32);
        prop_assert_eq!(v.to_bits(), expected.to_bits());
    }

    #[test]
    fn math_sanitize_f32_contract(x in any_f32_bits(), fb in any_f32_bits()) {
        let out = math::sanitize_f32(x, fb);
        assert_finite_non_neg_zero(out, "sanitize_f32");
        if x.is_finite() {
            prop_assert_eq!(out.to_bits(), (x + 0.0).to_bits());
        } else if fb.is_finite() {
            prop_assert_eq!(out.to_bits(), (fb + 0.0).to_bits());
        } else {
            prop_assert_eq!(out.to_bits(), 0.0_f32.to_bits());
        }
    }

    #[test]
    fn math_clamp_finite_bounds_invariant(x in any_f32_bits(), lo in any_f32_bits(), hi in any_f32_bits()) {
        let out = math::clamp_finite(x, lo, hi);
        assert_finite_non_neg_zero(out, "clamp_finite");

        let slo = math::sanitize_f32(lo, 0.0);
        let shi = math::sanitize_f32(hi, 0.0);
        if !x.is_finite() || slo > shi {
            prop_assert_eq!(out.to_bits(), slo.to_bits());
        } else {
            prop_assert!(out >= slo && out <= shi, "out={out} not in [{slo}, {shi}]");
        }
    }

    #[test]
    fn math_expf_accuracy_vs_libm(x in -20.0_f32..=20.0_f32) {
        let actual = math::expf(x);
        let reference = libm::expf(x);
        let rel = (actual - reference).abs() / reference.max(1e-30);
        prop_assert!(rel < 2e-6, "expf rel err {rel} >= 2e-6 at x={x} (actual={actual}, ref={reference})");
    }

    #[test]
    fn math_lnf_accuracy_vs_libm(x in 0.037_f32..=18.5_f32) {
        let actual = math::lnf(x);
        let reference = libm::logf(x);
        let err = (actual - reference).abs();
        prop_assert!(err < 1e-5, "lnf abs err {err} >= 1e-5 at x={x} (actual={actual}, ref={reference})");
    }

    #[test]
    fn math_differential_parity_whitelisted_oracles(x in any_f32_bits()) {
        prop_assert_eq!(math::expf(x).to_bits(), oracle_expf(x).to_bits());
        prop_assert_eq!(math::exp2f_det(x).to_bits(), oracle_exp2f_det(x).to_bits());
        prop_assert_eq!(math::lnf(x).to_bits(), oracle_lnf(x).to_bits());
    }

    #[test]
    fn math_checked_variants_match_total_and_domain(a in any_f32_bits(), b in any_f32_bits()) {
        // checked_lnf
        if !a.is_finite() || a <= 0.0 {
            prop_assert_eq!(math::checked_lnf(a), None);
        } else {
            let v = math::checked_lnf(a).expect("valid lnf input must return Some");
            assert_finite_non_neg_zero(v, "checked_lnf");
            prop_assert_eq!(v.to_bits(), math::lnf(a).to_bits());
        }

        // checked_ln_1pf
        if !a.is_finite() || a <= -1.0 {
            prop_assert_eq!(math::checked_ln_1pf(a), None);
        } else {
            let v = math::checked_ln_1pf(a).expect("valid ln_1pf input must return Some");
            assert_finite_non_neg_zero(v, "checked_ln_1pf");
            prop_assert_eq!(v.to_bits(), math::ln_1pf(a).to_bits());
        }

        // checked_sqrtf
        if !a.is_finite() || a < 0.0 {
            prop_assert_eq!(math::checked_sqrtf(a), None);
        } else {
            let v = math::checked_sqrtf(a).expect("valid sqrtf input must return Some");
            assert_finite_non_neg_zero(v, "checked_sqrtf");
            prop_assert_eq!(v.to_bits(), math::sqrtf(a).to_bits());
        }

        // checked_powf
        let raw_pow_finite = a.is_finite() && b.is_finite() && libm::powf(a, b).is_finite();
        if !raw_pow_finite {
            prop_assert_eq!(math::checked_powf(a, b), None);
        } else {
            let v = math::checked_powf(a, b).expect("valid powf input must return Some");
            assert_finite_non_neg_zero(v, "checked_powf");
            prop_assert_eq!(v.to_bits(), math::powf(a, b).to_bits());
        }
    }
}

// ============================================================================
// 4. `rng` module properties (strict RNG isolation: fresh DetRng per branch)
// ============================================================================

#[test]
fn rng_gen_range_zero_and_gen_bool_edges() {
    let mut r = DetRng::new(42, 7, 1);
    assert_eq!(r.validate(), Ok(()));
    assert_eq!(r.gen_range_u32(0), Err(RngError::ZeroUpperBound));

    for bad in [f32::NAN, f32::NEG_INFINITY, -1.0, -0.0, 0.0] {
        let mut rb = DetRng::new(42, 7, 1);
        assert!(!rb.gen_bool(bad), "gen_bool({bad}) must be false");
    }
    for always in [1.0, 1.5, f32::INFINITY] {
        let mut rb = DetRng::new(42, 7, 1);
        assert!(rb.gen_bool(always), "gen_bool({always}) must be true");
    }
}

proptest! {
    #[test]
    fn rng_self_determinism(seed in any::<u64>(), tick in any::<u64>(), domain in any::<u64>()) {
        let mut a = DetRng::new(seed, tick, domain);
        let mut b = DetRng::new(seed, tick, domain);
        prop_assert_eq!(a.validate(), Ok(()));
        prop_assert_eq!(b.validate(), Ok(()));

        for _ in 0..8 {
            prop_assert_eq!(a.next_u32(), b.next_u32());
        }
        for _ in 0..4 {
            prop_assert_eq!(a.next_f32().to_bits(), b.next_f32().to_bits());
        }
        prop_assert_eq!(quick_hash(seed, tick, domain), quick_hash(seed, tick, domain));
    }

    #[test]
    fn rng_one_bit_domain_separation(
        seed in any::<u64>(),
        tick in any::<u64>(),
        domain in any::<u64>(),
        bit in 0u32..64,
    ) {
        let mask = 1u64 << bit;
        let sample = |s: u64, t: u64, d: u64| -> [u32; 4] {
            let mut r = DetRng::new(s, t, d);
            [r.next_u32(), r.next_u32(), r.next_u32(), r.next_u32()]
        };

        let base = sample(seed, tick, domain);
        let flip_seed = sample(seed ^ mask, tick, domain);
        let flip_tick = sample(seed, tick ^ mask, domain);
        let flip_domain = sample(seed, tick, domain ^ mask);

        prop_assert_ne!(base, flip_seed, "1-bit seed flip (bit {}) did not perturb stream", bit);
        prop_assert_ne!(base, flip_tick, "1-bit tick flip (bit {}) did not perturb stream", bit);
        prop_assert_ne!(base, flip_domain, "1-bit domain flip (bit {}) did not perturb stream", bit);
    }

    #[test]
    fn rng_derive_child_non_mutating_and_order_independent(
        seed in any::<u64>(),
        tick in any::<u64>(),
        domain in any::<u64>(),
        sub_a in any::<u64>(),
        sub_b in any::<u64>(),
    ) {
        // Branch 1: derive A then B.
        let mut parent1 = DetRng::new(seed, tick, domain);
        let snap1 = parent1.clone();
        let mut c1_a = parent1.derive_child(sub_a);
        let mut c1_b = parent1.derive_child(sub_b);
        prop_assert_eq!(&parent1, &snap1, "derive_child must not mutate parent");

        // Branch 2: derive B then A from a fresh identical parent.
        let mut parent2 = DetRng::new(seed, tick, domain);
        let mut c2_b = parent2.derive_child(sub_b);
        let mut c2_a = parent2.derive_child(sub_a);
        prop_assert_eq!(&parent2, &snap1, "derive_child must not mutate parent");

        for _ in 0..4 {
            prop_assert_eq!(c1_a.next_u32(), c2_a.next_u32());
            prop_assert_eq!(c1_b.next_u32(), c2_b.next_u32());
            prop_assert_eq!(parent1.next_u32(), parent2.next_u32());
        }
    }

    #[test]
    fn rng_unit_float_and_param_bounds(
        seed in any::<u64>(),
        tick in any::<u64>(),
        domain in any::<u64>(),
    ) {
        let mut r = DetRng::new(seed, tick, domain);
        for _ in 0..8 {
            let u = r.next_f32();
            prop_assert!(u.is_finite() && u >= 0.0 && u < 1.0, "next_f32 out of [0,1): {u}");
        }

        let fu = fast_unit_f32(seed, tick, domain);
        prop_assert!(fu.is_finite() && fu >= 0.0 && fu < 1.0, "fast_unit_f32 out of [0,1): {fu}");

        let (qu, qp) = quick_unit_and_param(seed, tick, domain);
        prop_assert!(qu.is_finite() && qu >= 0.0 && qu < 1.0, "quick_unit_and_param u out of [0,1): {qu}");
        prop_assert!(qp < 8, "quick_unit_and_param p >= 8: {qp}");
    }

    #[test]
    fn rng_gen_range_u32_strict_bound(
        seed in any::<u64>(),
        tick in any::<u64>(),
        domain in any::<u64>(),
        upper in 1u32..=u32::MAX,
    ) {
        let mut r = DetRng::new(seed, tick, domain);
        let v = r.gen_range_u32(upper).expect("upper >= 1 must succeed");
        prop_assert!(v < upper, "gen_range_u32({upper}) returned {v}");
    }

    #[test]
    fn rng_gen_bool_monotonic(
        seed in any::<u64>(),
        tick in any::<u64>(),
        domain in any::<u64>(),
        p1 in 0.0_f32..=1.0_f32,
        p2 in 0.0_f32..=1.0_f32,
    ) {
        let (lo, hi) = if p1 <= p2 { (p1, p2) } else { (p2, p1) };
        let mut r_lo = DetRng::new(seed, tick, domain);
        let mut r_hi = DetRng::new(seed, tick, domain);
        let b_lo = r_lo.gen_bool(lo);
        let b_hi = r_hi.gen_bool(hi);
        if b_lo {
            prop_assert!(b_hi, "gen_bool not monotonic: lo={lo} -> true, hi={hi} -> false");
        }
    }
}

// ============================================================================
// 5. `config` module properties
// ============================================================================

#[test]
fn config_default_scale_validates() {
    assert_eq!(ScaleConfig::default().validate(), Ok(()));
}

proptest! {
    #[test]
    fn config_scale_validate_iff_spec(
        tile_meters in any_f32_bits(),
        chunk_size in any::<u16>(),
        max_move in any::<u16>(),
    ) {
        let cfg = ScaleConfig {
            tile_meters,
            chunk_size,
            max_move_tiles_per_tick: max_move,
        };
        let expected_ok = tile_meters.is_finite()
            && tile_meters > 0.0
            && chunk_size >= 2
            && max_move <= 16.min(chunk_size / 2);

        prop_assert_eq!(cfg.validate().is_ok(), expected_ok, "cfg={:?}", cfg);
        if !tile_meters.is_finite() || tile_meters <= 0.0 {
            prop_assert!(matches!(cfg.validate(), Err(ConfigError::InvalidTileMeters(_))));
        }
    }

    #[test]
    fn config_profile_validate_checks_grid_and_scale(
        seed in any::<u64>(),
        width in any::<u32>(),
        height in any::<u32>(),
        tile_meters in any_f32_bits(),
        chunk_size in any::<u16>(),
        max_move in any::<u16>(),
    ) {
        let scale = ScaleConfig {
            tile_meters,
            chunk_size,
            max_move_tiles_per_tick: max_move,
        };
        let profile = ProfileConfig {
            profile: ProfileKind::ResearchSweep,
            world_seed: seed,
            grid_width: width,
            grid_height: height,
            disable_chronicle_db: true,
            scale,
            ablations: AblationConfig::default(),
        };
        let expected_ok = width > 0 && height > 0 && scale.validate().is_ok();
        prop_assert_eq!(profile.validate().is_ok(), expected_ok);
    }
}

// ============================================================================
// 6. `snapshot` module properties
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TestPayload {
    tick: u64,
    label: String,
    flags: bool,
    deltas: Vec<(u32, i32)>,
    blob: Vec<u8>,
}

fn test_payload_strategy() -> impl Strategy<Value = TestPayload> {
    (
        any::<u64>(),
        ".{0,48}",
        any::<bool>(),
        prop::collection::vec((any::<u32>(), any::<i32>()), 0..16),
        prop::collection::vec(any::<u8>(), 0..128),
    )
        .prop_map(|(tick, label, flags, deltas, blob)| TestPayload {
            tick,
            label,
            flags,
            deltas,
            blob,
        })
}

fn encode_with_trailing_uncompressed_bytes(payload: &TestPayload, extra: &[u8]) -> Vec<u8> {
    let mut raw = bincode::serialize(payload).expect("serialize payload");
    raw.extend_from_slice(extra);
    let digest = blake3::hash(&raw);

    let mut frame = Vec::new();
    frame.extend_from_slice(&SNAPSHOT_MAGIC);
    frame.extend_from_slice(&SNAPSHOT_SCHEMA_VERSION.to_le_bytes());
    frame.extend_from_slice(digest.as_bytes());

    let mut encoder = zstd::Encoder::new(&mut frame, 1).expect("zstd encoder");
    encoder.write_all(&raw).expect("write raw payload");
    encoder.finish().expect("finish zstd frame");
    frame
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn snapshot_roundtrip_and_state_hash_determinism(payload in test_payload_strategy()) {
        let mut buf = Vec::new();
        let encoded_hash = encode_snapshot(&mut buf, &payload, 1).expect("encode_snapshot");
        let h1 = state_hash(&payload).expect("state_hash 1");
        let h2 = state_hash(&payload).expect("state_hash 2");

        prop_assert_eq!(h1, h2);
        prop_assert_eq!(encoded_hash, h1);

        let decoded: TestPayload =
            decode_snapshot(Cursor::new(&buf), SnapshotLimits::default()).expect("decode_snapshot");
        prop_assert_eq!(decoded, payload);
    }

    #[test]
    fn snapshot_single_bit_flip_rejected(
        payload in test_payload_strategy(),
        byte_idx in any::<usize>(),
        bit_idx in 0u8..8,
    ) {
        let mut buf = Vec::new();
        encode_snapshot(&mut buf, &payload, 1).expect("encode_snapshot");
        let pos = byte_idx % buf.len();
        buf[pos] ^= 1u8 << bit_idx;

        let res: Result<TestPayload, SnapshotError> =
            decode_snapshot(Cursor::new(&buf), SnapshotLimits::default());
        prop_assert!(
            res.is_err(),
            "single-bit flip at byte {pos} bit {bit_idx} (len={}) was accepted",
            buf.len()
        );
    }

    #[test]
    fn snapshot_trailing_uncompressed_bytes_rejected(
        payload in test_payload_strategy(),
        extra in prop::collection::vec(any::<u8>(), 1..16),
    ) {
        let frame = encode_with_trailing_uncompressed_bytes(&payload, &extra);
        let res: Result<TestPayload, SnapshotError> =
            decode_snapshot(Cursor::new(&frame), SnapshotLimits::default());
        prop_assert!(
            matches!(res, Err(SnapshotError::TrailingBytes)),
            "expected TrailingBytes, got {:?}",
            res.map(|_| "<ok>")
        );
    }

    #[test]
    fn snapshot_trailing_compressed_stream_bytes_rejected(
        payload in test_payload_strategy(),
        extra in prop::collection::vec(any::<u8>(), 1..16),
    ) {
        let mut buf = Vec::new();
        encode_snapshot(&mut buf, &payload, 1).expect("encode_snapshot");
        buf.extend_from_slice(&extra);

        let res: Result<TestPayload, SnapshotError> =
            decode_snapshot(Cursor::new(&buf), SnapshotLimits::default());
        prop_assert!(res.is_err(), "trailing bytes after compressed stream were accepted");
    }

    #[test]
    fn snapshot_size_limit_rejects_oversized(payload in test_payload_strategy()) {
        let raw_len = bincode::serialized_size(&payload).expect("serialized_size");
        prop_assume!(raw_len > 0);

        let mut buf = Vec::new();
        encode_snapshot(&mut buf, &payload, 1).expect("encode_snapshot");

        let tight = SnapshotLimits {
            max_decompressed_bytes: raw_len - 1,
        };
        let res: Result<TestPayload, SnapshotError> = decode_snapshot(Cursor::new(&buf), tight);
        prop_assert!(
            matches!(res, Err(SnapshotError::PayloadTooLarge { .. })),
            "expected PayloadTooLarge for limit={}, raw_len={raw_len}, got {:?}",
            raw_len - 1,
            res.map(|_| "<ok>")
        );
    }
}
