use crate::EmpowermentError;
use auton_core::math::{clamp_finite, lnf, sanitize_f32};
use serde::{Deserialize, Serialize};

pub const FORWARD_MODEL_CAPACITY: usize = 512;

#[inline]
fn fm_geom(len: usize) -> Result<(usize, usize), EmpowermentError> {
    match len {
        16 => Ok((4, 4)),
        64 => Ok((8, 8)),
        256 => Ok((32, 8)),
        512 => Ok((64, 8)),
        _ => Err(EmpowermentError::InvalidGeometry { len }),
    }
}

#[inline]
fn set_index(ctx_hash: u32, sets: usize) -> usize {
    ((ctx_hash.wrapping_mul(0x9E37_79B1) >> 16) as usize) & (sets - 1)
}

#[inline]
fn pack_homeo(v: f32) -> i16 {
    (clamp_finite(sanitize_f32(v, 0.0), -15.99, 15.99) * 2048.0).round() as i16
}

#[inline]
fn pack_err(v: f32) -> u8 {
    (clamp_finite(v, 0.0, 255.0 / 64.0) * 64.0).round() as u8
}

/// 20-byte quantized transition (`ctx_hash` / `next_ctx_hash` fit in u32)
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ForwardTransition {
    pub ctx_hash: u32,
    pub next_ctx_hash: u32,
    pub last_tick: u32,
    pub expected_q: i16,
    pub access_count: u16,
    pub err_q: u8,
    pub prev_err_q: u8,
    pub action_id: u8,
    pub occ_bucket: u8,
}

const _: () = assert!(core::mem::size_of::<ForwardTransition>() == 20);

impl ForwardTransition {
    pub fn occupied(self) -> bool {
        (self.occ_bucket & 0x80) != 0
    }
    pub fn next_bucket(self) -> u8 {
        self.occ_bucket & 0x3F
    }
    pub fn expected_homeo_delta(self) -> f32 {
        (self.expected_q as f32) * (1.0 / 2048.0)
    }
    pub fn pred_error_ema(self) -> f32 {
        (self.err_q as f32) * (1.0 / 64.0)
    }
    pub fn prev_error_ema(self) -> f32 {
        (self.prev_err_q as f32) * (1.0 / 64.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForwardUpdate {
    pub curiosity_cp: f32,
    pub needs_promote: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextQuery {
    pub empowerment: f32,
    pub predictions: [Option<(f32, f32, u32)>; 16],
}

#[allow(clippy::too_many_arguments)]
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
    let flora_b = (clamp_finite(local_flora_kcal, 0.0, 2000.0) / 500.0).floor() as u64 & 0x03;
    let water_b = (clamp_finite(local_water_m, 0.0, 10.0) / 2.5).floor() as u64 & 0x03;
    let held_b = (held_class & 0x07) as u64;
    let hot_b = if nearby_hot_temp_c.is_finite() && nearby_hot_temp_c > 45.0 {
        1u64
    } else {
        0u64
    };
    let mark_b = u64::from(nearby_mark);
    let asm_b = u64::from(nearby_assembly);
    let fauna_b = u64::from(nearby_fauna);
    let post_b = (posture_bits & 0x1F) as u64;
    flora_b
        | (water_b << 2)
        | (held_b << 4)
        | (hot_b << 7)
        | (mark_b << 8)
        | (asm_b << 9)
        | (fauna_b << 10)
        | (post_b << 11)
}

#[allow(clippy::too_many_arguments)]
pub fn quantize_context_and_external(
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
) -> (u32, u16) {
    let ext = quantize_external_scene(
        local_flora_kcal,
        local_water_m,
        held_class,
        nearby_hot_temp_c,
        nearby_mark,
        nearby_assembly,
        nearby_fauna,
        posture_bits,
    ) as u16;
    let e_b = (clamp_finite(energy_frac, 0.0, 1.0) * 3.0).round() as u32 & 0x03;
    let h_b = (clamp_finite(hydration, 0.0, 1.0) * 3.0).round() as u32 & 0x03;
    let t_b = (clamp_finite(sanitize_f32(temp_err_c, 0.0) + 20.0, 0.0, 40.0) / 10.0).round() as u32 & 0x03;
    let p_b = (clamp_finite(pain, 0.0, 1.0) * 3.0).round() as u32 & 0x03;
    let f_b = (clamp_finite(fatigue, 0.0, 1.0) * 3.0).round() as u32 & 0x03;
    let peers_b = (nearby_peers.min(3)) as u32;
    let light_b = u32::from(light_level.is_finite() && light_level > 0.3);
    let scent_b = u32::from(nearby_scent);
    let em_b = u32::from(nearby_em);
    let hi = e_b
        | (h_b << 2)
        | (t_b << 4)
        | (p_b << 6)
        | (f_b << 8)
        | (peers_b << 10)
        | (light_b << 12)
        | (scent_b << 13)
        | (em_b << 14);
    let full = ((hi << 16) | (ext as u32)) & 0x7FFF_FFFF;
    (full, ext)
}

pub fn outcome_bucket(post_ctx_hash: u32) -> u8 {
    ((post_ctx_hash.wrapping_mul(0x9E37_79B1) >> 26) & 63) as u8
}

pub fn query_context_model(
    model: &[ForwardTransition],
    ctx_hash: u32,
    ablate_empowerment: bool,
) -> Result<ContextQuery, EmpowermentError> {
    let (sets, ways) = fm_geom(model.len())?;
    let base = set_index(ctx_hash, sets) * ways;
    let mut predictions = [None; 16];
    let mut reachable_bits = 0u64;
    for slot in &model[base..base + ways] {
        if slot.occupied() && slot.ctx_hash == ctx_hash {
            let err = slot.pred_error_ema();
            if err < 0.75 {
                reachable_bits |= 1u64 << (slot.next_bucket() & 63);
            }
            let act = slot.action_id as usize;
            if act < 16 {
                predictions[act] =
                    Some((slot.expected_homeo_delta(), err, slot.last_tick));
            }
        }
    }
    let empowerment = if ablate_empowerment || reachable_bits == 0 {
        0.0
    } else {
        lnf(reachable_bits.count_ones() as f32)
    };
    Ok(ContextQuery {
        empowerment,
        predictions,
    })
}

pub fn predict_action_stats(
    model: &[ForwardTransition],
    ctx_hash: u32,
    action_id: u8,
) -> Result<Option<(f32, f32, u8)>, EmpowermentError> {
    let (sets, ways) = fm_geom(model.len())?;
    let base = set_index(ctx_hash, sets) * ways;
    for slot in &model[base..base + ways] {
        if slot.occupied() && slot.ctx_hash == ctx_hash && slot.action_id == action_id {
            return Ok(Some((
                slot.expected_homeo_delta(),
                slot.pred_error_ema(),
                slot.next_bucket(),
            )));
        }
    }
    Ok(None)
}

/// rehash occupied transitions into canonical geometry; returns dropped count on overflow
pub fn rehash_forward_slice(
    buf: &mut [ForwardTransition],
    old_len: usize,
) -> Result<usize, EmpowermentError> {
    let (sets, ways) = fm_geom(buf.len())?;
    if old_len > buf.len() {
        return Err(EmpowermentError::InvalidGeometry { len: old_len });
    }
    let entries: Vec<ForwardTransition> = buf[..old_len]
        .iter()
        .copied()
        .filter(|e| e.occupied())
        .collect();
    buf.fill(ForwardTransition::default());
    let mut dropped = 0usize;
    for e in entries {
        let base = set_index(e.ctx_hash, sets) * ways;
        if let Some(pos) = buf[base..base + ways].iter().position(|s| !s.occupied()) {
            buf[base + pos] = e;
        } else {
            dropped += 1;
        }
    }
    Ok(dropped)
}

#[allow(clippy::too_many_arguments)]
pub fn update_forward_slice(
    model: &mut [ForwardTransition],
    high_water: &mut u16,
    ctx_hash: u32,
    action_id: u8,
    post_ctx_hash: u32,
    actual_homeo_delta: f32,
    now_tick: u32,
    ablate_curiosity: bool,
) -> Result<ForwardUpdate, EmpowermentError> {
    let (sets, ways) = fm_geom(model.len())?;
    if action_id >= 16 {
        return Err(EmpowermentError::InvalidActionId { action_id });
    }
    let bucket = outcome_bucket(post_ctx_hash);
    let delta = clamp_finite(sanitize_f32(actual_homeo_delta, 0.0), -15.99, 15.99);
    let base = set_index(ctx_hash, sets) * ways;

    for slot in &mut model[base..base + ways] {
        if slot.occupied() && slot.ctx_hash == ctx_hash && slot.action_id == action_id {
            let prev_err = slot.pred_error_ema();
            let exp_old = slot.expected_homeo_delta();
            let sample_err = if slot.next_bucket() == bucket {
                clamp_finite((delta - exp_old).abs(), 0.0, 3.9)
            } else {
                1.5
            };
            let new_err = clamp_finite(0.7 * prev_err + 0.3 * sample_err, 0.0, 3.9);
            let new_exp = clamp_finite(sanitize_f32(0.7 * exp_old + 0.3 * delta, 0.0), -15.99, 15.99);
            let cp = if ablate_curiosity {
                0.0
            } else {
                clamp_finite((prev_err - new_err).max(0.0), 0.0, 3.9)
            };
            let prev_err_q = slot.err_q;
            let mut new_err_q = pack_err(new_err);
            // step down on ema rounding stall so error can decay to 0
            if sample_err < prev_err && new_err_q == prev_err_q && prev_err_q > 0 {
                new_err_q -= 1;
            }
            slot.next_ctx_hash = post_ctx_hash;
            slot.last_tick = now_tick;
            slot.expected_q = pack_homeo(new_exp);
            slot.prev_err_q = prev_err_q;
            slot.err_q = new_err_q;
            slot.access_count = slot.access_count.saturating_add(1);
            slot.occ_bucket = 0x80 | bucket;
            return Ok(ForwardUpdate {
                curiosity_cp: cp,
                needs_promote: false,
            });
        }
    }

    // insert into empty slot or evict lru entry in set
    let mut set_full = false;
    let target_offset = if let Some(pos) =
        model[base..base + ways].iter().position(|s| !s.occupied())
    {
        pos
    } else {
        set_full = true;
        let mut victim = 0usize;
        let mut best_key = (u32::MAX, u16::MAX);
        for (i, s) in model[base..base + ways].iter().enumerate() {
            let key = (s.last_tick, s.access_count);
            if key < best_key {
                best_key = key;
                victim = i;
            }
        }
        victim
    };

    model[base + target_offset] = ForwardTransition {
        ctx_hash,
        next_ctx_hash: post_ctx_hash,
        last_tick: now_tick,
        expected_q: pack_homeo(delta),
        access_count: 1,
        err_q: pack_err(0.5),
        prev_err_q: pack_err(0.5),
        action_id,
        occ_bucket: 0x80 | bucket,
    };
    if !set_full {
        *high_water = high_water.saturating_add(1).min(model.len() as u16);
    }
    let needs_promote = model.len() < FORWARD_MODEL_CAPACITY
        && (set_full || (*high_water as usize) * 4 >= model.len() * 3);
    Ok(ForwardUpdate {
        curiosity_cp: 0.0,
        needs_promote,
    })
}

pub fn estimate_empowerment(
    model: &[ForwardTransition],
    ctx_hash: u32,
    ablate_empowerment: bool,
) -> Result<f32, EmpowermentError> {
    query_context_model(model, ctx_hash, ablate_empowerment).map(|q| q.empowerment)
}
