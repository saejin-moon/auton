use crate::BeliefError;
use auton_core::math::{clamp_finite, lnf, lnf_u16, sanitize_f32};
use auton_core::rng::quick_hash;
use serde::{Deserialize, Serialize};

pub const EPISODE_CAPACITY: usize = 512;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ChunkTile {
    pub x: u16,
    pub y: u16,
}

const _: () = assert!(core::mem::size_of::<ChunkTile>() == 4);

/// 16-byte compact episode trace (`occupied:1 | access_tier:3 | motor_prim:4`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Episode {
    pub tick: u32,
    pub target_cue: u32,
    pub location: ChunkTile,
    pub homeo_q: i16,
    pub err_q: u8,
    pub meta: u8,
}

const _: () = assert!(core::mem::size_of::<Episode>() == 16);

impl Episode {
    #[allow(clippy::too_many_arguments)]
    pub fn try_pack(
        occupied: bool,
        tick: u32,
        motor_prim: u8,
        target_cue: u32,
        location: ChunkTile,
        homeo_delta: f32,
        prediction_error: f32,
        access_count: u16,
    ) -> Result<Self, BeliefError> {
        if motor_prim >= 16 {
            return Err(BeliefError::InvalidMotorPrim { prim: motor_prim });
        }
        let homeo_clean = clamp_finite(sanitize_f32(homeo_delta, 0.0), -15.99, 15.99);
        let homeo_q = (homeo_clean * 2048.0).round() as i16;
        let err_abs = if prediction_error.is_finite() {
            prediction_error.abs()
        } else {
            0.0
        };
        let err_q = (clamp_finite(err_abs, 0.0, 255.0 / 32.0) * 32.0).floor() as u8;
        let tier = (access_count.max(1).ilog2() as u8).min(7);
        let meta = (if occupied { 0x80 } else { 0 }) | ((tier & 0x07) << 4) | (motor_prim & 0x0F);
        Ok(Self {
            tick,
            target_cue,
            location,
            homeo_q,
            err_q,
            meta,
        })
    }
    pub fn occupied(self) -> bool {
        (self.meta & 0x80) != 0
    }
    pub fn motor_prim(self) -> u8 {
        self.meta & 0x0F
    }
    pub fn homeo_delta(self) -> f32 {
        (self.homeo_q as f32) * (1.0 / 2048.0)
    }
    pub fn prediction_error(self) -> f32 {
        (self.err_q as f32) * (1.0 / 32.0)
    }
    pub fn access_count(self) -> u16 {
        let tier = (self.meta >> 4) & 0x07;
        (1u16 << tier).min(64)
    }
    pub fn bump_access(&mut self) {
        let tier = ((self.meta >> 4) & 0x07).saturating_add(1).min(7);
        self.meta = (self.meta & 0x8F) | (tier << 4);
    }
}

pub fn actr_activation(
    access_count: u16,
    lifetime_ticks: u32,
    valence_abs: f32,
    decay_exp: f32,
) -> f32 {
    let d = clamp_finite(decay_exp, 0.05, 0.95);
    let life = lifetime_ticks.max(1) as f32;
    let ln_base = lnf_u16(access_count.max(1)) - lnf(1.0 - d) - d * lnf(life);
    let base = ln_base.max(-13.815_511);
    let val = clamp_finite(valence_abs, 0.0, 10.0);
    sanitize_f32(base + 1.5 * val, -13.815_511)
}

#[allow(clippy::too_many_arguments)]
pub fn record_episode_slice(
    episodes: &mut [Episode],
    high_water: &mut u16,
    now_tick: u32,
    decay_exp: f32,
    ep: Episode,
    salient_pos: &mut Option<(ChunkTile, i16)>,
    salient_neg: &mut Option<(ChunkTile, i16)>,
) -> Result<Option<usize>, BeliefError> {
    if episodes.is_empty() {
        return Ok(None);
    }
    let h = ep.homeo_delta();
    let e = ep.prediction_error();
    if !h.is_finite() || !e.is_finite() || (h.abs() + e.abs()) < 0.05 {
        return Ok(None);
    }
    if ep.homeo_q > 245
        && salient_pos.is_none_or(|(_, prev)| ep.homeo_q > prev)
    {
        *salient_pos = Some((ep.location, ep.homeo_q));
    }
    if ep.homeo_q < -245
        && salient_neg.is_none_or(|(_, prev)| ep.homeo_q < prev)
    {
        *salient_neg = Some((ep.location, ep.homeo_q));
    }

    if let Some(idx) = episodes.iter().position(|slot| !slot.occupied()) {
        episodes[idx] = ep;
        *high_water = (*high_water).max((idx + 1).min(u16::MAX as usize) as u16);
        return Ok(Some(idx));
    }

    // K = 8 deterministic ACT-R tournament eviction.
    let len = episodes.len();
    let mut victim = 0usize;
    let mut worst_act = f32::INFINITY;
    for k in 0u64..8 {
        let idx = (quick_hash(now_tick as u64, ep.target_cue as u64, k) as usize) % len;
        let cand = episodes[idx];
        let life = now_tick.saturating_sub(cand.tick);
        let val = cand.homeo_delta().abs() + cand.prediction_error();
        let act = actr_activation(cand.access_count(), life, val, decay_exp);
        if act < worst_act {
            worst_act = act;
            victim = idx;
        }
    }
    episodes[victim] = ep;
    *high_water = (*high_water).max(len.min(u16::MAX as usize) as u16);
    Ok(Some(victim))
}

pub fn recall_salient_cached(
    salient_pos: Option<(ChunkTile, i16)>,
    salient_neg: Option<(ChunkTile, i16)>,
    want_positive: bool,
) -> Option<ChunkTile> {
    if want_positive {
        salient_pos.map(|(t, _)| t)
    } else {
        salient_neg.map(|(t, _)| t)
    }
}
