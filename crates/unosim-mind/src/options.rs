//! V5 Pure Physical Motor Primitives (`MotorPrim`), Typed Hierarchical Options
//! (`(Initiation, Bounded Body, Termination)` guaranteed terminating), and
//! Non-Telepathic External-Trace Observational Imitation (Byrne & Russon).

use serde::{Deserialize, Serialize};
use unosim_core::DetRng;

pub const OPTION_CAPACITY: usize = 64;
pub const MAX_OPTION_STEPS: usize = 8;

/// Purely physical biomechanical & sensory-signal motor primitives
/// (zero goal-named craft/social/cockpit verbs).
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
    #[inline]
    pub fn from_u8(v: u8) -> Self {
        match v % 16 {
            0 => Self::Move,
            1 => Self::Grasp,
            2 => Self::Release,
            3 => Self::ApplyForce,
            4 => Self::ScratchMark,
            5 => Self::Bind,
            6 => Self::Unbind,
            7 => Self::Mount,
            8 => Self::Dismount,
            9 => Self::Ingest,
            10 => Self::EmitSignal,
            11 => Self::EmitScent,
            12 => Self::SocialContact,
            13 => Self::ProvisionDependent,
            14 => Self::Mate,
            _ => Self::Rest,
        }
    }
}

/// Typed step inside a hierarchical Option (zero raw jump offsets -> 100% syntactically safe).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct OptionStep {
    pub prim: MotorPrim,
    /// Dynamic sensory-slot target selector (`0..8`) or effort/angle bin.
    pub param: u8,
    /// Optional internal condition index (`u16::MAX` = unconditional; NEVER copied visually!).
    pub cond_expr_idx: u16,
}

/// Typed Hierarchical Option (Sutton, Precup & Singh / Konidaris & Barto):
/// `(InitiationPredicate, Bounded Sequence, TerminationPredicate)`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TypedOption {
    pub occupied: bool,
    pub compiled_macro: bool,
    /// Bitmask over quantized sensory context triggering initiation.
    pub init_mask: u64,
    /// Bitmask over quantized sensory context signaling completion.
    pub term_mask: u64,
    pub steps: [OptionStep; MAX_OPTION_STEPS],
    pub step_len: u8,
    /// Strict per-wake gas cap guaranteeing termination (`<= 8`).
    pub max_gas: u8,
    /// Multi-tick macro duration (`1..=6` clamped to vital safety ceiling).
    pub macro_ticks: u8,
    pub mean_reward: f32,
    pub uses: u16,
}

impl TypedOption {
    pub fn single(prim: MotorPrim, param: u8, init_mask: u64) -> Self {
        let mut steps = [OptionStep::default(); MAX_OPTION_STEPS];
        steps[0] = OptionStep {
            prim,
            param,
            cond_expr_idx: u16::MAX,
        };
        Self {
            occupied: true,
            compiled_macro: false,
            init_mask,
            term_mask: 0,
            steps,
            step_len: 1,
            max_gas: 4,
            macro_ticks: 2,
            mean_reward: 0.0,
            uses: 1,
        }
    }

    /// Number of distinct motor primitives in this option (`1` for echo-loops like `EmitSignal ×4`).
    pub fn distinct_prim_count(&self) -> usize {
        let len = (self.step_len as usize).min(MAX_OPTION_STEPS);
        let mut mask = 0u32;
        for s in &self.steps[..len] {
            mask |= 1u32 << ((s.prim as u8) & 15);
        }
        mask.count_ones() as usize
    }

    /// Execute up to `max_gas` steps, returning the next bounded motor primitives cleanly.
    pub fn next_motor(&self, cursor: usize) -> Option<OptionStep> {
        let limit = (self.step_len as usize).min(MAX_OPTION_STEPS).min(self.max_gas as usize);
        if cursor < limit {
            Some(self.steps[cursor])
        } else {
            None
        }
    }

    /// Safe typed mutation: always produces a valid terminating `TypedOption`.
    pub fn mutate(&mut self, rng: &mut DetRng) {
        let len = (self.step_len as usize).clamp(1, MAX_OPTION_STEPS);
        let op = rng.gen_range_u32(3);
        if op == 0 && len < MAX_OPTION_STEPS {
            self.steps[len] = OptionStep {
                prim: MotorPrim::from_u8(rng.gen_range_u32(16) as u8),
                param: rng.gen_range_u32(8) as u8,
                cond_expr_idx: u16::MAX,
            };
            self.step_len = (len + 1) as u8;
            self.max_gas = self.step_len.min(MAX_OPTION_STEPS as u8);
        } else if op == 1 && len > 1 {
            self.step_len = (len - 1) as u8;
            self.max_gas = self.step_len.max(1);
        } else {
            let idx = rng.gen_range_u32(len as u32) as usize;
            self.steps[idx].prim = MotorPrim::from_u8(rng.gen_range_u32(16) as u8);
            self.steps[idx].param = rng.gen_range_u32(8) as u8;
        }
        self.macro_ticks = self.step_len.clamp(1, 6);
    }
}

/// Externally observable motor trace seen by a bystander (`pre_ctx -> motor -> post_ctx`).
/// Contains ZERO internal `GrammarExpr` / `cond_expr_idx` fields (enforcing non-telepathy!).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedMotorTrace {
    pub pre_ctx_hash: u64,
    pub prim: MotorPrim,
    pub param: u8,
    pub post_ctx_hash: u64,
}

/// Non-telepathic observational imitation (Byrne & Russon program-level trace inference):
/// reconstructs an unconditional `TypedOption` strictly from visible external movements.
/// Internal `cond_expr_idx` predicates are NEVER transferred visually (require `EmitSignal` + `Lexicon`).
pub fn imitate_observed_trace(
    learner_ops: &mut [TypedOption; OPTION_CAPACITY],
    trace: &[ObservedMotorTrace],
    ablate_imitation: bool,
) -> Option<usize> {
    if ablate_imitation || trace.is_empty() {
        return None;
    }
    let mut steps = [OptionStep::default(); MAX_OPTION_STEPS];
    let mut len = 0usize;
    for tr in trace.iter().take(MAX_OPTION_STEPS) {
        // Collapse consecutive identical non-Move echo loops (e.g. `EmitSignal ×4`)
        // while preserving genuine multi-stage transitions (`Grasp -> ApplyForce -> Bind`).
        if len > 0 && tr.prim != MotorPrim::Move && steps[len - 1].prim == tr.prim {
            continue;
        }
        steps[len] = OptionStep {
            prim: tr.prim,
            param: tr.param,
            cond_expr_idx: u16::MAX, // Strictly unconditional — internal conditions cannot be seen!
        };
        len += 1;
    }
    if len == 0 {
        return None;
    }
    let candidate = TypedOption {
        occupied: true,
        compiled_macro: false,
        init_mask: trace[0].pre_ctx_hash,
        term_mask: trace[trace.len().min(MAX_OPTION_STEPS) - 1].post_ctx_hash,
        steps,
        step_len: len as u8,
        max_gas: len as u8,
        macro_ticks: (len as u8).clamp(1, 6),
        mean_reward: 0.05,
        uses: 1,
    };

    let mut free = None;
    let mut weakest_idx = 0usize;
    let mut weakest_r = f32::INFINITY;
    for (i, slot) in learner_ops.iter_mut().enumerate() {
        if slot.occupied && slot.step_len == candidate.step_len && slot.steps[..len] == candidate.steps[..len] {
            slot.uses = slot.uses.saturating_add(1);
            if slot.uses >= 4 {
                slot.compiled_macro = true;
            }
            return Some(i);
        }
        if !slot.occupied && free.is_none() {
            free = Some(i);
        } else if slot.occupied && slot.mean_reward < weakest_r {
            weakest_r = slot.mean_reward;
            weakest_idx = i;
        }
    }
    let target = free.unwrap_or(weakest_idx);
    learner_ops[target] = candidate;
    Some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_options_always_terminate_and_visual_imitation_never_copies_internal_conditions() {
        let mut rng = DetRng::new(7, 0, 1);
        let mut opt = TypedOption::single(MotorPrim::Grasp, 0, 0xFF);
        opt.steps[0].cond_expr_idx = 42; // Private internal condition
        for _ in 0..20 {
            opt.mutate(&mut rng);
            assert!(opt.step_len >= 1 && (opt.step_len as usize) <= MAX_OPTION_STEPS);
            assert!(opt.max_gas <= MAX_OPTION_STEPS as u8);
            assert!(opt.macro_ticks >= 1 && opt.macro_ticks <= 6);
        }

        let trace = [
            ObservedMotorTrace { pre_ctx_hash: 1, prim: MotorPrim::Grasp, param: 0, post_ctx_hash: 2 },
            ObservedMotorTrace { pre_ctx_hash: 2, prim: MotorPrim::ApplyForce, param: 1, post_ctx_hash: 3 },
        ];
        let mut learner = [TypedOption::default(); OPTION_CAPACITY];
        let idx = imitate_observed_trace(&mut learner, &trace, false).unwrap();
        assert_eq!(learner[idx].step_len, 2);
        // Proof of non-telepathy: no internal condition index leaked via vision
        assert_eq!(learner[idx].steps[0].cond_expr_idx, u16::MAX);
        assert_eq!(learner[idx].steps[1].cond_expr_idx, u16::MAX);
        assert!(imitate_observed_trace(&mut learner, &trace, true).is_none());
    }

    #[test]
    fn imitation_collapses_echo_loops_while_preserving_multi_stage_crafts() {
        let spam = [
            ObservedMotorTrace { pre_ctx_hash: 1, prim: MotorPrim::EmitSignal, param: 0, post_ctx_hash: 2 },
            ObservedMotorTrace { pre_ctx_hash: 2, prim: MotorPrim::EmitSignal, param: 1, post_ctx_hash: 3 },
            ObservedMotorTrace { pre_ctx_hash: 3, prim: MotorPrim::EmitSignal, param: 2, post_ctx_hash: 4 },
            ObservedMotorTrace { pre_ctx_hash: 4, prim: MotorPrim::EmitSignal, param: 3, post_ctx_hash: 5 },
        ];
        let mut learner = [TypedOption::default(); OPTION_CAPACITY];
        let idx = imitate_observed_trace(&mut learner, &spam, false).unwrap();
        assert_eq!(learner[idx].step_len, 1, "consecutive EmitSignal echo loop must collapse to 1 step");
        assert_eq!(learner[idx].distinct_prim_count(), 1);

        let craft = [
            ObservedMotorTrace { pre_ctx_hash: 1, prim: MotorPrim::Grasp, param: 0, post_ctx_hash: 2 },
            ObservedMotorTrace { pre_ctx_hash: 2, prim: MotorPrim::ApplyForce, param: 1, post_ctx_hash: 3 },
            ObservedMotorTrace { pre_ctx_hash: 3, prim: MotorPrim::Bind, param: 2, post_ctx_hash: 4 },
        ];
        let cidx = imitate_observed_trace(&mut learner, &craft, false).unwrap();
        assert_eq!(learner[cidx].step_len, 3, "multi-stage craft trace must stay intact");
        assert_eq!(learner[cidx].distinct_prim_count(), 3);
    }
}
