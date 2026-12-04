//! V5 Simulation orchestrator: deterministic `O(due)` 4-color checkerboard + GlobalSync
//! `WorldSim`, tiered RAM + SQLite provenance spill, and per-mechanic soundness verification.

pub mod provenance;
pub mod soundness;
pub mod world;

pub use provenance::{ChronicleDb, ProvenanceEdge, ProvenanceRing};
pub use soundness::{SoundnessCheck, SoundnessReport, run_soundness_suite};
pub use world::{
    ChunkPopulation, StepProfile, WorldItem, WorldMetrics, WorldSim, YearlySummary, run_sweep,
    run_sweep_with_observer,
};
