//! V5 Simulation orchestrator: deterministic `O(due)` 4-color checkerboard + GlobalSync
//! `WorldSim`, tiered RAM + SQLite provenance spill, and per-mechanic soundness verification.

pub mod archive;
pub mod provenance;
pub mod soundness;
pub mod world;

pub use archive::{ArchiveMeta, WorldArchive, decode_keyframe_zst, encode_keyframe_zst};
pub use provenance::{ChronicleDb, ProvenanceEdge, ProvenanceRing};
pub use soundness::{SoundnessCheck, SoundnessReport, run_soundness_suite};
pub use world::{
    ChunkPopulation, DynamicWorldKeyframe, StepProfile, WorldItem, WorldMetrics, WorldSim,
    YearlyPeakTelemetry, YearlySummary, run_sweep, run_sweep_to_archive, run_sweep_with_observer,
};
