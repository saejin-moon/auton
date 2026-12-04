//! V5 Bounded ACT-R Episodic Memory Buffer (`EPISODE_CAPACITY = 512`) with O(1) K=8
//! deterministic tournament eviction using true chunk lifetime `now - created_tick`
//! (Anderson et al., 2004) and spatial/hazard recall helpers.

use serde::{Deserialize, Serialize};
use unosim_core::math::{clamp_finite, lnf, powf};

/// Maximum active episodic traces per organism (`<= 16 GB` memory budget at 15,000 organisms).
pub const EPISODE_CAPACITY: usize = 512;

/// Compact tile location coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ChunkTile {
    pub x: u16,
    pub y: u16,
}

/// One raw episodic trace `(context, motor, outcome, valence, surprise)`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Episode {
    pub occupied: bool,
    pub tick: u32,
    pub actor_cue: u64,
    pub motor_prim: u8,
    pub target_cue: u64,
    pub location: ChunkTile,
    pub homeo_delta: f32,
    pub prediction_error: f32,
    pub access_count: u16,
    pub last_rehearsed: u32,
}

/// ACT-R base-level activation (`ln(n / ((1 - d) * L^d))`, Anderson et al. 2004) plus
/// emotional/salience boost used strictly on eviction. Uses deterministic pure-Rust `libm`.
#[inline]
pub fn actr_activation(
    access_count: u16,
    lifetime_ticks: u32,
    valence_abs: f32,
    decay_exp: f32,
) -> f32 {
    let n = (access_count.max(1)) as f32;
    let d = clamp_finite(decay_exp, 0.25, 0.75);
    let life = (lifetime_ticks.max(1)) as f32;
    let base = lnf((n / ((1.0 - d) * powf(life, d))).max(1e-6));
    base + 1.5 * clamp_finite(valence_abs, 0.0, 10.0)
}

/// Record an episode using high-water indexing and O(1) deterministic K=8 ACT-R tournament
/// eviction when all 512 slots fill (eliminates the 512-slot `powf+ln` bottleneck!).
pub fn record_episode_hw(
    episodes: &mut [Episode; EPISODE_CAPACITY],
    high_water: &mut u16,
    now_tick: u32,
    decay_exp: f32,
    ep: Episode,
) -> Option<usize> {
    let salience = ep.homeo_delta.abs() + ep.prediction_error.abs();
    if !salience.is_finite() || salience < 0.05 {
        return None;
    }
    let limit = (*high_water as usize).min(EPISODE_CAPACITY);
    if limit < EPISODE_CAPACITY {
        episodes[limit] = ep;
        *high_water = (limit + 1) as u16;
        return Some(limit);
    }

    // O(1) deterministic K=8 tournament eviction across the 512-slot buffer
    let mut h = (now_tick as u64)
        ^ ep.actor_cue.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ ((ep.location.x as u64) << 16)
        ^ (ep.location.y as u64);
    let mut evict_idx = (h as usize) & (EPISODE_CAPACITY - 1);
    let mut lowest_act = f32::INFINITY;
    for _ in 0..8 {
        h = h.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let i = ((h >> 32) as usize) & (EPISODE_CAPACITY - 1);
        let slot = &episodes[i];
        let life = now_tick.saturating_sub(slot.tick);
        let act = actr_activation(
            slot.access_count,
            life,
            slot.homeo_delta.abs() + slot.prediction_error.abs(),
            decay_exp,
        );
        if act < lowest_act {
            lowest_act = act;
            evict_idx = i;
        }
    }
    episodes[evict_idx] = ep;
    Some(evict_idx)
}

/// Recall a remembered high-reward (`want_positive = true`) or traumatic/hazardous (`false`)
/// location from episodic memory using a fast bounded scan (`<= 32` recent/sampled episodes).
pub fn recall_salient_location(
    episodes: &mut [Episode; EPISODE_CAPACITY],
    high_water: u16,
    now_tick: u32,
    want_positive: bool,
) -> Option<ChunkTile> {
    let limit = (high_water as usize).min(EPISODE_CAPACITY);
    if limit == 0 {
        return None;
    }
    let mut best_idx: Option<usize> = None;
    let mut best_score = if want_positive { 0.12_f32 } else { -0.12_f32 };
    let stride = (limit / 32).max(1);
    let start = (now_tick as usize) % stride;
    let mut i = start;
    while i < limit {
        let e = &episodes[i];
        if e.occupied {
            if want_positive && e.homeo_delta > best_score {
                best_score = e.homeo_delta;
                best_idx = Some(i);
            } else if !want_positive && e.homeo_delta < best_score {
                best_score = e.homeo_delta;
                best_idx = Some(i);
            }
        }
        i += stride;
    }
    if let Some(idx) = best_idx {
        episodes[idx].access_count = episodes[idx].access_count.saturating_add(1);
        episodes[idx].last_rehearsed = now_tick;
        Some(episodes[idx].location)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_salience_episode_survives_tournament_actr_eviction_and_recalls_location() {
        let mut pool = Box::new([Episode::default(); EPISODE_CAPACITY]);
        let mut hw = 0u16;
        let trauma = Episode {
            occupied: true,
            tick: 10,
            actor_cue: 0xDEAD_BEEF,
            motor_prim: 3,
            target_cue: 0x1111,
            location: ChunkTile { x: 42, y: 17 },
            homeo_delta: -2.8,
            prediction_error: 1.5,
            access_count: 1,
            last_rehearsed: 10,
        };
        record_episode_hw(&mut pool, &mut hw, 10, 0.5, trauma);

        for i in 0..(EPISODE_CAPACITY + 64) {
            let t = 20 + i as u32;
            record_episode_hw(
                &mut pool,
                &mut hw,
                t,
                0.5,
                Episode {
                    occupied: true,
                    tick: t,
                    actor_cue: i as u64,
                    motor_prim: 0,
                    target_cue: 0,
                    location: ChunkTile { x: 1, y: 1 },
                    homeo_delta: 0.1,
                    prediction_error: 0.05,
                    access_count: 1,
                    last_rehearsed: t,
                },
            );
        }

        assert!(
            pool.iter().any(|e| e.occupied && e.actor_cue == 0xDEAD_BEEF),
            "high-salience trauma episode must survive tournament ACT-R eviction"
        );
        // Recall finds the traumatic site
        let found = (0..32).find_map(|k| recall_salient_location(&mut pool, hw, 600 + k, false));
        assert_eq!(found, Some(ChunkTile { x: 42, y: 17 }));
    }
}
