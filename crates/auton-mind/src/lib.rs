//! Clean-slate implementation for `auton-mind`.
//!
//! Zero `unsafe` code, zero global mutable state, zero implicit I/O.

use auton_core::ids::{AgentMarker, GenId};
use auton_core::rng::RngError;
use std::fmt;

/// Typed generational agent identifier aligned with `auton-core`.
pub type AgentId = GenId<AgentMarker>;

#[inline]
pub(crate) fn is_valid_f32(x: f32) -> bool {
    x.is_finite() && !(x == 0.0 && x.is_sign_negative())
}

/// Crate-level error unifying domain errors across `auton-mind`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MindError {
    Arena(ArenaError),
    Slab(SlabError),
    Belief(BeliefError),
    Empowerment(EmpowermentError),
    Grammar(GrammarError),
    Option(OptionError),
    Social(SocialError),
    Wheel(WheelError),
    Rng(RngError),
}

impl fmt::Display for MindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for MindError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArenaError {
    NonFiniteField { field: &'static str },
    InvalidFlags { flags: u8 },
    InvalidMatingCue { value: u8 },
    InvalidAgentId,
    Slab(SlabError),
    Social(SocialError),
}

impl fmt::Display for ArenaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ArenaError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlabError {
    InvalidTier { tier: u8 },
    IndexOverflow { index: usize },
    ReservedNullHandle,
    InvalidHandle { tier: u8, index: usize },
    StaleHandle { tier: u8, index: usize },
    AlreadyFree { tier: u8, index: usize },
    SliceTooLarge { len: usize, max: usize },
    CorruptFreeList { tier: u8, index: usize },
    Empowerment(EmpowermentError),
}

impl fmt::Display for SlabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SlabError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeliefError {
    InvalidMotorPrim { prim: u8 },
    HighWaterOverflow { len: usize },
}

impl fmt::Display for BeliefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for BeliefError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmpowermentError {
    InvalidGeometry { len: usize },
    InvalidActionId { action_id: u8 },
}

impl fmt::Display for EmpowermentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for EmpowermentError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrammarError {
    InvalidExprIndex { index: u16, cap: usize },
    LexiconOverflow { len: usize },
    PoolExhausted,
}

impl fmt::Display for GrammarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for GrammarError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionError {
    InvalidPrimitive { value: u8 },
    InvalidParam { value: u8 },
    InvalidStepLen { len: usize },
    InvalidMask { mask: u64, len: usize },
    Rng(RngError),
}

impl fmt::Display for OptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for OptionError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocialError {
    InvalidGeometry { len: usize },
    InvalidSignalChannel { value: u8 },
    NonFiniteRate,
    NonFiniteDialect,
    Rng(RngError),
}

impl fmt::Display for SocialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SocialError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WheelError {
    ZeroHorizon,
    EmptyBuckets,
    PastTick { target: u64, current: u64 },
}

impl fmt::Display for WheelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for WheelError {}


pub mod arena;
pub mod belief;
pub mod empowerment;
pub mod grammar;
pub mod options;
pub mod slab;
pub mod social;
pub mod wheel;

// -----------------------------------------------------------------------------
// Flat re-exports
// -----------------------------------------------------------------------------

pub use arena::{
    AgentHandles, AgentMind, HOT_FLAGS_MASK, HOT_FLAG_ALIVE, HOT_FLAG_HELD_ITEM, HOT_FLAG_MOUNTED,
    HotAgentState, ObservableSurface,
};
pub use belief::{
    ChunkTile, EPISODE_CAPACITY, Episode, actr_activation, recall_salient_cached,
    record_episode_slice,
};
pub use empowerment::{
    ContextQuery, FORWARD_MODEL_CAPACITY, ForwardTransition, ForwardUpdate, estimate_empowerment,
    outcome_bucket, predict_action_stats, quantize_context_and_external, quantize_external_scene,
    query_context_model, rehash_forward_slice, update_forward_slice,
};
pub use grammar::{
    ExprNode, GRAMMAR_CAPACITY, InternResult, LEXICON_CAPACITY, LexiconEntry, PeerPattern,
    active_expr_count, bind_lexicon_slice, decode_symbol, eval_expr_pred, extract_expr_motor,
    intern_expr_slice,
};
pub use options::{
    ImitationResult, MAX_OPTION_STEPS, MotorPrim, OPTION_CAPACITY, ObservedMotorTrace, OptionStep,
    TypedOption, imitate_observed_slice,
};
pub use slab::{MindSlab, SlabHandle, TierPool};
pub use social::{
    CachedPhenotype, Genome64, ImitationBias, LocomotionMode, ReproMode, SignalChannel,
    SignalPacket, TOM_CAPACITY, TomModel, dialect_intelligibility, dialect_quantized_u16,
    drift_dialect, find_tom, meta_contrast_salience, record_social_slice, rehash_tom_slice,
};
pub use wheel::{LocalWheel, TimingWheel};
