use crate::{AgentId, GrammarError};
use auton_core::math::clamp_finite;
use auton_core::rng::quick_hash;
use serde::{Deserialize, Serialize};

pub const GRAMMAR_CAPACITY: usize = 256;
pub const LEXICON_CAPACITY: usize = 128;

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
    pub fn matches(
        &self,
        id: AgentId,
        surface: u64,
        scent: u64,
        nearby_mark: Option<u64>,
    ) -> bool {
        match *self {
            Self::AnyNearby => true,
            Self::Individual(target) => target == id,
            Self::SurfaceMask { mask, value } => (surface & mask) == (value & mask),
            Self::ScentMask { mask, value } => (scent & mask) == (value & mask),
            Self::MarkMotif(motif) => nearby_mark == Some(motif),
        }
    }
}

/// bounded recursive ast node; slot 0 reserved as empty sentinel
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ExprNode {
    #[default]
    Empty,
    SensorPred { field: u8, threshold_bin: u8, greater_than: bool },
    MotorAtom { prim: u8, param: u8 },
    Seq { lhs: u16, rhs: u16 },
    Cause { cause: u16, effect: u16 },
    Cond { cond: u16, then_br: u16, else_br: u16 },
    Neg { inner: u16 },
    Loop { cond: u16, body: u16, max_iters: u8 },
    ExpectOther { pattern: PeerPattern, cond: u16, action: u16 },
}

/// 16-byte signal/mark -> ast binding (`conf_occ = occupied:1 | conf:7`)
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LexiconEntry {
    pub symbol_bits: u64,
    pub last_tick: u32,
    pub uses: u16,
    pub expr_idx: u8,
    pub conf_occ: u8,
}

const _: () = assert!(core::mem::size_of::<LexiconEntry>() == 16);

impl LexiconEntry {
    pub fn occupied(self) -> bool {
        (self.conf_occ & 0x80) != 0
    }
    pub fn confidence(self) -> f32 {
        ((self.conf_occ & 0x7F) as f32) * (1.0 / 127.0)
    }
    pub fn pack(
        symbol_bits: u64,
        expr_idx: u8,
        confidence: f32,
        uses: u16,
        last_tick: u32,
    ) -> Self {
        let q = (clamp_finite(confidence, 0.0, 1.0) * 127.0).round() as u8;
        Self {
            symbol_bits,
            last_tick,
            uses,
            expr_idx,
            conf_occ: 0x80 | (q & 0x7F),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InternResult {
    pub index: u16,
    pub needs_promote: bool,
}

fn mark_children(node: ExprNode, ref_bits: &mut [u64; 4]) {
    let mut mark = |idx: u16| {
        let i = idx as usize;
        if i > 0 && i < GRAMMAR_CAPACITY {
            ref_bits[i >> 6] |= 1u64 << (i & 63);
        }
    };
    match node {
        ExprNode::Empty | ExprNode::SensorPred { .. } | ExprNode::MotorAtom { .. } => {}
        ExprNode::Seq { lhs, rhs } => {
            mark(lhs);
            mark(rhs);
        }
        ExprNode::Cause { cause, effect } => {
            mark(cause);
            mark(effect);
        }
        ExprNode::Cond {
            cond,
            then_br,
            else_br,
        } => {
            mark(cond);
            mark(then_br);
            mark(else_br);
        }
        ExprNode::Neg { inner } => mark(inner),
        ExprNode::Loop { cond, body, .. } => {
            mark(cond);
            mark(body);
        }
        ExprNode::ExpectOther { cond, action, .. } => {
            mark(cond);
            mark(action);
        }
    }
}

pub fn intern_expr_slice(
    pool: &mut [ExprNode],
    node: ExprNode,
) -> Result<InternResult, GrammarError> {
    if pool.len() < 2 {
        return Err(GrammarError::PoolExhausted);
    }
    pool[0] = ExprNode::Empty;
    if matches!(node, ExprNode::Empty) {
        return Ok(InternResult {
            index: 0,
            needs_promote: false,
        });
    }
    for (i, &existing) in pool.iter().enumerate().skip(1) {
        if existing == node {
            return Ok(InternResult {
                index: i as u16,
                needs_promote: false,
            });
        }
    }
    if let Some(i) = pool
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(idx, &n)| matches!(n, ExprNode::Empty).then_some(idx))
    {
        pool[i] = node;
        let active = active_expr_count(pool);
        let needs_promote = pool.len() < GRAMMAR_CAPACITY && active * 4 >= pool.len() * 3;
        return Ok(InternResult {
            index: i as u16,
            needs_promote,
        });
    }

    // pool full: evict first unreferenced slot via 256-bit bitmap
    let mut ref_bits = [0u64; 4];
    for &n in pool.iter().skip(1) {
        mark_children(n, &mut ref_bits);
    }
    let scan_end = pool.len().min(GRAMMAR_CAPACITY);
    for i in 1..scan_end {
        if (ref_bits[i >> 6] & (1u64 << (i & 63))) == 0 {
            pool[i] = node;
            return Ok(InternResult {
                index: i as u16,
                needs_promote: pool.len() < GRAMMAR_CAPACITY,
            });
        }
    }
    Err(GrammarError::PoolExhausted)
}

/// bind signal or mark motif; ok(true) signals promotion below LEXICON_CAPACITY
pub fn bind_lexicon_slice(
    lexicon: &mut [LexiconEntry],
    lex_len: &mut u8,
    symbol_bits: u64,
    expr_idx: u16,
    confidence: f32,
    now_tick: u32,
) -> Result<bool, GrammarError> {
    let cap = lexicon.len();
    if cap == 0 {
        return Err(GrammarError::LexiconOverflow { len: 0 });
    }
    let expr_u8 = expr_idx.min(u8::MAX as u16) as u8;
    let active = (*lex_len as usize).min(cap);

    for entry in &mut lexicon[..active] {
        if entry.occupied() && entry.symbol_bits == symbol_bits && entry.expr_idx == expr_u8 {
            let prev_q = entry.conf_occ & 0x7F;
            let prev = entry.confidence();
            let target = clamp_finite(confidence, 0.0, 1.0);
            let blended = 0.7 * prev + 0.3 * target;
            let mut next = LexiconEntry::pack(
                symbol_bits,
                expr_u8,
                blended,
                entry.uses.saturating_add(1),
                now_tick,
            );
            let next_q = next.conf_occ & 0x7F;
            if target < prev && next_q == prev_q && prev_q > 0 {
                next.conf_occ = 0x80 | (prev_q - 1);
            }
            *entry = next;
            return Ok(false);
        }
    }

    if active < cap {
        lexicon[active] = LexiconEntry::pack(symbol_bits, expr_u8, confidence, 1, now_tick);
        *lex_len = (active + 1).min(u8::MAX as usize) as u8;
        let needs_promote = cap < LEXICON_CAPACITY && (*lex_len as usize) >= cap;
        return Ok(needs_promote);
    }

    // k=8 tournament eviction scored by confidence + 0.05 * uses
    let mut victim = 0usize;
    let mut worst_score = f32::INFINITY;
    for k in 0u64..8 {
        let idx = (quick_hash(now_tick as u64, symbol_bits, k) as usize) % cap;
        let e = lexicon[idx];
        let score = e.confidence() + 0.05 * (e.uses as f32);
        if score < worst_score {
            worst_score = score;
            victim = idx;
        }
    }
    lexicon[victim] = LexiconEntry::pack(symbol_bits, expr_u8, confidence, 1, now_tick);
    Ok(cap < LEXICON_CAPACITY)
}

pub fn decode_symbol(
    lexicon: &[LexiconEntry],
    lex_len: u8,
    symbol_bits: u64,
    ablate_signals: bool,
    ablate_grammar: bool,
) -> Option<u16> {
    if ablate_signals || ablate_grammar {
        return None;
    }
    let count = (lex_len as usize).min(lexicon.len());
    let mut best: Option<(u32, f32, u16)> = None;
    for entry in &lexicon[..count] {
        if !entry.occupied() {
            continue;
        }
        let dist = (entry.symbol_bits ^ symbol_bits).count_ones();
        let conf = entry.confidence();
        if dist <= 4 && conf >= 0.20 {
            let replace = match best {
                None => true,
                Some((bd, bc, _)) => dist < bd || (dist == bd && conf > bc),
            };
            if replace {
                best = Some((dist, conf, entry.expr_idx as u16));
            }
        }
    }
    best.map(|(_, _, idx)| idx)
}

pub fn extract_expr_motor(pool: &[ExprNode], idx: u16, depth: u8) -> Option<(u8, u8)> {
    if depth >= 8 {
        return None;
    }
    let &node = pool.get(idx as usize)?;
    match node {
        ExprNode::MotorAtom { prim, param } => Some((prim, param)),
        ExprNode::Seq { lhs, rhs } => extract_expr_motor(pool, lhs, depth + 1)
            .or_else(|| extract_expr_motor(pool, rhs, depth + 1)),
        ExprNode::Cause { effect, .. } => extract_expr_motor(pool, effect, depth + 1),
        ExprNode::Cond {
            then_br, else_br, ..
        } => extract_expr_motor(pool, then_br, depth + 1)
            .or_else(|| extract_expr_motor(pool, else_br, depth + 1)),
        ExprNode::Loop { body, .. } => extract_expr_motor(pool, body, depth + 1),
        ExprNode::ExpectOther { action, .. } => extract_expr_motor(pool, action, depth + 1),
        ExprNode::Empty | ExprNode::SensorPred { .. } | ExprNode::Neg { .. } => None,
    }
}

pub fn eval_expr_pred(
    pool: &[ExprNode],
    idx: u16,
    sensors: &[u8; 8],
    depth: u8,
) -> bool {
    if depth >= 8 {
        return false;
    }
    let Some(&node) = pool.get(idx as usize) else {
        return false;
    };
    match node {
        ExprNode::SensorPred {
            field,
            threshold_bin,
            greater_than,
        } => {
            let v = sensors[(field as usize) & 7];
            if greater_than {
                v > threshold_bin
            } else {
                v <= threshold_bin
            }
        }
        ExprNode::Neg { inner } => !eval_expr_pred(pool, inner, sensors, depth + 1),
        ExprNode::Seq { lhs, rhs } => {
            eval_expr_pred(pool, lhs, sensors, depth + 1)
                && eval_expr_pred(pool, rhs, sensors, depth + 1)
        }
        ExprNode::Cause { cause, effect } => {
            !eval_expr_pred(pool, cause, sensors, depth + 1)
                || eval_expr_pred(pool, effect, sensors, depth + 1)
        }
        ExprNode::Cond {
            cond,
            then_br,
            else_br,
        } => {
            if eval_expr_pred(pool, cond, sensors, depth + 1) {
                eval_expr_pred(pool, then_br, sensors, depth + 1)
            } else {
                eval_expr_pred(pool, else_br, sensors, depth + 1)
            }
        }
        ExprNode::Loop { cond, .. } | ExprNode::ExpectOther { cond, .. } => {
            eval_expr_pred(pool, cond, sensors, depth + 1)
        }
        ExprNode::Empty | ExprNode::MotorAtom { .. } => false,
    }
}

pub fn active_expr_count(pool: &[ExprNode]) -> usize {
    pool.iter()
        .skip(1)
        .filter(|n| !matches!(n, ExprNode::Empty))
        .count()
}
