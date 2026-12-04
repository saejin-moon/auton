//! V5 Sparse Quantized Forward World-Model (`<= 512` transitions under O(1) K=8 ACT-R
//! tournament eviction), Schmidhuber Compression-Progress Curiosity, and Tractable
//! Heuristic-Free Empowerment (`ln(reachable_buckets.max(1))` via const lookup table —
//! zero material/shape bonuses and zero `powf`/`ln` bottlenecks in hot loops).

use serde::{Deserialize, Serialize};
use unosim_core::math::{clamp_finite, lnf, sqrtf};

pub const FORWARD_MODEL_CAPACITY: usize = 512;

/// Precomputed exact IEEE-754 `ln(k.max(1))` table for `k in 0..=64` (Klyubin channel capacity:
/// 0 or 1 reachable state => exact `0.0` empowerment; zero `libm` calls!).
const LN_REACHABLE: [f32; 65] = [
    0.0, 0.0, 0.6931472, 1.0986123, 1.3862944, 1.609438, 1.7917595, 1.9459102,
    2.0794415, 2.1972246, 2.3025851, 2.3978953, 2.4849067, 2.5649493, 2.6390574, 2.7080503,
    2.7725887, 2.8332133, 2.8903718, 2.944439, 2.9957323, 3.0445225, 3.0910425, 3.1354942,
    3.1780539, 3.218876, 3.2580965, 3.295837, 3.3322046, 3.3672957, 3.4011974, 3.4339871,
    3.465736, 3.4965076, 3.5263605, 3.5553482, 3.583519, 3.610918, 3.637586, 3.6635616,
    3.6888795, 3.713572, 3.7376697, 3.7612002, 3.7841897, 3.8066626, 3.8286414, 3.8501475,
    3.871201, 3.8918202, 3.912023, 3.9318256, 3.9512436, 3.9702919, 3.988984, 4.0073333,
    4.0253515, 4.0430512, 4.060443, 4.0775375, 4.0943446, 4.1108737, 4.1271343, 4.1431346,
    4.158883,
];

/// One learned causal transition inside `ColdAgentMind::forward_model`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ForwardTransition {
    pub occupied: bool,
    pub ctx_hash: u64,
    pub action_id: u16,
    /// Quantized reachable outcome bucket (`0..64`) for `u64` reachability bitset.
    pub next_bucket: u8,
    /// Learned successor context hash for action-agnostic successor-state Empowerment.
    pub next_ctx_hash: u64,
    pub expected_homeo_delta: f32,
    pub pred_error_ema: f32,
    pub prev_error_ema: f32,
    pub access_count: u16,
    pub last_tick: u32,
}

/// Quantize multi-modal internal + external sensory state into a coarse `u64` context hash.
/// Low bits `[0..16]` share the EXACT bit layout of `quantize_external_scene` so visually
/// imitated `TypedOption` `init_mask`/`term_mask` match live `pre_ctx` cleanly with zero
/// private interoception leakage!
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn quantize_context(
    energy_frac: f32,
    hydration: f32,
    temp_err_c: f32,
    pain: f32,
    fatigue: f32,
    local_flora_kcal: f32,
    nearby_peers: u8,
    held_class: u8,
    nearby_hot_temp_c: f32,
    nearby_mark: bool,
    local_water_m: f32,
    nearby_assembly: bool,
    nearby_fauna: bool,
    light_level: f32,
    nearby_scent: bool,
    nearby_em: bool,
    posture_bits: u16,
) -> u64 {
    let ext_low16 = quantize_external_scene(
        local_flora_kcal,
        local_water_m,
        held_class,
        nearby_hot_temp_c,
        nearby_mark,
        nearby_assembly,
        nearby_fauna,
        posture_bits,
    );
    let e_bin = (clamp_finite(energy_frac * 4.0, 0.0, 3.0) as u64) & 0x3;
    let h_bin = (clamp_finite(hydration * 4.0, 0.0, 3.0) as u64) & 0x3;
    let t_bin = (clamp_finite((temp_err_c + 20.0) / 10.0, 0.0, 3.0) as u64) & 0x3;
    let p_bin = (clamp_finite(pain * 4.0, 0.0, 3.0) as u64) & 0x3;
    let f_bin = (clamp_finite(fatigue * 4.0, 0.0, 3.0) as u64) & 0x3;
    let peer_bin = (nearby_peers.min(3) as u64) & 0x3;
    let lit_bin = (clamp_finite(light_level * 2.0, 0.0, 1.0) as u64) & 0x1;

    ext_low16
        | (e_bin << 16)
        | (h_bin << 18)
        | (t_bin << 20)
        | (p_bin << 22)
        | (f_bin << 24)
        | (peer_bin << 26)
        | (lit_bin << 28)
        | ((nearby_scent as u64) << 29)
        | ((nearby_em as u64) << 30)
}

/// Purely **external** observable scene hash for non-telepathic observational imitation
/// (contains ZERO private actor interoception like energy/pain/fatigue!).
#[inline]
pub fn quantize_external_scene(
    local_flora_kcal: f32,
    local_water_m: f32,
    held_class: u8,
    nearby_hot_temp_c: f32,
    nearby_mark: bool,
    nearby_assembly: bool,
    nearby_fauna: bool,
    posture_bits: u16,
) -> u64 {
    let fl_bin = (clamp_finite(local_flora_kcal / 500.0, 0.0, 3.0) as u64) & 0x3;
    let wat_bin = (clamp_finite(local_water_m * 2.0, 0.0, 3.0) as u64) & 0x3;
    let held_bin = (held_class.min(7) as u64) & 0x7;
    let hot_bin = (clamp_finite(nearby_hot_temp_c / 300.0, 0.0, 3.0) as u64) & 0x3;
    fl_bin
        | (wat_bin << 2)
        | (held_bin << 4)
        | (hot_bin << 7)
        | ((nearby_mark as u64) << 9)
        | ((nearby_assembly as u64) << 10)
        | ((nearby_fauna as u64) << 11)
        | (((posture_bits & 0x0F) as u64) << 12)
}

/// Map a post-action context hash cleanly into one of 64 distinct reachability buckets.
#[inline]
pub fn outcome_bucket(post_ctx_hash: u64) -> u8 {
    let z = post_ctx_hash.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    ((z ^ (z >> 32)) & 63) as u8
}

/// Number of sets in the 64-set x 8-way set-associative forward model (`512` total slots).
/// Scanning 8 slots (256 B = 4 cache lines) instead of all 512 slots (16 KB) gives a 64x speedup
/// in both deliberation lookup and transition updates while preserving exact bounded RAM.
const FM_SETS: usize = 64;
const FM_WAYS: usize = 8;

#[inline]
fn fm_set_base(ctx_hash: u64) -> usize {
    let h = ctx_hash ^ (ctx_hash >> 17) ^ (ctx_hash >> 33);
    ((h as usize) & (FM_SETS - 1)) * FM_WAYS
}

/// Single-pass O(8) query returning `(empowerment, [Option<(expected_homeo_delta, cp, next_ctx_hash)>; 16])`
/// for all 16 `MotorPrim`s at `ctx_hash`.
#[inline]
pub fn query_context_model(
    model: &[ForwardTransition; FORWARD_MODEL_CAPACITY],
    _high_water: u16,
    ctx_hash: u64,
    ablate_empowerment: bool,
) -> (f32, [Option<(f32, f32, u64)>; 16]) {
    let base = fm_set_base(ctx_hash);
    let mut reachable_bits = 0u64;
    let mut preds: [Option<(f32, f32, u64)>; 16] = [None; 16];
    for s in &model[base..base + FM_WAYS] {
        if !s.occupied {
            break;
        }
        if s.ctx_hash == ctx_hash {
            if !ablate_empowerment && s.pred_error_ema < 0.75 {
                reachable_bits |= 1u64 << (s.next_bucket & 63);
            }
            if (s.action_id as usize) < 16 {
                let cp = (s.prev_error_ema - s.pred_error_ema).max(0.0);
                preds[s.action_id as usize] = Some((s.expected_homeo_delta, cp, s.next_ctx_hash));
            }
        }
    }
    let emp = if ablate_empowerment {
        0.0
    } else {
        LN_REACHABLE[reachable_bits.count_ones() as usize]
    };
    (emp, preds)
}

/// Query learned expected homeostatic value & compression-progress potential for `(ctx_hash, action_id)`.
#[inline]
pub fn predict_action_stats(
    model: &[ForwardTransition; FORWARD_MODEL_CAPACITY],
    _high_water: u16,
    ctx_hash: u64,
    action_id: u16,
) -> Option<(f32, f32, u8)> {
    let base = fm_set_base(ctx_hash);
    for s in &model[base..base + FM_WAYS] {
        if !s.occupied {
            break;
        }
        if s.ctx_hash == ctx_hash && s.action_id == action_id {
            let cp = (s.prev_error_ema - s.pred_error_ema).max(0.0);
            return Some((s.expected_homeo_delta, cp, s.next_bucket));
        }
    }
    None
}

/// Update 64-set x 8-way sparse forward model with an observed transition and return
/// **Compression-Progress Curiosity** (`(prev_err - new_err).max(0.0)` — rewards learnable
/// regularities while ignoring unlearnable white noise; returns `0.0` if `ablate_curiosity`).
#[allow(clippy::too_many_arguments)]
pub fn update_forward_model(
    model: &mut [ForwardTransition; FORWARD_MODEL_CAPACITY],
    high_water: &mut u16,
    ctx_hash: u64,
    action_id: u16,
    post_ctx_hash: u64,
    actual_homeo_delta: f32,
    now_tick: u32,
    ablate_curiosity: bool,
) -> f32 {
    let bucket = outcome_bucket(post_ctx_hash);
    let actual_homeo_delta = clamp_finite(actual_homeo_delta, -10.0, 10.0);
    let base = fm_set_base(ctx_hash);

    for slot in model[base..base + FM_WAYS].iter_mut() {
        if !slot.occupied {
            *slot = ForwardTransition {
                occupied: true,
                ctx_hash,
                action_id,
                next_bucket: bucket,
                next_ctx_hash: post_ctx_hash,
                expected_homeo_delta: actual_homeo_delta,
                pred_error_ema: 0.85,
                prev_error_ema: 0.85,
                access_count: 1,
                last_tick: now_tick,
            };
            *high_water = (*high_water).saturating_add(1).min(FORWARD_MODEL_CAPACITY as u16);
            return 0.0;
        }
        if slot.ctx_hash == ctx_hash && slot.action_id == action_id {
            let err = (actual_homeo_delta - slot.expected_homeo_delta).abs()
                + if slot.next_bucket != bucket { 0.5 } else { 0.0 };
            slot.prev_error_ema = slot.pred_error_ema;
            slot.pred_error_ema = 0.7 * slot.pred_error_ema + 0.3 * err;
            slot.expected_homeo_delta = 0.75 * slot.expected_homeo_delta + 0.25 * actual_homeo_delta;
            slot.next_bucket = bucket;
            slot.next_ctx_hash = post_ctx_hash;
            slot.access_count = slot.access_count.saturating_add(1);
            slot.last_tick = now_tick;
            return if ablate_curiosity {
                0.0
            } else {
                (slot.prev_error_ema - slot.pred_error_ema).max(0.0)
            };
        }
    }

    // Set full (all 8 ways occupied): exact O(8) ACT-R eviction within the set
    let mut evict_idx = base;
    let mut lowest = f32::INFINITY;
    for i in base..base + FM_WAYS {
        let s = &model[i];
        let age = now_tick.saturating_sub(s.last_tick).max(1) as f32;
        let act = lnf(((s.access_count.max(1) as f32) / sqrtf(age)).max(1e-6))
            + s.expected_homeo_delta.abs();
        if act < lowest {
            lowest = act;
            evict_idx = i;
        }
    }
    model[evict_idx] = ForwardTransition {
        occupied: true,
        ctx_hash,
        action_id,
        next_bucket: bucket,
        next_ctx_hash: post_ctx_hash,
        expected_homeo_delta: actual_homeo_delta,
        pred_error_ema: 0.85,
        prev_error_ema: 0.85,
        access_count: 1,
        last_tick: now_tick,
    };
    0.0
}

/// Tractable 1-step Empowerment estimator (Klyubin, Polani & Nehaniv, 2005):
/// exact channel-capacity lower bound `ln(reachable_states.max(1))` — 0 or 1 reachable state
/// yields exact `0.0`, growing logarithmically with distinct reliably controllable outcomes.
#[inline]
pub fn estimate_empowerment(
    model: &[ForwardTransition; FORWARD_MODEL_CAPACITY],
    _high_water: u16,
    ctx_hash: u64,
    ablate_empowerment: bool,
) -> f32 {
    if ablate_empowerment {
        return 0.0;
    }
    let base = fm_set_base(ctx_hash);
    let mut reachable_bits = 0u64;
    for s in &model[base..base + FM_WAYS] {
        if !s.occupied {
            break;
        }
        if s.ctx_hash == ctx_hash && s.pred_error_ema < 0.75 {
            reachable_bits |= 1u64 << (s.next_bucket & 63);
        }
    }
    LN_REACHABLE[reachable_bits.count_ones() as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empowerment_channel_capacity_is_zero_for_single_outcome_and_ablations_are_orthogonal() {
        let mut model = Box::new([ForwardTransition::default(); FORWARD_MODEL_CAPACITY]);
        let mut hw = 0u16;
        let ctx = 0xAA;

        // 1 reliable outcome MUST give exact 0.0 empowerment (ln(1) == 0!)
        for tick in 1..=6u32 {
            let cp = update_forward_model(&mut model, &mut hw, ctx, 0, 777, 0.1, tick * 10, false);
            if tick >= 2 {
                assert!(cp >= 0.0);
            }
        }
        assert_eq!(estimate_empowerment(&model, hw, ctx, false), 0.0);

        // Ablated curiosity returns exact 0.0 compression progress even during learning
        for tick in 1..=5u32 {
            let cp_abl = update_forward_model(&mut model, &mut hw, 0xCC, 1, 999, 0.1, tick * 10, true);
            assert_eq!(cp_abl, 0.0);
        }

        // Rehearse 3 distinct reliable transitions from `ctx` -> ln(3) ~ 1.0986
        for a in 1..3u16 {
            for tick in 1..=6u32 {
                update_forward_model(&mut model, &mut hw, ctx, a, (a as u64 + 1) * 777, 0.1, tick * 10, false);
            }
        }
        let emp_3 = estimate_empowerment(&model, hw, ctx, false);
        assert!(emp_3 > 1.05 && emp_3 < 1.15, "3 distinct reliable outcomes must yield ln(3) ~ 1.099, got {emp_3}");
        assert_eq!(estimate_empowerment(&model, hw, ctx, true), 0.0);

        // White noise yields zero compression progress once error stabilizes high
        let mut cp_last = 1.0;
        for tick in 1..=20u32 {
            cp_last = update_forward_model(
                &mut model,
                &mut hw,
                0xBB,
                9,
                (tick as u64).wrapping_mul(0x5555_1234),
                if tick % 2 == 0 { 1.0 } else { -1.0 },
                tick * 10,
                false,
            );
        }
        assert!(cp_last < 0.05, "unlearnable noise should not sustain compression progress: {cp_last}");
    }
}
