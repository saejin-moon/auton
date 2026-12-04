//! V5 Bounded Recursive `GrammarExpr` AST (`<= 256` nodes/agent, slot 0 reserved as
//! immutable `Empty`) and Plastic Arbitrary `Lexicon` (`<= 128` signal/mark bindings)
//! shared between thought and non-telepathic communication (`EmitSignal` / `PhysicalMark`).

use serde::{Deserialize, Serialize};
use unosim_core::AgentId;

pub const GRAMMAR_CAPACITY: usize = 256;
pub const LEXICON_CAPACITY: usize = 128;

/// General perceptual/group pattern matched by `ExpectOther` (supports individual,
/// visual appearance, chemosensory `scent_signature`, or `PhysicalMark` motifs—zero
/// hardcoded institutional roles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PeerPattern {
    #[default]
    AnyNearby,
    Individual(AgentId),
    SurfaceMask { mask: u64, value: u64 },
    ScentMask { mask: u64, value: u64 },
    MarkMotif(u64),
}

impl PeerPattern {
    #[inline]
    pub fn matches(&self, id: AgentId, surface: u64, scent: u64, nearby_mark: Option<u64>) -> bool {
        match *self {
            Self::AnyNearby => true,
            Self::Individual(target) => target == id,
            Self::SurfaceMask { mask, value } => (surface & mask) == value,
            Self::ScentMask { mask, value } => (scent & mask) == value,
            Self::MarkMotif(m) => nearby_mark == Some(m),
        }
    }
}

/// Bounded recursive AST node inside `ColdAgentMind::grammar` (`<= 256` slots; slot 0 is always `Empty`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ExprNode {
    #[default]
    Empty,
    /// Sensory threshold predicate on quantized sensor channel `field`.
    SensorPred { field: u8, threshold_bin: u8, greater_than: bool },
    /// Pure physical motor primitive reference (`MotorPrim as u8`).
    MotorAtom { prim: u8, param: u8 },
    /// Ordered sequence `lhs` then `rhs`.
    Seq { lhs: u16, rhs: u16 },
    /// Causal link: `cause` leads to `effect`.
    Cause { cause: u16, effect: u16 },
    /// Conditional branch `if cond { then_br } else { else_br }`.
    Cond { cond: u16, then_br: u16, else_br: u16 },
    /// Logical negation.
    Neg { inner: u16 },
    /// Bounded loop (`max_iters <= 8` strict gas bound).
    Loop { cond: u16, body: u16, max_iters: u8 },
    /// Universal second-order expectation: when `cond` holds, peers matching `pattern`
    /// are expected to execute `action`.
    ExpectOther { pattern: PeerPattern, cond: u16, action: u16 },
}

/// One plastic bidirectional binding between an arbitrary signal waveform or
/// `PhysicalMark` motif (`u64`) and an internal `GrammarExpr` slot.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct LexiconEntry {
    pub occupied: bool,
    pub symbol_bits: u64,
    pub expr_idx: u16,
    pub confidence: f32,
    pub uses: u16,
    pub last_tick: u32,
}

#[inline]
fn node_references(n: ExprNode, target: u16) -> bool {
    match n {
        ExprNode::Empty | ExprNode::SensorPred { .. } | ExprNode::MotorAtom { .. } => false,
        ExprNode::Seq { lhs, rhs } => lhs == target || rhs == target,
        ExprNode::Cause { cause, effect } => cause == target || effect == target,
        ExprNode::Cond { cond, then_br, else_br } => cond == target || then_br == target || else_br == target,
        ExprNode::Neg { inner } => inner == target,
        ExprNode::Loop { cond, body, .. } => cond == target || body == target,
        ExprNode::ExpectOther { cond, action, .. } => cond == target || action == target,
    }
}

/// Insert or deduplicate an `ExprNode` into the bounded `256`-node AST pool.
/// Slot `0` is permanently reserved as `ExprNode::Empty` so `0` is an unambiguous sentinel.
/// When full, evicts strictly an unreferenced slot (preventing parent-index corruption or cycles).
pub fn intern_expr(pool: &mut [ExprNode; GRAMMAR_CAPACITY], node: ExprNode) -> u16 {
    if matches!(node, ExprNode::Empty) {
        return 0;
    }
    // Single pass: slots fill contiguously 1..N without holes, so first Empty guarantees non-duplicate!
    for i in 1..GRAMMAR_CAPACITY {
        let slot = pool[i];
        if slot == node {
            return i as u16;
        }
        if matches!(slot, ExprNode::Empty) {
            pool[i] = node;
            return i as u16;
        }
    }
    // Pool full: build O(N) 256-bit referenced-slot mask once (instead of O(N^2) nested scan)
    let mut ref_bits = [0u64; 4];
    let mut mark_ref = |idx: u16| {
        let u = idx as usize;
        if u > 0 && u < GRAMMAR_CAPACITY {
            ref_bits[u >> 6] |= 1u64 << (u & 63);
        }
    };
    for j in 1..GRAMMAR_CAPACITY {
        match pool[j] {
            ExprNode::Empty | ExprNode::SensorPred { .. } | ExprNode::MotorAtom { .. } => {}
            ExprNode::Seq { lhs, rhs } => { mark_ref(lhs); mark_ref(rhs); }
            ExprNode::Cause { cause, effect } => { mark_ref(cause); mark_ref(effect); }
            ExprNode::Cond { cond, then_br, else_br } => { mark_ref(cond); mark_ref(then_br); mark_ref(else_br); }
            ExprNode::Neg { inner } => { mark_ref(inner); }
            ExprNode::Loop { cond, body, .. } => { mark_ref(cond); mark_ref(body); }
            ExprNode::ExpectOther { cond, action, .. } => { mark_ref(cond); mark_ref(action); }
        }
    }
    let start = ((node_hash(node) as usize) % (GRAMMAR_CAPACITY - 1)) + 1;
    for offset in 0..(GRAMMAR_CAPACITY - 1) {
        let cand = ((start - 1 + offset) % (GRAMMAR_CAPACITY - 1)) + 1;
        let c_u16 = cand as u16;
        if (ref_bits[cand >> 6] & (1u64 << (cand & 63))) == 0 && !node_references(node, c_u16) {
            pool[cand] = node;
            return c_u16;
        }
    }
    0
}

fn node_hash(n: ExprNode) -> u64 {
    match n {
        ExprNode::Empty => 0,
        ExprNode::SensorPred { field, threshold_bin, greater_than } => {
            ((field as u64) << 16) ^ ((threshold_bin as u64) << 8) ^ (greater_than as u64)
        }
        ExprNode::MotorAtom { prim, param } => 0x1000_0000 ^ ((prim as u64) << 8) ^ (param as u64),
        ExprNode::Seq { lhs, rhs } => 0x2000_0000 ^ ((lhs as u64) << 16) ^ (rhs as u64),
        ExprNode::Cause { cause, effect } => 0x3000_0000 ^ ((cause as u64) << 16) ^ (effect as u64),
        ExprNode::Cond { cond, then_br, else_br } => {
            0x4000_0000 ^ ((cond as u64) << 32) ^ ((then_br as u64) << 16) ^ (else_br as u64)
        }
        ExprNode::Neg { inner } => 0x5000_0000 ^ (inner as u64),
        ExprNode::Loop { cond, body, max_iters } => {
            0x6000_0000 ^ ((cond as u64) << 24) ^ ((body as u64) << 8) ^ (max_iters as u64)
        }
        ExprNode::ExpectOther { cond, action, .. } => {
            0x7000_0000 ^ ((cond as u64) << 16) ^ (action as u64)
        }
    }
}

/// Bind an arbitrary signal waveform or `PhysicalMark` motif to an internal `ExprNode`.
pub fn bind_lexicon_symbol(
    lexicon: &mut [LexiconEntry; LEXICON_CAPACITY],
    symbol_bits: u64,
    expr_idx: u16,
    confidence: f32,
    now_tick: u32,
) {
    if expr_idx == 0 || (expr_idx as usize) >= GRAMMAR_CAPACITY {
        return;
    }
    let mut free = None;
    let mut weakest_idx = 0usize;
    let mut weakest_score = f32::INFINITY;

    for (i, e) in lexicon.iter_mut().enumerate() {
        if !e.occupied {
            free = Some(i);
            break;
        }
        if e.symbol_bits == symbol_bits && e.expr_idx == expr_idx {
            e.confidence = (e.confidence + confidence * 0.25).clamp(0.0, 1.0);
            e.uses = e.uses.saturating_add(1);
            e.last_tick = now_tick;
            return;
        }
        let score = e.confidence + 0.05 * (e.uses as f32);
        if score < weakest_score {
            weakest_score = score;
            weakest_idx = i;
        }
    }

    let slot = free.unwrap_or(weakest_idx);
    lexicon[slot] = LexiconEntry {
        occupied: true,
        symbol_bits,
        expr_idx,
        confidence: confidence.clamp(0.05, 1.0),
        uses: 1,
        last_tick: now_tick,
    };
}

/// Decode a received `symbol_bits` through the listener's own lexicon (`None` when
/// `--ablate-signals` or `--ablate-grammar` is enabled, enforcing non-telepathy).
pub fn decode_symbol(
    lexicon: &[LexiconEntry; LEXICON_CAPACITY],
    symbol_bits: u64,
    ablate_signals: bool,
    ablate_grammar: bool,
) -> Option<u16> {
    if ablate_signals || ablate_grammar {
        return None;
    }
    let mut best: Option<(f32, u16)> = None;
    for e in lexicon.iter() {
        if !e.occupied {
            break;
        }
        if e.expr_idx != 0 && (e.symbol_bits ^ symbol_bits).count_ones() <= 4 && e.confidence >= 0.20 {
            if best.is_none_or(|(bc, _)| e.confidence > bc) {
                best = Some((e.confidence, e.expr_idx));
            }
        }
    }
    best.map(|(_, idx)| idx)
}

/// Extract the suggested motor primitive (`MotorPrim as u8`) from an `ExprNode`, if any.
pub fn extract_expr_motor(pool: &[ExprNode; GRAMMAR_CAPACITY], idx: u16, depth: u8) -> Option<(u8, u8)> {
    if depth >= 8 || idx == 0 || (idx as usize) >= GRAMMAR_CAPACITY {
        return None;
    }
    match pool[idx as usize] {
        ExprNode::MotorAtom { prim, param } => Some((prim, param)),
        ExprNode::Seq { lhs, rhs } => {
            extract_expr_motor(pool, lhs, depth + 1).or_else(|| extract_expr_motor(pool, rhs, depth + 1))
        }
        ExprNode::Cause { effect, .. } => extract_expr_motor(pool, effect, depth + 1),
        ExprNode::Cond { then_br, .. } => extract_expr_motor(pool, then_br, depth + 1),
        ExprNode::Loop { body, .. } => extract_expr_motor(pool, body, depth + 1),
        ExprNode::ExpectOther { action, .. } => extract_expr_motor(pool, action, depth + 1),
        ExprNode::Empty | ExprNode::SensorPred { .. } | ExprNode::Neg { .. } => None,
    }
}

/// Evaluate whether a sensory vector (`[u8; 8]` quantized channels) satisfies `ExprNode`
/// with strict bounded recursion depth (`max_depth <= 8`).
pub fn eval_expr_pred(
    pool: &[ExprNode; GRAMMAR_CAPACITY],
    idx: u16,
    sensors: &[u8; 8],
    depth: u8,
) -> bool {
    if depth >= 8 || idx == 0 || (idx as usize) >= GRAMMAR_CAPACITY {
        return false;
    }
    match pool[idx as usize] {
        ExprNode::Empty => false,
        ExprNode::SensorPred { field, threshold_bin, greater_than } => {
            let v = sensors[(field as usize) % 8];
            if greater_than { v > threshold_bin } else { v <= threshold_bin }
        }
        ExprNode::Neg { inner } => !eval_expr_pred(pool, inner, sensors, depth + 1),
        ExprNode::Seq { lhs, rhs } => {
            eval_expr_pred(pool, lhs, sensors, depth + 1) && eval_expr_pred(pool, rhs, sensors, depth + 1)
        }
        ExprNode::Cause { cause, effect } => {
            eval_expr_pred(pool, cause, sensors, depth + 1)
                && (matches!(pool.get(effect as usize), Some(ExprNode::MotorAtom { .. }))
                    || eval_expr_pred(pool, effect, sensors, depth + 1))
        }
        ExprNode::Cond { cond, then_br, else_br } => {
            if eval_expr_pred(pool, cond, sensors, depth + 1) {
                eval_expr_pred(pool, then_br, sensors, depth + 1)
            } else {
                eval_expr_pred(pool, else_br, sensors, depth + 1)
            }
        }
        ExprNode::Loop { cond, max_iters, .. } => {
            max_iters > 0 && eval_expr_pred(pool, cond, sensors, depth + 1)
        }
        ExprNode::ExpectOther { cond, .. } => eval_expr_pred(pool, cond, sensors, depth + 1),
        ExprNode::MotorAtom { prim, .. } => prim < 16,
    }
}

/// Count occupied `GrammarExpr` AST nodes for neutral telemetry.
pub fn active_expr_count(pool: &[ExprNode; GRAMMAR_CAPACITY]) -> usize {
    pool[1..].iter().filter(|n| !matches!(n, ExprNode::Empty)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_zero_reserved_and_expect_other_evaluates_strictly() {
        let mut pool = [ExprNode::Empty; GRAMMAR_CAPACITY];
        let mut lex = [LexiconEntry::default(); LEXICON_CAPACITY];

        let cond = intern_expr(&mut pool, ExprNode::SensorPred { field: 0, threshold_bin: 4, greater_than: true });
        assert!(cond >= 1, "slot 0 must stay permanently reserved as Empty");
        assert_eq!(pool[0], ExprNode::Empty);

        let act = intern_expr(&mut pool, ExprNode::MotorAtom { prim: 3, param: 1 });
        let expect = intern_expr(
            &mut pool,
            ExprNode::ExpectOther {
                pattern: PeerPattern::MarkMotif(0xCAFE_BABE),
                cond,
                action: act,
            },
        );
        bind_lexicon_symbol(&mut lex, 0x1234_5678, expect, 0.8, 10);

        assert_eq!(decode_symbol(&lex, 0x1234_5678, false, false), Some(expect));
        assert_eq!(decode_symbol(&lex, 0x1234_5678, true, false), None);
        assert_eq!(decode_symbol(&lex, 0x1234_5678, false, true), None);

        // ExpectOther must evaluate its inner cond predicate (not blindly return true!)
        assert!(eval_expr_pred(&pool, expect, &[6, 0, 0, 0, 0, 0, 0, 0], 0));
        assert!(!eval_expr_pred(&pool, expect, &[2, 0, 0, 0, 0, 0, 0, 0], 0));
        assert_eq!(extract_expr_motor(&pool, expect, 0), Some((3, 1)));

        let pat = PeerPattern::ScentMask { mask: 0xFF, value: 0x5A };
        assert!(pat.matches(AgentId::new(1, 1), 0, 0x105A, None));
        assert!(!pat.matches(AgentId::new(1, 1), 0, 0x105B, None));
    }
}
