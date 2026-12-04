//! Core deterministic primitives, canonical clocks, generational arenas,
//! ablation flags, and compressed snapshot hashing for `unosim`.

pub mod config;
pub mod ids;
pub mod math;
pub mod rng;
pub mod snapshot;
pub mod time;

pub use config::{AblationConfig, ProfileConfig, ProfileKind, ScaleConfig};
pub use ids::{AgentId, AssemblyId, AssemblyMarker, ChunkId, GenId, ItemId, SoaPool};
pub use rng::DetRng;
pub use snapshot::{SNAPSHOT_MAGIC, SNAPSHOT_SCHEMA_VERSION, SnapshotError, load_snapshot, save_snapshot, state_hash};
pub use time::{
    MINUTES_PER_TICK, TICKS_PER_DAY, TICKS_PER_HOUR, TICKS_PER_YEAR, Tick,
};
