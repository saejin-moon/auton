//! V5 `EvoMind`: Hot/Cold SoA agent arenas, hierarchical timing wheel, bounded ACT-R
//! episodic traces, Typed Hierarchical Options, sparse forward world-model with
//! Compression-Progress Curiosity & heuristic-free Empowerment, recursive `GrammarExpr`
//! + plastic `Lexicon`, polygenic `Genome64`, and portable POPCNT Meta-Contrast Ratio.

pub mod arena;
pub mod belief;
pub mod empowerment;
pub mod grammar;
pub mod options;
pub mod social;
pub mod wheel;

pub use arena::{ColdAgentMind, HotAgentState, ObservableSurface};
pub use belief::{
    ChunkTile, EPISODE_CAPACITY, Episode, actr_activation, recall_salient_location,
    record_episode_hw,
};
pub use empowerment::{
    FORWARD_MODEL_CAPACITY, ForwardTransition, estimate_empowerment, outcome_bucket,
    predict_action_stats, quantize_context, quantize_external_scene, query_context_model,
    update_forward_model,
};
pub use grammar::{
    ExprNode, GRAMMAR_CAPACITY, LEXICON_CAPACITY, LexiconEntry, PeerPattern, active_expr_count,
    bind_lexicon_symbol, decode_symbol, eval_expr_pred, extract_expr_motor, intern_expr,
};
pub use options::{
    MAX_OPTION_STEPS, MotorPrim, OPTION_CAPACITY, ObservedMotorTrace, OptionStep, TypedOption,
    imitate_observed_trace,
};
pub use social::{
    Genome64, ImitationBias, LocomotionMode, ReproMode, SignalChannel, SignalPacket, TOM_CAPACITY,
    TomModel, dialect_intelligibility, dialect_quantized_u16, drift_dialect,
    meta_contrast_salience, record_social_outcome,
};
pub use wheel::TimingWheel;
