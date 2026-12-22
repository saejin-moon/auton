//! Core foundational primitives for `auton`.
//!
//! Provides deterministic clock, typed generational handles and slot pool,
//! deterministic `f32` math primitives, counter-based ChaCha8 PRNG,
//! simulation/ablation/scale configuration, and integrity-checked snapshot framing.

pub mod config;
pub mod ids;
pub mod math;
pub mod rng;
pub mod snapshot;
pub mod time;

pub use config::{AblationConfig, ConfigError, ProfileConfig, ProfileKind, ScaleConfig};
pub use ids::{
    AgentId, AgentMarker, AssemblyId, AssemblyMarker, ChunkId, ChunkMarker, GenId, ItemId,
    ItemMarker, PoolError, SlotPool,
};
pub use rng::{DetRng, RngError, fast_unit_f32, quick_hash, quick_unit_and_param};
pub use snapshot::{
    DEFAULT_MAX_SNAPSHOT_BYTES, SNAPSHOT_MAGIC, SNAPSHOT_SCHEMA_VERSION, SnapshotError,
    SnapshotHeader, SnapshotLimits, decode_snapshot, encode_snapshot, load_snapshot,
    load_snapshot_with_limits, save_snapshot, state_hash,
};
pub use time::{
    DAYS_PER_YEAR, MINUTES_PER_TICK, TICKS_PER_DAY, TICKS_PER_HOUR, TICKS_PER_YEAR, Tick,
    TimeError,
};
