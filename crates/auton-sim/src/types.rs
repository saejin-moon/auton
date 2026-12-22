//! Shared public DTOs, errors, constants, and facade wrapper types for `auton-sim`.

use crate::archive::{
    ArchiveMetaExt, AsyncArchiveWriterInner, IframeStateInner, WorldArchiveInner,
    decode_keyframe_zst_inner, encode_keyframe_zst_inner, encode_sharded_year_inner,
};
use crate::chunk::ChunkState;
use crate::provenance::{ChronicleDbInner, ProvenanceRingInner};
use crate::soundness::run_soundness_suite_inner;
use crate::world::{WorldSimInner, run_sweep_inner, run_sweep_to_archive_opts_inner};
use auton_core::{
    AblationConfig, AgentMarker, AssemblyMarker, ConfigError, GenId, ItemMarker, PoolError,
    ProfileConfig, ProfileKind, Tick,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Spatial chunks grouped per content-addressed archive shard.
pub const CHUNKS_PER_SHARD: usize = 64;

/// Default interval (in simulation years) between full Zstd I-frame shard snapshots.
pub const DEFAULT_IFRAME_INTERVAL: u32 = 10;

/// Clean-slate archive schema version (no legacy `v1` decoder).
pub const ARCHIVE_SCHEMA_VERSION: u32 = 2;

/// Maximum ground items stored per chunk before mass-conserving merge.
pub const MAX_CHUNK_ITEMS: usize = 64;

/// Maximum live structural assemblies across a world.
pub const MAX_WORLD_ASSEMBLIES: usize = 2048;

/// Maximum reach in meters for assembly interaction.
pub const ASSEMBLY_REACH_M: f32 = 8.5;

/// Hard upper bound on buffered provenance spill records.
pub const MAX_PENDING_SPILL: usize = 65_536;

/// Shortest adaptive decision wakeup stride (ticks).
pub const MIN_DECISION_STRIDE: u64 = 6;

/// Low-reserve idle adaptive decision wakeup stride (ticks).
pub const MID_DECISION_STRIDE: u64 = 12;

/// Healthy idle adaptive decision wakeup stride (ticks).
pub const CALM_DECISION_STRIDE: u64 = 24;

/// Longest isolated calm adaptive decision wakeup stride (ticks).
pub const MAX_DECISION_STRIDE: u64 = 72;

/// Manhattan tile radius triggering peer wakeup on encounter (`t + 1`).
pub const ENCOUNTER_INTERRUPT_DIST: u16 = 8;

/// Typed simulation errors replacing panics and untyped strings.
#[derive(Debug)]
pub enum SimError {
    InvalidGridDimensions { width: u32, height: u32 },
    Config(ConfigError),
    TickOverflow,
    Pool(PoolError),
    NonFiniteState { context: String },
    Archive(ArchiveError),
    Provenance(ProvenanceError),
    GpuInit(String),
    Io(std::io::Error),
}

impl core::fmt::Display for SimError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidGridDimensions { width, height } => {
                write!(f, "invalid grid dimensions: {width}x{height}")
            }
            Self::Config(e) => write!(f, "configuration error: {e}"),
            Self::TickOverflow => f.write_str("simulation tick overflowed u64::MAX"),
            Self::Pool(e) => write!(f, "slot pool error: {e}"),
            Self::NonFiniteState { context } => write!(f, "non-finite simulation state: {context}"),
            Self::Archive(e) => write!(f, "archive error: {e}"),
            Self::Provenance(e) => write!(f, "provenance error: {e}"),
            Self::GpuInit(msg) => write!(f, "GPU initialization error: {msg}"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for SimError {}

/// Typed archive encoding, integrity, schema, and SQLite errors.
#[derive(Debug)]
pub enum ArchiveError {
    InvalidMagic,
    UnsupportedSchemaVersion { found: u32, expected: u32 },
    ChecksumMismatch,
    DecompressionLimitExceeded { limit_bytes: usize },
    TrailingBytes { count: usize },
    MissingMetaKey { key: String },
    InvalidMetaValue { key: String, value: String },
    MissingShard { year: u32, shard_id: u32 },
    MissingBaseShard { base_year: u32, shard_id: u32 },
    EmptyArchive,
    Sqlite(rusqlite::Error),
    Codec(String),
    Io(std::io::Error),
    WriterStopped,
    WriterPanicked,
    CleanupFailed { path: String, message: String },
}

impl core::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidMagic => f.write_str("invalid archive frame magic"),
            Self::UnsupportedSchemaVersion { found, expected } => {
                write!(f, "unsupported archive schema version {found} (expected {expected})")
            }
            Self::ChecksumMismatch => f.write_str("archive payload BLAKE3 checksum mismatch"),
            Self::DecompressionLimitExceeded { limit_bytes } => {
                write!(f, "decompressed archive blob exceeded {limit_bytes} bytes")
            }
            Self::TrailingBytes { count } => {
                write!(f, "unexpected {count} trailing bytes in archive frame")
            }
            Self::MissingMetaKey { key } => write!(f, "missing world_meta key: {key}"),
            Self::InvalidMetaValue { key, value } => {
                write!(f, "invalid world_meta value for {key}: {value:?}")
            }
            Self::MissingShard { year, shard_id } => {
                write!(f, "missing shard {shard_id} for year {year}")
            }
            Self::MissingBaseShard { base_year, shard_id } => {
                write!(f, "missing base shard {shard_id} from year {base_year}")
            }
            Self::EmptyArchive => f.write_str("archive contains no completed years"),
            Self::Sqlite(e) => write!(f, "SQLite error: {e}"),
            Self::Codec(msg) => write!(f, "archive codec error: {msg}"),
            Self::Io(e) => write!(f, "archive I/O error: {e}"),
            Self::WriterStopped => f.write_str("async archive writer channel closed"),
            Self::WriterPanicked => f.write_str("async archive writer thread panicked"),
            Self::CleanupFailed { path, message } => {
                write!(f, "failed to clean up {path}: {message}")
            }
        }
    }
}

impl std::error::Error for ArchiveError {}

/// Typed provenance ring buffer and chronicle database errors.
#[derive(Debug)]
pub enum ProvenanceError {
    EdgeIdOverflow,
    Sqlite(rusqlite::Error),
}

impl core::fmt::Display for ProvenanceError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::EdgeIdOverflow => f.write_str("provenance edge ID overflowed u64::MAX"),
            Self::Sqlite(e) => write!(f, "provenance SQLite error: {e}"),
        }
    }
}

impl std::error::Error for ProvenanceError {}

/// Execution backend selection decoupled from `auton-gpu` concrete internals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionBackend {
    #[default]
    Cpu,
    Auto,
    Gpu,
}

/// Bounds enforced when decoding compressed archive blobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveLimits {
    pub max_decompressed_bytes: usize,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_decompressed_bytes: 1024 * 1024 * 1024,
        }
    }
}

/// Per-phase timing and dispatch telemetry accumulated during profiled stepping.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepProfile {
    pub ticks: u64,
    pub wheel_drain_ns: u64,
    pub ca_physics_ns: u64,
    pub phase1_agents_ns: u64,
    pub phase1_barrier_ns: u64,
    pub phase2_portals_ns: u64,
    pub phase2_assemblies_ns: u64,
    pub reschedule_ns: u64,
    pub rayon_color_calls: u64,
    pub seq_color_calls: u64,
}

/// Annual extreme telemetry with spatial coordinates and optional assembly source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct YearlyPeakTelemetry {
    pub max_temp_c: f32,
    pub max_temp_x: u16,
    pub max_temp_y: u16,
    pub peak_pathogen: f32,
    pub peak_pathogen_x: u16,
    pub peak_pathogen_y: u16,
    pub max_current_a: f32,
    pub max_current_x: u16,
    pub max_current_y: u16,
    pub max_current_asm_id: Option<u64>,
    pub max_altitude_m: f32,
    pub max_altitude_x: u16,
    pub max_altitude_y: u16,
    pub max_altitude_asm_id: Option<u64>,
}

/// Per-year aggregate simulation telemetry persisted in `yearly_summaries`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct YearlySummary {
    pub year: u32,
    pub tick: u64,
    pub population: usize,
    pub total_births: u64,
    pub total_deaths: u64,
    pub total_migrations: u64,
    pub active_chunks: usize,
    pub mean_body_mass_kg: f32,
    pub mean_thermal_pref_c: f32,
    pub mean_homeothermy: f32,
    pub mean_affiliation_polarity: f32,
    pub mean_offspring_investment: f32,
    pub repro_counts: [u32; 4],
    pub loco_counts: [u32; 3],
    pub live_assemblies: usize,
    pub max_assembly_nodes: usize,
    pub max_temp_c: f32,
    pub max_current_a: f32,
    pub max_altitude_m: f32,
    pub peak_pathogen_load: f32,
    pub active_marks: usize,
    pub distinct_options_active: usize,
    pub mean_option_depth: f32,
    pub grammar_nodes_total: usize,
    pub lexicon_bindings_total: usize,
    pub mean_dialect_divergence: f32,
    pub mean_valence: f32,
    pub mean_attachment: f32,
    pub mean_fear: f32,
}

/// End-of-sweep summary metrics including full and config-excluded canonical hashes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldMetrics {
    pub start_population: usize,
    pub end_population: usize,
    pub min_population: usize,
    pub max_population: usize,
    pub total_births: u64,
    pub total_deaths: u64,
    pub total_migrations: u64,
    pub social_contacts: u64,
    pub provisions: u64,
    pub force_impulses: u64,
    pub signal_exchanges: u64,
    pub scent_emissions: u64,
    pub marks_scratched: u64,
    pub excavations: u64,
    pub assemblies_created: u64,
    pub em_pulses_emitted: u64,
    pub live_assemblies: usize,
    pub max_assembly_nodes: usize,
    pub max_temp_c: f32,
    pub max_current_a: f32,
    pub max_altitude_m: f32,
    pub peak_pathogen_load: f32,
    pub active_chunks: usize,
    pub active_marks: usize,
    pub distinct_options_active: usize,
    pub mean_option_depth: f32,
    pub grammar_nodes_total: usize,
    pub lexicon_bindings_total: usize,
    pub mean_dialect_divergence: f32,
    pub mean_valence: f32,
    pub mean_attachment: f32,
    pub mean_fear: f32,
    pub agent_slot_pool_len: usize,
    pub state_hash_hex: String,
    pub state_hash_no_cfg_hex: String,
}

/// Opaque ground item handle contract (domain fields finalized with `auton-ca`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldItem {
    pub id: GenId<ItemMarker>,
    pub x: u16,
    pub y: u16,
    pub temp_k: f32,
    pub age_ticks: u32,
    pub payload: Vec<u8>,
}

/// Opaque per-chunk disjoint organism and ground-item population container.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkPopulation {
    _inner: ChunkState,
}

/// Seed-stripped dynamic world keyframe omitting deterministic static base terrain & portals.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynamicWorldKeyframe {
    pub config: ProfileConfig,
    pub tick: Tick,
    pub grid_width: u16,
    pub grid_height: u16,
    pub payload: Vec<u8>,
}

/// Climate parameters persisted in `world_meta`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArchiveClimateMeta {
    pub warm_edge_temp_c: f32,
    pub lat_temp_span_c: f32,
    pub wind_from_east: bool,
    pub axial_tilt_deg: f32,
}

/// Archive metadata row stored in `world_meta`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveMeta {
    pub schema_version: u32,
    pub world_seed: u64,
    pub grid_width: u32,
    pub grid_height: u32,
    pub tile_meters: f32,
    pub profile: ProfileKind,
    pub initial_agents: usize,
    pub climate: ArchiveClimateMeta,
    pub ablations: AblationConfig,
}

impl ArchiveMeta {
    pub fn from_sim(sim: &WorldSim, initial_agents: usize) -> Self {
        ArchiveMeta::from_sim_inner(&sim.inner, initial_agents)
    }
}

/// Global simulation state header stored once per archived year.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotHeader {
    pub config: ProfileConfig,
    pub tick: Tick,
    pub grid_width: u16,
    pub grid_height: u16,
    pub total_chunks: u32,
    pub num_shards: u32,
    pub payload: Vec<u8>,
}

/// 64-chunk spatial shard decoded lazily without hydrating the whole world.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShardData {
    pub shard_id: u32,
    pub start_chunk: u32,
    pub payload: Vec<u8>,
}

/// Encoded shard record ready for content-addressed insertion into `shard_blobs`.
#[derive(Debug, Clone)]
pub struct EncodedShard {
    pub shard_id: u32,
    pub is_delta: bool,
    pub base_year: u32,
    pub content_hash: [u8; 32],
    pub raw_len: u32,
    pub zstd_blob: Vec<u8>,
}

/// Complete encoded payload for one archived simulation year.
#[derive(Debug, Clone)]
pub struct ShardedYearPayload {
    pub header_blob: Vec<u8>,
    pub shards: Vec<EncodedShard>,
}

/// Retains latest I-frame raw shard bytes for Zstd dictionary P-frame encoding and BLAKE3 dedup.
#[derive(Debug, Clone)]
pub struct IframeState {
    pub interval: u32,
    inner: IframeStateInner,
}

impl Default for IframeState {
    fn default() -> Self {
        Self::new(DEFAULT_IFRAME_INTERVAL)
    }
}

impl IframeState {
    pub fn new(interval: u32) -> Self {
        let inner = IframeStateInner::new(interval);
        Self {
            interval: inner.interval,
            inner,
        }
    }
}

/// One causal provenance edge recorded by the simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceEdge {
    pub tick: u64,
    pub actor_id: u64,
    pub verb: u8,
    pub target_id: u64,
    pub cause_edge_id: u64,
}

/// Standalone bundled SQLite cold chronicle archive for provenance edges.
pub struct ChronicleDb {
    inner: ChronicleDbInner,
}

impl ChronicleDb {
    pub fn open(path: &Path) -> Result<Self, ProvenanceError> {
        Ok(Self {
            inner: ChronicleDbInner::open(path)?,
        })
    }

    pub fn insert_batch(&mut self, batch: &[(u64, ProvenanceEdge)]) -> Result<(), ProvenanceError> {
        self.inner.insert_batch(batch)
    }

    pub fn count_edges(&self) -> Result<u64, ProvenanceError> {
        self.inner.count_edges()
    }
}

/// Bounded in-RAM causal ring buffer spilling oldest edges to `ChronicleDb` when enabled.
pub struct ProvenanceRing {
    pub(crate) inner: ProvenanceRingInner,
}

impl ProvenanceRing {
    pub fn new(capacity: usize, db: Option<ChronicleDb>) -> Self {
        Self {
            inner: ProvenanceRingInner::new(capacity, db.map(|d| d.inner)),
        }
    }

    pub fn with_start_id(capacity: usize, db: Option<ChronicleDb>, start_edge_id: u64) -> Self {
        Self {
            inner: ProvenanceRingInner::with_start_id(capacity, db.map(|d| d.inner), start_edge_id),
        }
    }

    pub fn record(
        &mut self,
        tick: Tick,
        actor_id: u64,
        verb: u8,
        target_id: u64,
        cause_edge_id: u64,
    ) -> Result<u64, ProvenanceError> {
        self.inner
            .record(tick, actor_id, verb, target_id, cause_edge_id)
    }

    pub fn flush_spill(&mut self) -> Result<(), ProvenanceError> {
        self.inner.flush_spill()
    }

    pub fn flush_all(&mut self) -> Result<(), ProvenanceError> {
        self.inner.flush_all()
    }

    pub fn drain_all(&mut self) -> Vec<(u64, ProvenanceEdge)> {
        self.inner.drain_all()
    }

    pub fn ram_len(&self) -> usize {
        self.inner.ram_len()
    }

    pub fn spill_drops(&self) -> u64 {
        self.inner.spill_drops()
    }
}

/// Single-file SQLite WAL world archive with 64-chunk sharding, Zstd dict P-frames, and checkpoints.
pub struct WorldArchive {
    inner: WorldArchiveInner,
}

impl WorldArchive {
    pub fn create(path: &Path, meta: &ArchiveMeta) -> Result<Self, ArchiveError> {
        Ok(Self {
            inner: WorldArchiveInner::create(path, meta)?,
        })
    }

    pub fn open_for_resume(path: &Path) -> Result<Self, ArchiveError> {
        Ok(Self {
            inner: WorldArchiveInner::open_for_resume(path)?,
        })
    }

    pub fn open_readonly(path: &Path) -> Result<Self, ArchiveError> {
        Ok(Self {
            inner: WorldArchiveInner::open_readonly(path)?,
        })
    }

    pub fn write_year_with_edges(
        &mut self,
        year: u32,
        summary: &YearlySummary,
        peaks: &YearlyPeakTelemetry,
        keyframe_blob: &[u8],
        edges: &[(u64, ProvenanceEdge)],
    ) -> Result<(), ArchiveError> {
        self.inner
            .write_year_with_edges(year, summary, peaks, keyframe_blob, edges)
    }

    pub fn write_sharded_year_with_edges(
        &mut self,
        year: u32,
        summary: &YearlySummary,
        peaks: &YearlyPeakTelemetry,
        payload: &ShardedYearPayload,
        edges: &[(u64, ProvenanceEdge)],
    ) -> Result<(), ArchiveError> {
        self.inner
            .write_sharded_year_with_edges(year, summary, peaks, payload, edges)
    }

    pub fn write_provenance_batch(
        &mut self,
        edges: &[(u64, ProvenanceEdge)],
    ) -> Result<(), ArchiveError> {
        self.inner.write_provenance_batch(edges)
    }

    pub fn write_checkpoint(
        &mut self,
        tick: u64,
        year: u32,
        blob: &[u8],
    ) -> Result<(), ArchiveError> {
        self.inner.write_checkpoint(tick, year, blob)
    }

    pub fn read_checkpoint(&self) -> Result<Option<(u64, u32, Vec<u8>)>, ArchiveError> {
        self.inner.read_checkpoint()
    }

    pub fn clear_checkpoint(&mut self) -> Result<(), ArchiveError> {
        self.inner.clear_checkpoint()
    }

    pub fn read_meta(&self) -> Result<ArchiveMeta, ArchiveError> {
        self.inner.read_meta()
    }

    pub fn read_years(&self) -> Result<Vec<u32>, ArchiveError> {
        self.inner.read_years()
    }

    pub fn read_summaries(&self) -> Result<BTreeMap<u32, YearlySummary>, ArchiveError> {
        self.inner.read_summaries()
    }

    pub fn read_peaks(&self) -> Result<BTreeMap<u32, YearlyPeakTelemetry>, ArchiveError> {
        self.inner.read_peaks()
    }

    pub fn read_birth_edges(&self) -> Result<BTreeMap<u64, (u64, Option<u64>)>, ArchiveError> {
        self.inner.read_birth_edges()
    }

    pub fn read_max_edge_id(&self) -> Result<u64, ArchiveError> {
        self.inner.read_max_edge_id()
    }

    pub fn read_year_header(&self, year: u32) -> Result<SnapshotHeader, ArchiveError> {
        self.inner.read_year_header(year)
    }

    pub fn read_year_shard(&self, year: u32, shard_id: u32) -> Result<ShardData, ArchiveError> {
        self.inner.read_year_shard(year, shard_id)
    }

    pub fn read_year_shards(
        &self,
        year: u32,
        shard_ids: Option<&[u32]>,
    ) -> Result<Vec<ShardData>, ArchiveError> {
        self.inner.read_year_shards(year, shard_ids)
    }

    pub fn read_year_keyframe(&self, year: u32) -> Result<DynamicWorldKeyframe, ArchiveError> {
        self.inner.read_year_keyframe(year)
    }

    pub fn resume_latest_sim(&self) -> Result<(WorldSim, u32, u64, bool), ArchiveError> {
        let (inner, year, tick, mid_year) = self.inner.resume_latest_sim()?;
        Ok((WorldSim { inner }, year, tick, mid_year))
    }

    pub fn finalize(self) -> Result<(), ArchiveError> {
        self.inner.finalize()
    }
}

/// Bounded `sync_channel(2)` writer offloading SQLite commits from the simulation loop.
pub struct AsyncArchiveWriter {
    inner: AsyncArchiveWriterInner,
}

impl AsyncArchiveWriter {
    pub fn spawn(arch: WorldArchive) -> Self {
        Self {
            inner: AsyncArchiveWriterInner::spawn(arch.inner),
        }
    }

    pub fn send_prov_batch(&self, edges: Vec<(u64, ProvenanceEdge)>) -> Result<(), ArchiveError> {
        self.inner.send_prov_batch(edges)
    }

    pub fn send_year(
        &self,
        year: u32,
        summary: YearlySummary,
        peaks: YearlyPeakTelemetry,
        payload: ShardedYearPayload,
        edges: Vec<(u64, ProvenanceEdge)>,
    ) -> Result<(), ArchiveError> {
        self.inner.send_year(year, summary, peaks, payload, edges)
    }

    pub fn send_checkpoint(&self, tick: u64, year: u32, blob: Vec<u8>) -> Result<(), ArchiveError> {
        self.inner.send_checkpoint(tick, year, blob)
    }

    pub fn finalize(self) -> Result<(), ArchiveError> {
        self.inner.finalize()
    }
}

/// Encode a `DynamicWorldKeyframe` with magic header, BLAKE3 checksum, and Zstd compression.
pub fn encode_keyframe_zst(kf: &DynamicWorldKeyframe, level: i32) -> Result<Vec<u8>, ArchiveError> {
    encode_keyframe_zst_inner(kf, level)
}

/// Decode a framed Zstd keyframe verifying magic, schema/checksum, limits, and trailing bytes.
pub fn decode_keyframe_zst(
    bytes: &[u8],
    limits: ArchiveLimits,
) -> Result<DynamicWorldKeyframe, ArchiveError> {
    decode_keyframe_zst_inner(bytes, limits)
}

/// Encode one simulation year into header + content-addressed Zstd dict shards.
pub fn encode_sharded_year(
    sim: &WorldSim,
    year: u32,
    iframe: &mut IframeState,
    level: i32,
) -> Result<ShardedYearPayload, ArchiveError> {
    encode_sharded_year_inner(&sim.inner, year, &mut iframe.inner, level)
}

/// Deterministic two-phase barrier world simulation engine.
pub struct WorldSim {
    inner: WorldSimInner,
}

impl WorldSim {
    pub fn new(config: ProfileConfig, initial_agents: usize) -> Result<Self, SimError> {
        Ok(Self {
            inner: WorldSimInner::new(config, initial_agents)?,
        })
    }

    pub fn tick(&self) -> Tick {
        self.inner.tick()
    }

    pub fn population(&self) -> usize {
        self.inner.population()
    }

    pub fn live_assembly_ids(&self) -> Vec<GenId<AssemblyMarker>> {
        self.inner.live_assembly_ids()
    }

    pub fn canonical_hash(&self) -> Result<blake3::Hash, SimError> {
        self.inner.canonical_hash()
    }

    pub fn canonical_state_hash_excluding_config(&self) -> Result<blake3::Hash, SimError> {
        self.inner.canonical_state_hash_excluding_config()
    }

    pub fn verify_all_finite(&self) -> Result<(), SimError> {
        self.inner.verify_all_finite()
    }

    pub fn step_tick(
        &mut self,
        parallel: bool,
        due_scratch: &mut Vec<GenId<AgentMarker>>,
        prov: Option<&mut ProvenanceRing>,
    ) -> Result<(), SimError> {
        self.inner
            .step_tick_internal(parallel, false, ExecutionBackend::Cpu, due_scratch, prov, None)
    }

    pub fn step_tick_forced_rayon(
        &mut self,
        due_scratch: &mut Vec<GenId<AgentMarker>>,
        prov: Option<&mut ProvenanceRing>,
    ) -> Result<(), SimError> {
        self.inner
            .step_tick_internal(true, true, ExecutionBackend::Cpu, due_scratch, prov, None)
    }

    pub fn step_tick_profiled(
        &mut self,
        parallel: bool,
        due_scratch: &mut Vec<GenId<AgentMarker>>,
        prov: Option<&mut ProvenanceRing>,
        prof: &mut StepProfile,
    ) -> Result<(), SimError> {
        self.inner.step_tick_internal(
            parallel,
            false,
            ExecutionBackend::Cpu,
            due_scratch,
            prov,
            Some(prof),
        )
    }

    pub fn step_tick_with_backend(
        &mut self,
        parallel: bool,
        backend: ExecutionBackend,
        due_scratch: &mut Vec<GenId<AgentMarker>>,
        prov: Option<&mut ProvenanceRing>,
        prof: Option<&mut StepProfile>,
    ) -> Result<(), SimError> {
        self.inner
            .step_tick_internal(parallel, false, backend, due_scratch, prov, prof)
    }

    pub fn to_dynamic_keyframe(&self) -> Result<DynamicWorldKeyframe, SimError> {
        self.inner.to_dynamic_keyframe()
    }

    pub fn collect_metrics(&self) -> Result<WorldMetrics, SimError> {
        self.inner.collect_metrics()
    }

    pub fn collect_yearly_summary(&self, year: u32) -> Result<YearlySummary, SimError> {
        self.inner.collect_yearly_summary(year)
    }
}

/// Options controlling sharded archival, mid-year checkpointing, resume, and backend choice.
#[derive(Debug, Clone, Copy, Default)]
pub struct SweepArchiveOpts {
    pub checkpoint_every_ticks: u64,
    pub resume: bool,
    pub iframe_interval: u32,
    pub backend: ExecutionBackend,
}

/// Run a multi-year sweep without archive persistence.
pub fn run_sweep(
    config: ProfileConfig,
    years: u32,
    initial_agents: usize,
    parallel: bool,
) -> Result<WorldMetrics, SimError> {
    run_sweep_inner(
        config,
        years,
        initial_agents,
        parallel,
        ExecutionBackend::Cpu,
        None,
        |_, _, _| {},
    )
}

/// Run a multi-year sweep invoking `on_year` after year 0 and each completed year.
pub fn run_sweep_with_observer<F>(
    config: ProfileConfig,
    years: u32,
    initial_agents: usize,
    parallel: bool,
    mut on_year: F,
) -> Result<WorldMetrics, SimError>
where
    F: FnMut(u32, &WorldSim, &YearlySummary),
{
    run_sweep_inner(
        config,
        years,
        initial_agents,
        parallel,
        ExecutionBackend::Cpu,
        None,
        |year, sim_inner, summary| {
            let sim_ref = WorldSim {
                inner: WorldSimInner {
                    config: sim_inner.config.clone(),
                    tick: sim_inner.tick,
                    grid: sim_inner.grid.clone(),
                    agent_pool: sim_inner.agent_pool.clone(),
                    item_pool: sim_inner.item_pool.clone(),
                    assembly_pool: sim_inner.assembly_pool.clone(),
                    chunks: sim_inner.chunks.clone(),
                    assemblies: sim_inner.assemblies.clone(),
                    wheel: sim_inner.wheel.clone(),
                    pending_wakes: sim_inner.pending_wakes.clone(),
                    counters: sim_inner.counters.clone(),
                    yearly_peaks: sim_inner.yearly_peaks,
                    em_pulse_energy: sim_inner.em_pulse_energy,
                },
            };
            on_year(year, &sim_ref, summary);
        },
    )
}

/// Run a multi-year sweep with explicit execution backend selection and optional chronicle DB path.
pub fn run_sweep_with_observer_backend<F>(
    config: ProfileConfig,
    years: u32,
    initial_agents: usize,
    parallel: bool,
    backend: ExecutionBackend,
    chronicle_path: Option<&Path>,
    mut on_year: F,
) -> Result<WorldMetrics, SimError>
where
    F: FnMut(u32, &WorldSim, &YearlySummary),
{
    run_sweep_inner(
        config,
        years,
        initial_agents,
        parallel,
        backend,
        chronicle_path,
        |year, sim_inner, summary| {
            let sim_ref = WorldSim {
                inner: WorldSimInner {
                    config: sim_inner.config.clone(),
                    tick: sim_inner.tick,
                    grid: sim_inner.grid.clone(),
                    agent_pool: sim_inner.agent_pool.clone(),
                    item_pool: sim_inner.item_pool.clone(),
                    assembly_pool: sim_inner.assembly_pool.clone(),
                    chunks: sim_inner.chunks.clone(),
                    assemblies: sim_inner.assemblies.clone(),
                    wheel: sim_inner.wheel.clone(),
                    pending_wakes: sim_inner.pending_wakes.clone(),
                    counters: sim_inner.counters.clone(),
                    yearly_peaks: sim_inner.yearly_peaks,
                    em_pulse_energy: sim_inner.em_pulse_energy,
                },
            };
            on_year(year, &sim_ref, summary);
        },
    )
}

/// Run a multi-year sweep persisting sharded Zstd-dict SQLite archive output.
pub fn run_sweep_to_archive<F>(
    config: ProfileConfig,
    years: u32,
    initial_agents: usize,
    parallel: bool,
    archive_path: &Path,
    on_year: F,
) -> Result<WorldMetrics, SimError>
where
    F: FnMut(u32, &YearlySummary),
{
    run_sweep_to_archive_opts_inner(
        config,
        years,
        initial_agents,
        parallel,
        archive_path,
        SweepArchiveOpts::default(),
        on_year,
    )
}

/// Run a multi-year sweep with explicit checkpointing, resume, I-frame interval, and backend options.
pub fn run_sweep_to_archive_opts<F>(
    config: ProfileConfig,
    years: u32,
    initial_agents: usize,
    parallel: bool,
    archive_path: &Path,
    opts: SweepArchiveOpts,
    on_year: F,
) -> Result<WorldMetrics, SimError>
where
    F: FnMut(u32, &YearlySummary),
{
    run_sweep_to_archive_opts_inner(
        config,
        years,
        initial_agents,
        parallel,
        archive_path,
        opts,
        on_year,
    )
}

/// Outcome of a single soundness invariant check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundnessCheck {
    pub name: &'static str,
    pub passed: bool,
    pub detail: String,
}

/// Aggregate result of the per-mechanic soundness suite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundnessReport {
    pub checks: Vec<SoundnessCheck>,
    pub all_passed: bool,
}

/// Execute determinism, finiteness, all-10-ablation causality, and slot-reuse checks.
pub fn run_soundness_suite(size: u32, agents: usize) -> Result<SoundnessReport, SimError> {
    run_soundness_suite_inner(size, agents)
}
