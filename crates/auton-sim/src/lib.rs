//! deterministic world tick scheduler, chunk containers, provenance log,
//! sharded zstd sqlite archives, and soundness checks

mod archive;
mod chunk;
mod provenance;
mod soundness;
mod types;
mod world;
mod world_telemetry;

pub use types::{
    ARCHIVE_SCHEMA_VERSION, ASSEMBLY_REACH_M, ArchiveClimateMeta, ArchiveError, ArchiveLimits,
    ArchiveMeta, AsyncArchiveWriter, CALM_DECISION_STRIDE, CHUNKS_PER_SHARD, ChunkPopulation,
    ChronicleDb, DEFAULT_IFRAME_INTERVAL, DynamicWorldKeyframe, ENCOUNTER_INTERRUPT_DIST,
    EncodedShard, ExecutionBackend, ExtractedAgent, ExtractedAssembly, ExtractedTileSample,
    ExtractedYear, IframeState, MAX_CHUNK_ITEMS, MAX_DECISION_STRIDE,
    MAX_PENDING_SPILL, MAX_WORLD_ASSEMBLIES, MID_DECISION_STRIDE, MIN_DECISION_STRIDE,
    ProvenanceEdge, ProvenanceError, ProvenanceRing, ShardData, ShardedYearPayload, SimError,
    SnapshotHeader, SoundnessCheck, SoundnessReport, StepProfile, SweepArchiveOpts, WorldArchive,
    WorldItem, WorldMetrics, WorldSim, YearlyPeakTelemetry, YearlySummary, decode_keyframe_zst,
    encode_keyframe_zst, encode_sharded_year, run_soundness_suite, run_sweep,
    run_sweep_to_archive, run_sweep_to_archive_opts, run_sweep_with_observer,
    run_sweep_with_observer_backend,
};
