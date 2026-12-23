use crate::OptionError;
use auton_core::math::{clamp_finite, sanitize_f32};
use auton_core::rng::DetRng;
use serde::{Deserialize, Serialize};

pub const OPTION_CAPACITY: usize = 64;
pub const MAX_OPTION_STEPS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum MotorPrim {
    Move = 0,
    Grasp = 1,
    Release = 2,
    ApplyForce = 3,
    ScratchMark = 4,
    Bind = 5,
    Unbind = 6,
    Mount = 7,
    Dismount = 8,
    Ingest = 9,
    EmitSignal = 10,
    EmitScent = 11,
    SocialContact = 12,
    ProvisionDependent = 13,
    Mate = 14,
    #[default]
    Rest = 15,
}

impl MotorPrim {
    pub fn try_from_u8(v: u8) -> Result<Self, OptionError> {
        match v {
            0 => Ok(Self::Move),
            1 => Ok(Self::Grasp),
            2 => Ok(Self::Release),
            3 => Ok(Self::ApplyForce),
            4 => Ok(Self::ScratchMark),
            5 => Ok(Self::Bind),
            6 => Ok(Self::Unbind),
            7 => Ok(Self::Mount),
            8 => Ok(Self::Dismount),
            9 => Ok(Self::Ingest),
            10 => Ok(Self::EmitSignal),
            11 => Ok(Self::EmitScent),
            12 => Ok(Self::SocialContact),
            13 => Ok(Self::ProvisionDependent),
            14 => Ok(Self::Mate),
            15 => Ok(Self::Rest),
            _ => Err(OptionError::InvalidPrimitive { value: v }),
        }
    }
}

/// 2-byte step (`cond_expr == 0` is unconditional; ast slot 0 is empty sentinel)
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct OptionStep {
    pub prim_param: u8,
    pub cond_expr: u8,
}

const _: () = assert!(core::mem::size_of::<OptionStep>() == 2);

impl OptionStep {
    pub fn try_new(prim: MotorPrim, param: u8, cond_expr: u8) -> Result<Self, OptionError> {
        if param >= 16 {
            return Err(OptionError::InvalidParam { value: param });
        }
        Ok(Self {
            prim_param: ((prim as u8) << 4) | (param & 0x0F),
            cond_expr,
        })
    }
    pub fn prim(self) -> Result<MotorPrim, OptionError> {
        MotorPrim::try_from_u8(self.prim_param >> 4)
    }
    pub fn param(self) -> u8 {
        self.prim_param & 0x0F
    }
}

/// 32-byte bounded option (`init_mask` / `term_mask` match 31-bit context hashes)
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TypedOption {
    pub init_mask: u32,
    pub term_mask: u32,
    pub steps: [OptionStep; MAX_OPTION_STEPS],
    pub reward_q: i16,
    pub uses: u16,
    pub len_distinct: u8,
    pub max_gas: u8,
    pub macro_ticks: u8,
    pub flags: u8,
}

const _: () = assert!(core::mem::size_of::<TypedOption>() == 32);

impl TypedOption {
    pub fn occupied(self) -> bool {
        (self.flags & 0x01) != 0
    }
    pub fn compiled_macro(self) -> bool {
        (self.flags & 0x02) != 0
    }
    pub fn step_len(self) -> usize {
        (self.len_distinct & 0x0F) as usize
    }
    pub fn distinct_prim_count(self) -> usize {
        ((self.len_distinct >> 4) & 0x0F) as usize
    }
    pub fn mean_reward(self) -> f32 {
        (self.reward_q as f32) * (1.0 / 1024.0)
    }
    pub fn update_reward(&mut self, r: f32) {
        let prev_q = self.reward_q;
        let prev = self.mean_reward();
        let target = clamp_finite(sanitize_f32(r, 0.0), -30.0, 30.0);
        let next = 0.8 * prev + 0.2 * target;
        let mut next_q = (clamp_finite(sanitize_f32(next, 0.0), -31.99, 31.99) * 1024.0).round() as i16;
        let target_q = (clamp_finite(target, -31.99, 31.99) * 1024.0).round() as i16;
        // step toward target on ema rounding stall so reward can decay to 0
        if next_q == prev_q && next_q != target_q {
            if target_q < prev_q {
                next_q = prev_q.saturating_sub(1);
            } else if target_q > prev_q {
                next_q = prev_q.saturating_add(1);
            }
        }
        self.reward_q = next_q;
    }
    pub fn refresh_distinct(&mut self) {
        let len = self.step_len().min(MAX_OPTION_STEPS);
        let mut seen = 0u16;
        for step in &self.steps[..len] {
            seen |= 1u16 << ((step.prim_param >> 4) & 0x0F);
        }
        let distinct = seen.count_ones() as u8;
        self.len_distinct = (distinct << 4) | (len as u8);
    }
    pub fn single(prim: MotorPrim, param: u8, init_mask: u32) -> Result<Self, OptionError> {
        let step = OptionStep::try_new(prim, param, 0)?;
        let mut steps = [OptionStep::default(); MAX_OPTION_STEPS];
        steps[0] = step;
        let mut opt = Self {
            init_mask,
            term_mask: 0,
            steps,
            reward_q: 0,
            uses: 0,
            len_distinct: 1,
            max_gas: 4,
            macro_ticks: 1,
            flags: 0x01,
        };
        opt.refresh_distinct();
        Ok(opt)
    }
    pub fn next_motor(&self, cursor: usize) -> Option<OptionStep> {
        let len = self.step_len().min(MAX_OPTION_STEPS);
        if cursor < len {
            Some(self.steps[cursor])
        } else {
            None
        }
    }
    pub fn mutate(&mut self, rng: &mut DetRng) -> Result<(), OptionError> {
        let mut len = self.step_len().clamp(1, MAX_OPTION_STEPS);
        let op = rng.gen_range_u32(4).map_err(OptionError::Rng)?;
        match op {
            0 => {
                let pos = rng.gen_range_u32(len as u32).map_err(OptionError::Rng)? as usize;
                let prim_v = rng.gen_range_u32(16).map_err(OptionError::Rng)? as u8;
                let param = rng.gen_range_u32(8).map_err(OptionError::Rng)? as u8;
                self.steps[pos] =
                    OptionStep::try_new(MotorPrim::try_from_u8(prim_v)?, param, 0)?;
            }
            1 if len < MAX_OPTION_STEPS => {
                let prim_v = rng.gen_range_u32(16).map_err(OptionError::Rng)? as u8;
                let param = rng.gen_range_u32(8).map_err(OptionError::Rng)? as u8;
                self.steps[len] =
                    OptionStep::try_new(MotorPrim::try_from_u8(prim_v)?, param, 0)?;
                len += 1;
            }
            2 if len > 1 => {
                len -= 1;
                self.steps[len..].fill(OptionStep::default());
            }
            _ => {
                self.max_gas =
                    (rng.gen_range_u32(8).map_err(OptionError::Rng)? as u8) + 1;
                self.macro_ticks =
                    (rng.gen_range_u32(6).map_err(OptionError::Rng)? as u8) + 1;
            }
        }
        self.max_gas = self.max_gas.clamp(1, 8);
        self.macro_ticks = self.macro_ticks.clamp(1, 6);
        self.len_distinct = len as u8;
        self.refresh_distinct();
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedMotorTrace {
    pub pre_ctx_hash: u32,
    pub prim: MotorPrim,
    pub param: u8,
    pub post_ctx_hash: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImitationResult {
    pub slot: Option<usize>,
    pub needs_promote: bool,
}

pub fn imitate_observed_slice(
    learner_ops: &mut [TypedOption],
    opt_mask: &mut u64,
    trace: &[ObservedMotorTrace],
    ablate_imitation: bool,
) -> Result<ImitationResult, OptionError> {
    if ablate_imitation || trace.is_empty() || learner_ops.is_empty() {
        return Ok(ImitationResult {
            slot: None,
            needs_promote: false,
        });
    }
    let mut steps = [OptionStep::default(); MAX_OPTION_STEPS];
    let mut step_len = 0usize;
    let mut prev_prim: Option<MotorPrim> = None;

    for obs in trace {
        if obs.prim != MotorPrim::Move && prev_prim == Some(obs.prim) {
            continue;
        }
        if step_len >= MAX_OPTION_STEPS {
            break;
        }
        steps[step_len] = OptionStep::try_new(obs.prim, obs.param & 0x0F, 0)?;
        step_len += 1;
        prev_prim = Some(obs.prim);
    }
    if step_len == 0 {
        return Ok(ImitationResult {
            slot: None,
            needs_promote: false,
        });
    }

    for (i, existing) in learner_ops.iter_mut().enumerate() {
        if existing.occupied()
            && existing.step_len() == step_len
            && existing.steps[..step_len] == steps[..step_len]
        {
            existing.uses = existing.uses.saturating_add(1);
            if existing.uses >= 4 {
                existing.flags |= 0x02;
            }
            if i < 64 {
                *opt_mask |= 1u64 << i;
            }
            return Ok(ImitationResult {
                slot: Some(i),
                needs_promote: false,
            });
        }
    }

    let mut candidate = TypedOption {
        init_mask: trace[0].pre_ctx_hash,
        term_mask: trace[trace.len() - 1].post_ctx_hash,
        steps,
        reward_q: 0,
        uses: 1,
        len_distinct: step_len as u8,
        max_gas: step_len.clamp(1, 8) as u8,
        macro_ticks: step_len.clamp(1, 6) as u8,
        flags: 0x01,
    };
    candidate.refresh_distinct();

    if let Some(i) = learner_ops.iter().position(|o| !o.occupied()) {
        learner_ops[i] = candidate;
        if i < 64 {
            *opt_mask |= 1u64 << i;
        }
        return Ok(ImitationResult {
            slot: Some(i),
            needs_promote: false,
        });
    }

    let mut victim = 0usize;
    let mut min_uses = u16::MAX;
    for (i, o) in learner_ops.iter().enumerate() {
        if o.uses < min_uses {
            min_uses = o.uses;
            victim = i;
        }
    }
    learner_ops[victim] = candidate;
    if victim < 64 {
        *opt_mask |= 1u64 << victim;
    }
    Ok(ImitationResult {
        slot: Some(victim),
        needs_promote: learner_ops.len() < OPTION_CAPACITY,
    })
}
