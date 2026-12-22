//! Deterministic two-phase barrier world simulation engine.
//!
//! Zero `unsafe` code, zero global mutable state, zero `thread_local!`.

use crate::archive::{
    ArchiveMetaExt, AsyncArchiveWriterInner, IframeStateInner, WorldArchiveInner,
    decode_keyframe_zst_inner, encode_keyframe_zst_inner, encode_sharded_year_inner,
};
use crate::chunk::{ChunkOutput, ChunkState, manhattan_dist, process_chunk};
use crate::provenance::{ChronicleDbInner, ProvenanceRingInner};
use crate::{
    ArchiveError, ArchiveLimits, ArchiveMeta, CHUNKS_PER_SHARD, DEFAULT_IFRAME_INTERVAL,
    DynamicWorldKeyframe, ENCOUNTER_INTERRUPT_DIST, ExecutionBackend, MAX_WORLD_ASSEMBLIES,
    MIN_DECISION_STRIDE, ProvenanceRing, SimError, SnapshotHeader, StepProfile, SweepArchiveOpts,
    WorldMetrics, YearlyPeakTelemetry, YearlySummary,
};
use auton_ca::assembly::StructuralAssembly;
use auton_ca::geometry::PhysicalMark;
use auton_ca::grid::{BaseTileStrata, CHUNK_DIM, CHUNK_TILES, DirtySparseGrid, TilePos};
use auton_core::{
    AgentId, AgentMarker, AssemblyMarker, DetRng, GenId, ItemMarker, ProfileConfig, SlotPool,
    TICKS_PER_DAY, TICKS_PER_HOUR, TICKS_PER_YEAR, Tick,
    math::{clamp_finite, cosf, sanitize_f32, sinf},
};
use auton_mind::arena::{AgentMind, HotAgentState};
use auton_mind::social::{Genome64, LocomotionMode, ReproMode, dialect_intelligibility};
use auton_mind::wheel::TimingWheel;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

const VERB_BIRTH: u8 = 14;
const VERB_DEATH: u8 = 0xFE;

const WHEEL_HORIZON: usize = 256;

/// Serializable aggregate counters stored in keyframes and headers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SimCounters {
    pub start_population: usize,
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
    pub active_marks: usize,
    pub max_temp_c: f32,
    pub max_current_a: f32,
    pub max_altitude_m: f32,
    pub peak_pathogen_load: f32,
}

/// Serializable dynamic snapshot payload (omitting deterministic static base terrain).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldSnapshotPayload {
    pub tick: Tick,
    pub agent_pool: SlotPool<AgentMarker, ()>,
    pub item_pool: SlotPool<ItemMarker, ()>,
    pub assembly_pool: SlotPool<AssemblyMarker, ()>,
    pub chunks: Vec<ChunkState>,
    pub assemblies: Vec<StructuralAssembly>,
    pub active_ca_chunks: Vec<(u32, auton_ca::grid::ActiveChunk)>,
    pub counters: SimCounters,
    pub yearly_peaks: YearlyPeakTelemetry,
    pub pending_wakes: Vec<(u64, AgentId)>,
    pub em_pulse_energy: f32,
}

/// Snapshot header payload (everything except chunk payloads).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldHeaderPayload {
    pub tick: Tick,
    pub agent_pool: SlotPool<AgentMarker, ()>,
    pub item_pool: SlotPool<ItemMarker, ()>,
    pub assembly_pool: SlotPool<AssemblyMarker, ()>,
    pub assemblies: Vec<StructuralAssembly>,
    pub active_ca_chunks: Vec<(u32, auton_ca::grid::ActiveChunk)>,
    pub counters: SimCounters,
    pub yearly_peaks: YearlyPeakTelemetry,
    pub pending_wakes: Vec<(u64, AgentId)>,
    pub em_pulse_energy: f32,
}

/// Internal deterministic world simulation engine.
pub struct WorldSimInner {
    pub config: ProfileConfig,
    pub tick: Tick,
    pub grid: DirtySparseGrid,
    pub agent_pool: SlotPool<AgentMarker, ()>,
    pub item_pool: SlotPool<ItemMarker, ()>,
    pub assembly_pool: SlotPool<AssemblyMarker, ()>,
    pub chunks: Vec<ChunkState>,
    pub assemblies: Vec<StructuralAssembly>,
    pub wheel: TimingWheel,
    pub pending_wakes: BTreeMap<AgentId, u64>,
    pub counters: SimCounters,
    pub yearly_peaks: YearlyPeakTelemetry,
    pub em_pulse_energy: f32,
}

/// Generate a deterministic `DirtySparseGrid` using only `auton-ca` and `auton-core::DetRng`.
fn build_deterministic_grid(config: &ProfileConfig) -> Result<DirtySparseGrid, SimError> {
    let w = u16::try_from(config.grid_width).map_err(|_| SimError::InvalidGridDimensions {
        width: config.grid_width,
        height: config.grid_height,
    })?;
    let h = u16::try_from(config.grid_height).map_err(|_| SimError::InvalidGridDimensions {
        width: config.grid_width,
        height: config.grid_height,
    })?;
    let mut grid = DirtySparseGrid::try_new(w, h).map_err(|_| SimError::InvalidGridDimensions {
        width: config.grid_width,
        height: config.grid_height,
    })?;

    let mut rng = DetRng::new(config.world_seed, 0, 0x7E4A_1001);
    let cx_count = grid.chunks_x as usize;
    let cy_count = grid.chunks_y as usize;

    for cy in 0..cy_count {
        for cx in 0..cx_count {
            let mut arr = [BaseTileStrata::default(); CHUNK_TILES];
            let chunk_seed = rng.next_u64();
            let mut crng = DetRng::new(chunk_seed, cx as u64, cy as u64);
            let base_temp = 24.0 - (cy as f32 / cy_count.max(1) as f32) * 14.0;
            for ly in 0..CHUNK_DIM {
                for lx in 0..CHUNK_DIM {
                    let tx = cx * CHUNK_DIM + lx;
                    let ty = cy * CHUNK_DIM + ly;
                    let nx = tx as f32 / w as f32 - 0.5;
                    let ny = ty as f32 / h as f32 - 0.5;
                    let dist = (nx * nx + ny * ny).sqrt();
                    let elev = sanitize_f32(120.0 * (1.0 - dist * 1.4) + (crng.next_f32() - 0.5) * 8.0, 10.0);
                    let moisture = clamp_finite(0.55 - ny * 0.2 + (crng.next_f32() - 0.5) * 0.15, 0.05, 0.95);
                    let biome_id = if elev < 0.0 {
                        0u8
                    } else if elev > 90.0 {
                        6u8
                    } else if moisture > 0.6 {
                        3u8
                    } else {
                        2u8
                    };
                    let strata = [
                        (crng.next_u32() % 6) as u8,
                        ((crng.next_u32() % 12) + 1) as u8,
                        (crng.next_u32() % 24) as u8,
                        11,
                        11,
                        11,
                        11,
                        11,
                    ];
                    let tile = BaseTileStrata::pack(
                        elev,
                        clamp_finite((0.5 - dist).max(0.0) * 10.0, 0.0, 20.0),
                        sanitize_f32(base_temp + (crng.next_f32() - 0.5) * 2.0, 18.0),
                        moisture,
                        moisture,
                        clamp_finite(0.4 + moisture * 0.5, 0.1, 1.0),
                        (crng.next_u32() % 6) as u8,
                        biome_id,
                        0,
                        strata,
                    );
                    arr[ly * CHUNK_DIM + lx] = tile;
                }
            }
            grid.base.set_chunk(cx, cy, arr);
        }
    }

    Ok(grid)
}

fn compute_seasonal(tick: u64, axial_tilt_deg: f32) -> (f32, f32) {
    let year_phase = (tick % TICKS_PER_YEAR) as f32 / (TICKS_PER_YEAR as f32);
    let angle = year_phase * core::f32::consts::TAU;
    let tilt_scale = clamp_finite(axial_tilt_deg / 23.4, 0.0, 2.0);
    let temp_offset = sanitize_f32(sinf(angle) * 10.0 * tilt_scale, 0.0);
    let repro_signal = clamp_finite(0.5 + 0.5 * cosf(angle), 0.0, 1.0);
    (temp_offset, repro_signal)
}

impl WorldSimInner {
    pub fn new(config: ProfileConfig, initial_agents: usize) -> Result<Self, SimError> {
        if config.grid_width == 0 || config.grid_height == 0 {
            return Err(SimError::InvalidGridDimensions {
                width: config.grid_width,
                height: config.grid_height,
            });
        }
        if config.grid_width > u16::MAX as u32 || config.grid_height > u16::MAX as u32 {
            return Err(SimError::InvalidGridDimensions {
                width: config.grid_width,
                height: config.grid_height,
            });
        }
        config.validate().map_err(SimError::Config)?;

        let grid = build_deterministic_grid(&config)?;
        let chunks_x = grid.chunks_x as usize;
        let chunks_y = grid.chunks_y as usize;
        let mut chunks = Vec::with_capacity(chunks_x * chunks_y);
        for cy in 0..chunks_y {
            for cx in 0..chunks_x {
                chunks.push(ChunkState::new((cy * chunks_x + cx) as u32, cx as u16, cy as u16));
            }
        }

        let mut agent_pool: SlotPool<AgentMarker, ()> = SlotPool::with_capacity(initial_agents);
        let item_pool: SlotPool<ItemMarker, ()> = SlotPool::new();
        let assembly_pool: SlotPool<AssemblyMarker, ()> = SlotPool::new();
        let mut wheel = TimingWheel::new(WHEEL_HORIZON)
            .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
        let mut pending_wakes = BTreeMap::new();

        let w = grid.width;
        let h = grid.height;
        let center_x = w / 2;
        let center_y = h / 2;
        let spread = (ENCOUNTER_INTERRUPT_DIST.min(w / 2).min(h / 2)).max(1);

        let mut spawn_rng = DetRng::new(config.world_seed, 0, 0x59A0_0001);
        for i in 0..initial_agents {
            let id = agent_pool.insert(()).map_err(SimError::Pool)?;
            let dx = (spawn_rng.next_u32() % (u32::from(spread) * 2 + 1)) as i32 - spread as i32;
            let dy = (spawn_rng.next_u32() % (u32::from(spread) * 2 + 1)) as i32 - spread as i32;
            let x = (center_x as i32 + dx).clamp(0, w as i32 - 1) as u16;
            let y = (center_y as i32 + dy).clamp(0, h as i32 - 1) as u16;
            let cx = (x as usize) / CHUNK_DIM;
            let cy = (y as usize) / CHUNK_DIM;
            let cidx = cy * chunks_x + cx;

            let genome = Genome64::random(&mut spawn_rng, (i & 0xFFFF) as u16)
                .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
            let mut dialect = [0.0f32; 8];
            for d in &mut dialect {
                *d = sanitize_f32((spawn_rng.next_f32() - 0.5) * 2.0, 0.0);
            }
            let mind = AgentMind::new(genome, dialect)
                .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;

            let mut hot = HotAgentState::new(id);
            hot.x = x;
            hot.y = y;
            hot.energy_kcal = clamp_finite(mind.pheno().energy_cap * 0.85, 500.0, 50_000.0);
            hot.set_hydration(0.85);
            hot.set_core_temp_c(mind.pheno().thermal_pref_c);
            hot.set_tissue_integrity(1.0);
            hot.set_immune_response(clamp_finite(mind.pheno().immune_strength, 0.1, 1.0));
            hot.next_decision_tick = 1;
            hot.last_vital_tick = 0;

            chunks[cidx].hot.push(hot);
            chunks[cidx].minds.push(mind);
            chunks[cidx].needs_sort = true;

            let wake_tick = 1u64;
            pending_wakes.insert(id, wake_tick);
            wheel
                .schedule(wake_tick, id)
                .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
        }

        for chunk in &mut chunks {
            chunk.sort_by_id();
        }

        let counters = SimCounters {
            start_population: initial_agents,
            min_population: initial_agents,
            max_population: initial_agents,
            ..SimCounters::default()
        };

        Ok(Self {
            config,
            tick: Tick::ZERO,
            grid,
            agent_pool,
            item_pool,
            assembly_pool,
            chunks,
            assemblies: Vec::new(),
            wheel,
            pending_wakes,
            counters,
            yearly_peaks: YearlyPeakTelemetry::default(),
            em_pulse_energy: 0.0,
        })
    }

    pub fn tick(&self) -> Tick {
        self.tick
    }

    pub fn population(&self) -> usize {
        self.agent_pool.len()
    }

    pub fn live_assembly_ids(&self) -> Vec<GenId<AssemblyMarker>> {
        self.assembly_pool.iter().map(|(id, _)| id).collect()
    }

    fn hash_state(&self, include_config: bool) -> Result<blake3::Hash, SimError> {
        let mut h = blake3::Hasher::new();
        h.update(b"AUTON_SIM_V2");
        if include_config {
            let cfg_bytes = bincode::serialize(&self.config)
                .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
            h.update(&(cfg_bytes.len() as u64).to_le_bytes());
            h.update(&cfg_bytes);
        }
        h.update(&self.tick.get().to_le_bytes());
        h.update(&self.em_pulse_energy.to_bits().to_le_bytes());
        h.update(&(self.agent_pool.len() as u64).to_le_bytes());

        let cnt_bytes = bincode::serialize(&self.counters)
            .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
        h.update(&(cnt_bytes.len() as u64).to_le_bytes());
        h.update(&cnt_bytes);

        let peaks_bytes = bincode::serialize(&self.yearly_peaks)
            .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
        h.update(&peaks_bytes);

        // Canonical sorted chunks & agents
        for chunk in &self.chunks {
            h.update(&chunk.chunk_idx.to_le_bytes());
            h.update(&(chunk.hot.len() as u32).to_le_bytes());
            h.update(&chunk.grammar_nodes.to_le_bytes());
            h.update(&chunk.lexicon_bindings.to_le_bytes());
            h.update(&chunk.option_count.to_le_bytes());
            h.update(&chunk.option_depth_sum.to_le_bytes());
            h.update(&chunk.tom_valence_sum.to_bits().to_le_bytes());
            h.update(&chunk.tom_attachment_sum.to_bits().to_le_bytes());
            h.update(&chunk.tom_fear_sum.to_bits().to_le_bytes());
            h.update(&chunk.tom_contacts.to_le_bytes());
            for hot in &chunk.hot {
                let hb = bincode::serialize(hot)
                    .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
                h.update(&hb);
            }
            for mind in &chunk.minds {
                h.update(&mind.genome.0);
                for &d in &mind.dialect_vec {
                    h.update(&d.to_bits().to_le_bytes());
                }
                h.update(&mind.recent_cp_ema.to_bits().to_le_bytes());
                h.update(&mind.lex_len.to_le_bytes());
            }
            h.update(&(chunk.items.len() as u32).to_le_bytes());
            for item in &chunk.items {
                let ib = bincode::serialize(item)
                    .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
                h.update(&ib);
            }
        }

        // Active CA chunks in index order
        for (idx, opt_chunk) in self.grid.active_chunks.iter().enumerate() {
            if let Some(c) = opt_chunk {
                h.update(&(idx as u32).to_le_bytes());
                for v in &c.hot.water_depth_m {
                    h.update(&v.to_bits().to_le_bytes());
                }
                for v in &c.hot.temperature_c {
                    h.update(&v.to_bits().to_le_bytes());
                }
                for v in &c.hot.flora_kcal {
                    h.update(&v.to_bits().to_le_bytes());
                }
                for v in &c.hot.pathogen_load {
                    h.update(&v.to_bits().to_le_bytes());
                }
                for v in &c.hot.compaction {
                    h.update(&v.to_bits().to_le_bytes());
                }
                if let Some(cold) = &c.cold {
                    h.update(&[1u8]);
                    for v in &cold.elevation_delta_m {
                        h.update(&v.to_bits().to_le_bytes());
                    }
                    for v in &cold.scent_bits {
                        h.update(&v.to_le_bytes());
                    }
                    for v in &cold.scent_intensity {
                        h.update(&v.to_bits().to_le_bytes());
                    }
                } else {
                    h.update(&[0u8]);
                }
            }
        }

        // Assemblies sorted by id
        h.update(&(self.assemblies.len() as u32).to_le_bytes());
        for asm in &self.assemblies {
            let ab = bincode::serialize(asm)
                .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
            h.update(&ab);
        }

        Ok(h.finalize())
    }

    pub fn canonical_hash(&self) -> Result<blake3::Hash, SimError> {
        self.hash_state(true)
    }

    pub fn canonical_state_hash_excluding_config(&self) -> Result<blake3::Hash, SimError> {
        self.hash_state(false)
    }

    pub fn verify_all_finite(&self) -> Result<(), SimError> {
        if !self.em_pulse_energy.is_finite() {
            return Err(SimError::NonFiniteState {
                context: "em_pulse_energy".to_string(),
            });
        }
        for chunk in &self.chunks {
            for hot in &chunk.hot {
                hot.validate()
                    .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
            }
            for mind in &chunk.minds {
                mind.validate()
                    .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
            }
            for item in &chunk.items {
                if !item.temp_k.is_finite() {
                    return Err(SimError::NonFiniteState {
                        context: format!("item {} temp_k", item.id.to_u64()),
                    });
                }
            }
            if !chunk.tom_valence_sum.is_finite()
                || !chunk.tom_attachment_sum.is_finite()
                || !chunk.tom_fear_sum.is_finite()
            {
                return Err(SimError::NonFiniteState {
                    context: format!("chunk {} tom sums", chunk.chunk_idx),
                });
            }
        }
        for (idx, opt_chunk) in self.grid.active_chunks.iter().enumerate() {
            if let Some(c) = opt_chunk {
                for (name, slice) in [
                    ("water_depth_m", &c.hot.water_depth_m[..]),
                    ("temperature_c", &c.hot.temperature_c[..]),
                    ("flora_kcal", &c.hot.flora_kcal[..]),
                    ("pathogen_load", &c.hot.pathogen_load[..]),
                    ("detritus_mass", &c.hot.detritus_mass[..]),
                    ("moisture_delta", &c.hot.moisture_delta[..]),
                    ("surface_roughness", &c.hot.surface_roughness[..]),
                    ("compaction", &c.hot.compaction[..]),
                ] {
                    if let Some(&bad) = slice.iter().find(|v| !v.is_finite()) {
                        return Err(SimError::NonFiniteState {
                            context: format!("active chunk {idx} {name}={bad}"),
                        });
                    }
                }
                if let Some(cold) = &c.cold {
                    for (name, slice) in [
                        ("elevation_delta_m", &cold.elevation_delta_m[..]),
                        ("solid_wall_height", &cold.solid_wall_height[..]),
                        ("roof_occlusion", &cold.roof_occlusion[..]),
                        ("air_flow", &cold.air_flow[..]),
                        ("scent_intensity", &cold.scent_intensity[..]),
                    ] {
                        if let Some(&bad) = slice.iter().find(|v| !v.is_finite()) {
                            return Err(SimError::NonFiniteState {
                                context: format!("active chunk {idx} cold.{name}={bad}"),
                            });
                        }
                    }
                }
            }
        }
        for asm in &self.assemblies {
            asm.validate()
                .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
        }
        Ok(())
    }

    pub fn step_tick_internal(
        &mut self,
        parallel: bool,
        force_rayon: bool,
        _backend: ExecutionBackend,
        due_scratch: &mut Vec<GenId<AgentMarker>>,
        mut prov: Option<&mut ProvenanceRing>,
        mut prof: Option<&mut StepProfile>,
    ) -> Result<(), SimError> {
        // Phase 0 — Clock, Wheel Drain & Environment
        let t0 = prof.is_some().then(Instant::now);
        let next_tick = self.tick.checked_next().map_err(|_| SimError::TickOverflow)?;
        self.tick = next_tick;
        let t = self.tick.get();
        let is_hour = t.is_multiple_of(TICKS_PER_HOUR);
        let is_day = t.is_multiple_of(TICKS_PER_DAY);

        let (seasonal_temp_offset_c, season_repro_signal) = compute_seasonal(t, 23.4);

        due_scratch.clear();
        self.wheel
            .drain_tick_into(t, due_scratch)
            .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;

        // Filter stale tokens and track due IDs (stay in sync with pending_wakes)
        let mut due_set: BTreeSet<AgentId> = BTreeSet::new();
        for &id in due_scratch.iter() {
            if self.agent_pool.contains(id) && self.pending_wakes.get(&id) == Some(&t) {
                self.pending_wakes.remove(&id);
                due_set.insert(id);
            }
        }
        due_scratch.clear();
        due_scratch.extend(due_set.iter().copied());

        if let (Some(p), Some(start)) = (prof.as_deref_mut(), t0) {
            p.wheel_drain_ns = p.wheel_drain_ns.saturating_add(start.elapsed().as_nanos() as u64);
        }

        // CA Physics on hour/day boundaries
        let t_ca = prof.is_some().then(Instant::now);
        if is_hour || is_day {
            let peaks = self.grid.step_active_physics_with_peaks(
                self.tick,
                self.config.ablations.ablate_pathogens,
                None,
                force_rayon || parallel,
                seasonal_temp_offset_c,
            );
            if peaks.has_day_peaks {
                if peaks.max_temp_c.is_finite() && peaks.max_temp_c > self.counters.max_temp_c {
                    self.counters.max_temp_c = peaks.max_temp_c;
                }
                if peaks.max_temp_c.is_finite() && peaks.max_temp_c > self.yearly_peaks.max_temp_c {
                    self.yearly_peaks.max_temp_c = peaks.max_temp_c;
                    self.yearly_peaks.max_temp_x = peaks.max_temp_pos.0;
                    self.yearly_peaks.max_temp_y = peaks.max_temp_pos.1;
                }
                if !self.config.ablations.ablate_pathogens
                    && peaks.peak_pathogen.is_finite()
                    && peaks.peak_pathogen > self.counters.peak_pathogen_load
                {
                    self.counters.peak_pathogen_load = peaks.peak_pathogen;
                }
                if !self.config.ablations.ablate_pathogens
                    && peaks.peak_pathogen.is_finite()
                    && peaks.peak_pathogen > self.yearly_peaks.peak_pathogen
                {
                    self.yearly_peaks.peak_pathogen = peaks.peak_pathogen;
                    self.yearly_peaks.peak_pathogen_x = peaks.peak_pathogen_pos.0;
                    self.yearly_peaks.peak_pathogen_y = peaks.peak_pathogen_pos.1;
                }
            }
        }
        if is_day && !self.config.ablations.ablate_beacon {
            self.em_pulse_energy = sanitize_f32(self.em_pulse_energy + 1.0, 1.0);
            self.counters.em_pulses_emitted = self.counters.em_pulses_emitted.saturating_add(1);
            let cx = self.grid.width / 2;
            let cy = self.grid.height / 2;
            let mark = PhysicalMark::create(cx, cy, t ^ self.config.world_seed, 2.0);
            let _ = self.grid.add_physical_mark(mark);
        }
        if let (Some(p), Some(start)) = (prof.as_deref_mut(), t_ca) {
            p.ca_physics_ns = p.ca_physics_ns.saturating_add(start.elapsed().as_nanos() as u64);
        }

        // Phase 1 — Disjoint Per-Chunk Execution (zero unsafe, safe Rayon par_iter_mut)
        let t_p1 = prof.is_some().then(Instant::now);
        let grid_w = self.grid.width;
        let grid_h = self.grid.height;
        let chunks_x = self.grid.chunks_x as usize;
        let world_seed = self.config.world_seed;
        let abl = self.config.ablations;

        let total_due = due_set.len();
        let non_empty_chunks = self.chunks.iter().filter(|c| !c.hot.is_empty()).count();
        let use_rayon = force_rayon
            || (parallel
                && non_empty_chunks >= 2
                && (total_due >= 64 || (total_due >= 16 && non_empty_chunks >= 8)));

        let mut outputs: Vec<ChunkOutput> = if use_rayon {
            if let Some(p) = prof.as_deref_mut() {
                p.rayon_color_calls = p.rayon_color_calls.saturating_add(1);
            }
            self.chunks
                .par_iter_mut()
                .filter_map(|chunk| {
                    if chunk.hot.is_empty() {
                        return None;
                    }
                    let has_due = is_day || chunk.hot.iter().any(|h| due_set.contains(&h.id));
                    if !has_due {
                        return None;
                    }
                    Some(process_chunk(
                        chunk,
                        &due_set,
                        t,
                        is_day,
                        seasonal_temp_offset_c,
                        season_repro_signal,
                        grid_w,
                        grid_h,
                        chunks_x,
                        world_seed,
                        &abl,
                    ))
                })
                .collect()
        } else {
            if let Some(p) = prof.as_deref_mut() {
                p.seq_color_calls = p.seq_color_calls.saturating_add(1);
            }
            let mut out = Vec::new();
            for chunk in &mut self.chunks {
                if chunk.hot.is_empty() {
                    continue;
                }
                let has_due = is_day || chunk.hot.iter().any(|h| due_set.contains(&h.id));
                if !has_due {
                    continue;
                }
                out.push(process_chunk(
                    chunk,
                    &due_set,
                    t,
                    is_day,
                    seasonal_temp_offset_c,
                    season_repro_signal,
                    grid_w,
                    grid_h,
                    chunks_x,
                    world_seed,
                    &abl,
                ));
            }
            out
        };

        // Strictly canonical order by ascending chunk_idx
        outputs.sort_by_key(|o| o.chunk_idx);

        if let (Some(p), Some(start)) = (prof.as_deref_mut(), t_p1) {
            p.phase1_agents_ns = p
                .phase1_agents_ns
                .saturating_add(start.elapsed().as_nanos() as u64);
        }

        // Phase 1 Barrier — Canonical Sorted Reduction
        let t_bar = prof.is_some().then(Instant::now);
        let mut all_dead: Vec<(AgentId, u64)> = Vec::new();
        let mut all_migrations: Vec<(AgentId, u32, HotAgentState, AgentMind)> = Vec::new();
        let mut all_births: Vec<(AgentId, AgentId, u16, u16, Genome64, [f32; 8])> = Vec::new();
        let mut all_reschedules: Vec<(u64, AgentId)> = Vec::new();
        let mut all_marks: Vec<PhysicalMark> = Vec::new();
        let mut all_scents: Vec<(TilePos, u64, f32)> = Vec::new();
        let mut all_compactions: Vec<(TilePos, f32)> = Vec::new();
        let mut all_excavations: Vec<(TilePos, f32)> = Vec::new();

        for out in outputs {
            self.counters.social_contacts = self
                .counters
                .social_contacts
                .saturating_add(out.social_contacts);
            self.counters.provisions = self.counters.provisions.saturating_add(out.provisions);
            self.counters.force_impulses = self
                .counters
                .force_impulses
                .saturating_add(out.force_impulses);
            self.counters.signal_exchanges = self
                .counters
                .signal_exchanges
                .saturating_add(out.signal_exchanges);
            self.counters.scent_emissions = self
                .counters
                .scent_emissions
                .saturating_add(out.scent_emissions);
            self.counters.marks_scratched = self
                .counters
                .marks_scratched
                .saturating_add(out.marks_scratched);
            self.counters.excavations = self.counters.excavations.saturating_add(out.excavations);

            if !abl.ablate_pathogens && out.peak_pathogen > self.counters.peak_pathogen_load {
                self.counters.peak_pathogen_load = out.peak_pathogen;
            }
            if !abl.ablate_pathogens && out.peak_pathogen > self.yearly_peaks.peak_pathogen {
                self.yearly_peaks.peak_pathogen = out.peak_pathogen;
                self.yearly_peaks.peak_pathogen_x = out.peak_path_pos.0;
                self.yearly_peaks.peak_pathogen_y = out.peak_path_pos.1;
            }

            all_dead.extend(out.dead);
            all_migrations.extend(out.migrations);
            all_births.extend(out.births);
            all_reschedules.extend(out.reschedules);
            all_marks.extend(out.marks);
            all_scents.extend(out.scents);
            all_compactions.extend(out.compactions);
            all_excavations.extend(out.excavation_tiles);
        }

        all_dead.sort_by_key(|(id, _)| *id);
        for (dead_id, cause) in all_dead {
            let _ = self.agent_pool.remove(dead_id);
            self.pending_wakes.remove(&dead_id);
            self.counters.total_deaths = self.counters.total_deaths.saturating_add(1);
            if let Some(ring) = prov.as_deref_mut() {
                let _ = ring.record(self.tick, dead_id.to_u64(), VERB_DEATH, 0, cause);
            }
        }

        all_excavations.sort_by_key(|(pos, _)| (pos.y, pos.x));
        for (pos, depth) in all_excavations {
            let _ = self.grid.excavate_tile(pos, depth);
        }

        all_compactions.sort_by_key(|(pos, _)| (pos.y, pos.x));
        for (pos, amt) in all_compactions {
            self.grid.compact_tile(pos, amt);
        }

        all_scents.sort_by_key(|(pos, bits, _)| (pos.y, pos.x, *bits));
        for (pos, bits, intensity) in all_scents {
            self.grid.deposit_scent(pos, bits, intensity);
        }

        all_marks.sort_by_key(|m| (m.y, m.x, m.motif_bits));
        for mark in all_marks {
            if self.grid.add_physical_mark(mark).is_ok() {
                self.counters.active_marks = self.counters.active_marks.saturating_add(1);
            }
        }

        all_migrations.sort_by_key(|(id, _, _, _)| *id);
        for (id, dest_chunk, hot, mind) in all_migrations {
            if let Some(dst) = self.chunks.get_mut(dest_chunk as usize) {
                // Wake nearby dormant residents within ENCOUNTER_INTERRUPT_DIST
                for peer in &mut dst.hot {
                    if peer.alive()
                        && manhattan_dist(hot.x, hot.y, peer.x, peer.y) <= ENCOUNTER_INTERRUPT_DIST
                        && peer.next_decision_tick > (t as u32).saturating_add(1)
                    {
                        let wake = t.saturating_add(1);
                        peer.next_decision_tick = wake as u32;
                        all_reschedules.push((wake, peer.id));
                    }
                }
                dst.hot.push(hot);
                dst.minds.push(mind);
                dst.needs_sort = true;
                self.counters.total_migrations = self.counters.total_migrations.saturating_add(1);
                all_reschedules.push((t.saturating_add(MIN_DECISION_STRIDE), id));
            }
        }

        all_births.sort_by_key(|(pa, _, x, y, _, _)| (*pa, *x, *y));
        for (parent_a, parent_b, x, y, genome, dialect) in all_births {
            if let Ok(child_id) = self.agent_pool.insert(()) {
                let cx = (x as usize) / CHUNK_DIM;
                let cy = (y as usize) / CHUNK_DIM;
                let cidx = cy * chunks_x + cx;
                if let (Some(dst), Ok(mind)) = (
                    self.chunks.get_mut(cidx),
                    AgentMind::new(genome, dialect),
                ) {
                    let mut hot = HotAgentState::new(child_id);
                    hot.x = x;
                    hot.y = y;
                    hot.energy_kcal = clamp_finite(mind.pheno().energy_cap * 0.6, 400.0, 20_000.0);
                    hot.set_hydration(0.8);
                    hot.set_core_temp_c(mind.pheno().thermal_pref_c);
                    hot.next_decision_tick = t.saturating_add(MIN_DECISION_STRIDE) as u32;
                    dst.hot.push(hot);
                    dst.minds.push(mind);
                    dst.needs_sort = true;
                    self.counters.total_births = self.counters.total_births.saturating_add(1);
                    all_reschedules.push((t.saturating_add(MIN_DECISION_STRIDE), child_id));
                    if let Some(ring) = prov.as_deref_mut() {
                        let _ = ring.record(
                            self.tick,
                            parent_a.to_u64(),
                            VERB_BIRTH,
                            child_id.to_u64(),
                            parent_b.to_u64(),
                        );
                    }
                }
            }
        }

        for chunk in &mut self.chunks {
            if chunk.needs_sort {
                chunk.sort_by_id();
            }
        }

        if let (Some(p), Some(start)) = (prof.as_deref_mut(), t_bar) {
            p.phase1_barrier_ns = p
                .phase1_barrier_ns
                .saturating_add(start.elapsed().as_nanos() as u64);
        }

        // Phase 2 — GlobalSync
        let t_asm = prof.is_some().then(Instant::now);
        if is_hour && !is_day {
            self.em_pulse_energy = sanitize_f32(self.em_pulse_energy * 0.5, 0.0);
        }
        if is_hour && !self.assemblies.is_empty() {
            let env = auton_ca::assembly::AssemblyEnv::default();
            for asm in &mut self.assemblies {
                let rep = asm.step_si(&env, 600.0);
                if rep.circuit_current_a.is_finite() && rep.circuit_current_a > self.counters.max_current_a {
                    self.counters.max_current_a = rep.circuit_current_a;
                    self.yearly_peaks.max_current_a = rep.circuit_current_a;
                    self.yearly_peaks.max_current_asm_id = Some(asm.id.to_u64());
                }
                if asm.z_m.is_finite() && asm.z_m > self.counters.max_altitude_m {
                    self.counters.max_altitude_m = asm.z_m;
                    self.yearly_peaks.max_altitude_m = asm.z_m;
                    self.yearly_peaks.max_altitude_asm_id = Some(asm.id.to_u64());
                }
                if rep.em_pulse.is_some() {
                    self.counters.em_pulses_emitted =
                        self.counters.em_pulses_emitted.saturating_add(1);
                }
            }
        }
        if let (Some(p), Some(start)) = (prof.as_deref_mut(), t_asm) {
            p.phase2_assemblies_ns = p
                .phase2_assemblies_ns
                .saturating_add(start.elapsed().as_nanos() as u64);
        }

        // Schedule reschedules sorted canonically by (target_tick, AgentId), keeping earliest wake per agent
        let t_res = prof.is_some().then(Instant::now);
        all_reschedules.sort_by_key(|&(tick, id)| (id, tick));
        all_reschedules.dedup_by_key(|entry| entry.1);
        all_reschedules.sort_by_key(|&(tick, id)| (tick, id));
        for (wake_tick, id) in all_reschedules {
            if self.agent_pool.contains(id) {
                let clamped = wake_tick.max(t.saturating_add(1)).min(t.saturating_add((WHEEL_HORIZON - 1) as u64));
                self.pending_wakes.insert(id, clamped);
                self.wheel
                    .schedule(clamped, id)
                    .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
            }
        }
        if is_day {
            let pop = self.population();
            if pop < self.counters.min_population {
                self.counters.min_population = pop;
            }
            if pop > self.counters.max_population {
                self.counters.max_population = pop;
            }
        }
        if let (Some(p), Some(start)) = (prof, t_res) {
            p.reschedule_ns = p
                .reschedule_ns
                .saturating_add(start.elapsed().as_nanos() as u64);
            p.ticks = p.ticks.saturating_add(1);
        }

        Ok(())
    }

    pub fn to_dynamic_keyframe(&self) -> Result<DynamicWorldKeyframe, SimError> {
        let active_ca_chunks: Vec<(u32, auton_ca::grid::ActiveChunk)> = self
            .grid
            .active_chunks
            .iter()
            .enumerate()
            .filter_map(|(idx, opt)| opt.as_ref().map(|c| (idx as u32, c.clone())))
            .collect();
        let payload_struct = WorldSnapshotPayload {
            tick: self.tick,
            agent_pool: self.agent_pool.clone(),
            item_pool: self.item_pool.clone(),
            assembly_pool: self.assembly_pool.clone(),
            chunks: self.chunks.clone(),
            assemblies: self.assemblies.clone(),
            active_ca_chunks,
            counters: self.counters.clone(),
            yearly_peaks: self.yearly_peaks,
            pending_wakes: self.pending_wakes.iter().map(|(&id, &t)| (t, id)).collect(),
            em_pulse_energy: self.em_pulse_energy,
        };
        let payload = bincode::serialize(&payload_struct)
            .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
        Ok(DynamicWorldKeyframe {
            config: self.config.clone(),
            tick: self.tick,
            grid_width: self.grid.width,
            grid_height: self.grid.height,
            payload,
        })
    }

    pub fn from_dynamic_keyframe(kf: &DynamicWorldKeyframe) -> Result<Self, SimError> {
        let mut grid = build_deterministic_grid(&kf.config)?;
        let decoded: WorldSnapshotPayload = bincode::deserialize(&kf.payload)
            .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
        decoded
            .agent_pool
            .validate()
            .map_err(SimError::Pool)?;

        for (idx, chunk) in decoded.active_ca_chunks {
            if let Some(slot) = grid.active_chunks.get_mut(idx as usize) {
                *slot = Some(chunk);
                grid.set_physics_bit(idx as usize, true);
            }
        }

        let mut wheel = TimingWheel::new(WHEEL_HORIZON)
            .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
        let mut pending_wakes = BTreeMap::new();
        for (wake_tick, id) in decoded.pending_wakes {
            if decoded.agent_pool.contains(id) {
                let target = wake_tick
                    .max(decoded.tick.get().saturating_add(1))
                    .min(decoded.tick.get().saturating_add((WHEEL_HORIZON - 1) as u64));
                pending_wakes.insert(id, target);
                wheel
                    .schedule(target, id)
                    .map_err(|e| SimError::NonFiniteState { context: e.to_string() })?;
            }
        }

        let mut chunks = decoded.chunks;
        for chunk in &mut chunks {
            for mind in &mut chunk.minds {
                mind.rebuild_pheno();
            }
            chunk.sort_by_id();
        }

        Ok(Self {
            config: kf.config.clone(),
            tick: decoded.tick,
            grid,
            agent_pool: decoded.agent_pool,
            item_pool: decoded.item_pool,
            assembly_pool: decoded.assembly_pool,
            chunks,
            assemblies: decoded.assemblies,
            wheel,
            pending_wakes,
            counters: decoded.counters,
            yearly_peaks: decoded.yearly_peaks,
            em_pulse_energy: decoded.em_pulse_energy,
        })
    }

    #[allow(clippy::type_complexity)]
    pub fn export_header_and_shards(&self) -> Result<(SnapshotHeader, Vec<(u32, Vec<u8>)>), ArchiveError> {
        let active_ca_chunks: Vec<(u32, auton_ca::grid::ActiveChunk)> = self
            .grid
            .active_chunks
            .iter()
            .enumerate()
            .filter_map(|(idx, opt)| opt.as_ref().map(|c| (idx as u32, c.clone())))
            .collect();
        let hdr_payload = WorldHeaderPayload {
            tick: self.tick,
            agent_pool: self.agent_pool.clone(),
            item_pool: self.item_pool.clone(),
            assembly_pool: self.assembly_pool.clone(),
            assemblies: self.assemblies.clone(),
            active_ca_chunks,
            counters: self.counters.clone(),
            yearly_peaks: self.yearly_peaks,
            pending_wakes: self.pending_wakes.iter().map(|(&id, &t)| (t, id)).collect(),
            em_pulse_energy: self.em_pulse_energy,
        };
        let payload = bincode::serialize(&hdr_payload)
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;
        let total_chunks = self.chunks.len() as u32;
        let num_shards = (self.chunks.len().div_ceil(CHUNKS_PER_SHARD)).max(1) as u32;
        let header = SnapshotHeader {
            config: self.config.clone(),
            tick: self.tick,
            grid_width: self.grid.width,
            grid_height: self.grid.height,
            total_chunks,
            num_shards,
            payload,
        };

        let mut shards = Vec::with_capacity(num_shards as usize);
        for shard_id in 0..num_shards {
            let start = (shard_id as usize) * CHUNKS_PER_SHARD;
            let end = (start + CHUNKS_PER_SHARD).min(self.chunks.len());
            let slice = if start < self.chunks.len() {
                &self.chunks[start..end]
            } else {
                &[]
            };
            let raw = bincode::serialize(slice).map_err(|e| ArchiveError::Codec(e.to_string()))?;
            shards.push((shard_id, raw));
        }

        Ok((header, shards))
    }

    pub fn hydrate_from_header_and_shards(
        header: &SnapshotHeader,
        shards: &[crate::ShardData],
    ) -> Result<Self, ArchiveError> {
        let mut grid = build_deterministic_grid(&header.config)
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;
        let hdr: WorldHeaderPayload = bincode::deserialize(&header.payload)
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;
        hdr.agent_pool
            .validate()
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;

        for (idx, chunk) in hdr.active_ca_chunks {
            if let Some(slot) = grid.active_chunks.get_mut(idx as usize) {
                *slot = Some(chunk);
                grid.set_physics_bit(idx as usize, true);
            }
        }

        let mut chunks: Vec<ChunkState> = Vec::with_capacity(header.total_chunks as usize);
        let mut sorted_shards: Vec<&crate::ShardData> = shards.iter().collect();
        sorted_shards.sort_by_key(|s| s.shard_id);
        for shard in sorted_shards {
            let mut decoded_chunks: Vec<ChunkState> = bincode::deserialize(&shard.payload)
                .map_err(|e| ArchiveError::Codec(e.to_string()))?;
            for c in &mut decoded_chunks {
                for mind in &mut c.minds {
                    mind.rebuild_pheno();
                }
                c.sort_by_id();
            }
            chunks.extend(decoded_chunks);
        }

        let mut wheel = TimingWheel::new(WHEEL_HORIZON)
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;
        let mut pending_wakes = BTreeMap::new();
        for (wake_tick, id) in hdr.pending_wakes {
            if hdr.agent_pool.contains(id) {
                let target = wake_tick
                    .max(hdr.tick.get().saturating_add(1))
                    .min(hdr.tick.get().saturating_add((WHEEL_HORIZON - 1) as u64));
                pending_wakes.insert(id, target);
                wheel
                    .schedule(target, id)
                    .map_err(|e| ArchiveError::Codec(e.to_string()))?;
            }
        }

        Ok(Self {
            config: header.config.clone(),
            tick: hdr.tick,
            grid,
            agent_pool: hdr.agent_pool,
            item_pool: hdr.item_pool,
            assembly_pool: hdr.assembly_pool,
            chunks,
            assemblies: hdr.assemblies,
            wheel,
            pending_wakes,
            counters: hdr.counters,
            yearly_peaks: hdr.yearly_peaks,
            em_pulse_energy: hdr.em_pulse_energy,
        })
    }

    pub fn collect_yearly_summary(&self, year: u32) -> Result<YearlySummary, SimError> {
        let mut pop = 0usize;
        let mut active_chunks = 0usize;
        let mut mass_sum = 0.0f32;
        let mut temp_sum = 0.0f32;
        let mut homeo_sum = 0.0f32;
        let mut aff_sum = 0.0f32;
        let mut inv_sum = 0.0f32;
        let mut repro_counts = [0u32; 4];
        let mut loco_counts = [0u32; 3];
        let mut grammar_nodes_total = 0usize;
        let mut lexicon_bindings_total = 0usize;
        let mut distinct_options_active = 0usize;
        let mut option_depth_sum = 0usize;
        let mut tom_val_sum = 0.0f32;
        let mut tom_att_sum = 0.0f32;
        let mut tom_fear_sum = 0.0f32;
        let mut tom_contacts = 0u64;
        let mut dialect_div_sum = 0.0f32;
        let mut dialect_pairs = 0u64;

        for chunk in &self.chunks {
            if !chunk.hot.is_empty() {
                active_chunks += 1;
            }
            grammar_nodes_total += chunk.grammar_nodes as usize;
            lexicon_bindings_total += chunk.lexicon_bindings as usize;
            distinct_options_active += chunk.option_count as usize;
            option_depth_sum += chunk.option_depth_sum as usize;
            tom_val_sum += chunk.tom_valence_sum;
            tom_att_sum += chunk.tom_attachment_sum;
            tom_fear_sum += chunk.tom_fear_sum;
            tom_contacts += chunk.tom_contacts;

            for mind in &chunk.minds {
                pop += 1;
                let p = mind.pheno();
                mass_sum += p.body_mass_kg;
                temp_sum += p.thermal_pref_c;
                homeo_sum += p.homeothermy;
                aff_sum += p.aff_polarity;
                inv_sum += p.offspring_investment;
                let r_idx = match mind.genome.repro_mode() {
                    ReproMode::AsexualFission => 0,
                    ReproMode::Hermaphrodite => 1,
                    ReproMode::MultiMatingType => 2,
                    ReproMode::BinarySexual => 3,
                };
                repro_counts[r_idx] += 1;
                let l_idx = match mind.genome.locomotion_mode() {
                    LocomotionMode::Terrestrial => 0,
                    LocomotionMode::Amphibious => 1,
                    LocomotionMode::Climbing => 2,
                };
                loco_counts[l_idx] += 1;
            }
            if chunk.minds.len() >= 2 {
                let d0 = &chunk.minds[0].dialect_vec;
                let d1 = &chunk.minds[1].dialect_vec;
                let intel = dialect_intelligibility(d0, d1);
                dialect_div_sum += clamp_finite(1.0 - intel, 0.0, 1.0);
                dialect_pairs += 1;
            }
        }

        let inv_pop = if pop > 0 { 1.0 / pop as f32 } else { 0.0 };
        let inv_tom = if tom_contacts > 0 { 1.0 / tom_contacts as f32 } else { 0.0 };
        let inv_opt = if distinct_options_active > 0 {
            1.0 / distinct_options_active as f32
        } else {
            0.0
        };
        let inv_dia = if dialect_pairs > 0 {
            1.0 / dialect_pairs as f32
        } else {
            0.0
        };

        let max_assembly_nodes = self
            .assemblies
            .iter()
            .map(|a| a.nodes.len())
            .max()
            .unwrap_or(0);

        Ok(YearlySummary {
            year,
            tick: self.tick.get(),
            population: pop,
            total_births: self.counters.total_births,
            total_deaths: self.counters.total_deaths,
            total_migrations: self.counters.total_migrations,
            active_chunks,
            mean_body_mass_kg: sanitize_f32(mass_sum * inv_pop, 0.0),
            mean_thermal_pref_c: sanitize_f32(temp_sum * inv_pop, 0.0),
            mean_homeothermy: sanitize_f32(homeo_sum * inv_pop, 0.0),
            mean_affiliation_polarity: sanitize_f32(aff_sum * inv_pop, 0.0),
            mean_offspring_investment: sanitize_f32(inv_sum * inv_pop, 0.0),
            repro_counts,
            loco_counts,
            live_assemblies: self.assemblies.len().min(MAX_WORLD_ASSEMBLIES),
            max_assembly_nodes,
            max_temp_c: sanitize_f32(self.counters.max_temp_c, 0.0),
            max_current_a: sanitize_f32(self.counters.max_current_a, 0.0),
            max_altitude_m: sanitize_f32(self.counters.max_altitude_m, 0.0),
            peak_pathogen_load: if self.config.ablations.ablate_pathogens {
                0.0
            } else {
                sanitize_f32(self.counters.peak_pathogen_load, 0.0)
            },
            active_marks: self.counters.active_marks,
            distinct_options_active,
            mean_option_depth: sanitize_f32(option_depth_sum as f32 * inv_opt, 0.0),
            grammar_nodes_total,
            lexicon_bindings_total,
            mean_dialect_divergence: sanitize_f32(dialect_div_sum * inv_dia, 0.0),
            mean_valence: if self.config.ablations.ablate_tom {
                0.0
            } else {
                sanitize_f32(tom_val_sum * inv_tom, 0.0)
            },
            mean_attachment: if self.config.ablations.ablate_tom {
                0.0
            } else {
                sanitize_f32(tom_att_sum * inv_tom, 0.0)
            },
            mean_fear: if self.config.ablations.ablate_tom {
                0.0
            } else {
                sanitize_f32(tom_fear_sum * inv_tom, 0.0)
            },
        })
    }

    pub fn collect_metrics(&self) -> Result<WorldMetrics, SimError> {
        let sum = self.collect_yearly_summary(self.tick.year() as u32)?;
        let hash = self.canonical_hash()?;
        let hash_no_cfg = self.canonical_state_hash_excluding_config()?;
        Ok(WorldMetrics {
            start_population: self.counters.start_population,
            end_population: self.population(),
            min_population: self.counters.min_population,
            max_population: self.counters.max_population,
            total_births: self.counters.total_births,
            total_deaths: self.counters.total_deaths,
            total_migrations: self.counters.total_migrations,
            social_contacts: self.counters.social_contacts,
            provisions: self.counters.provisions,
            force_impulses: self.counters.force_impulses,
            signal_exchanges: self.counters.signal_exchanges,
            scent_emissions: self.counters.scent_emissions,
            marks_scratched: self.counters.marks_scratched,
            excavations: self.counters.excavations,
            assemblies_created: self.counters.assemblies_created,
            em_pulses_emitted: self.counters.em_pulses_emitted,
            live_assemblies: sum.live_assemblies,
            max_assembly_nodes: sum.max_assembly_nodes,
            max_temp_c: sum.max_temp_c,
            max_current_a: sum.max_current_a,
            max_altitude_m: sum.max_altitude_m,
            peak_pathogen_load: sum.peak_pathogen_load,
            active_chunks: sum.active_chunks,
            active_marks: sum.active_marks,
            distinct_options_active: sum.distinct_options_active,
            mean_option_depth: sum.mean_option_depth,
            grammar_nodes_total: sum.grammar_nodes_total,
            lexicon_bindings_total: sum.lexicon_bindings_total,
            mean_dialect_divergence: sum.mean_dialect_divergence,
            mean_valence: sum.mean_valence,
            mean_attachment: sum.mean_attachment,
            mean_fear: sum.mean_fear,
            agent_slot_pool_len: self.agent_pool.len(),
            state_hash_hex: hash.to_hex().to_string(),
            state_hash_no_cfg_hex: hash_no_cfg.to_hex().to_string(),
        })
    }
}

pub fn run_sweep_inner<F>(
    config: ProfileConfig,
    years: u32,
    initial_agents: usize,
    parallel: bool,
    backend: ExecutionBackend,
    chronicle_path: Option<&Path>,
    mut on_year: F,
) -> Result<WorldMetrics, SimError>
where
    F: FnMut(u32, &WorldSimInner, &YearlySummary),
{
    let mut sim = WorldSimInner::new(config, initial_agents)?;
    let mut prov_opt = if let Some(path) = chronicle_path {
        let db = ChronicleDbInner::open(path).map_err(SimError::Provenance)?;
        Some(ProvenanceRing {
            inner: ProvenanceRingInner::new(4096, Some(db)),
        })
    } else {
        None
    };

    let y0 = sim.collect_yearly_summary(0)?;
    on_year(0, &sim, &y0);

    let mut due_scratch = Vec::new();
    for year in 1..=years {
        let target_tick = (year as u64).saturating_mul(TICKS_PER_YEAR);
        while sim.tick.get() < target_tick {
            sim.step_tick_internal(
                parallel,
                false,
                backend,
                &mut due_scratch,
                prov_opt.as_mut(),
                None,
            )?;
        }
        let summary = sim.collect_yearly_summary(year)?;
        on_year(year, &sim, &summary);
    }

    if let Some(ref mut prov) = prov_opt {
        prov.inner.flush_all().map_err(SimError::Provenance)?;
    }

    sim.collect_metrics()
}

pub fn run_sweep_to_archive_opts_inner<F>(
    config: ProfileConfig,
    years: u32,
    initial_agents: usize,
    parallel: bool,
    archive_path: &Path,
    opts: SweepArchiveOpts,
    mut on_year: F,
) -> Result<WorldMetrics, SimError>
where
    F: FnMut(u32, &YearlySummary),
{
    let iframe_interval = if opts.iframe_interval == 0 {
        DEFAULT_IFRAME_INTERVAL
    } else {
        opts.iframe_interval
    };

    let (mut sim, start_year, _start_tick, mid_year, arch, start_edge_id) = if opts.resume
        && archive_path.exists()
    {
        let arch = WorldArchiveInner::open_for_resume(archive_path).map_err(SimError::Archive)?;
        let (sim, latest_year, latest_tick, mid_year) =
            arch.resume_latest_sim().map_err(SimError::Archive)?;
        let max_edge = arch.read_max_edge_id().map_err(SimError::Archive)?;
        (sim, latest_year, latest_tick, mid_year, arch, max_edge.saturating_add(1))
    } else {
        let sim = WorldSimInner::new(config, initial_agents)?;
        let meta = ArchiveMeta::from_sim_inner(&sim, initial_agents);
        let arch = WorldArchiveInner::create(archive_path, &meta).map_err(SimError::Archive)?;
        (sim, 0, 0, false, arch, 1)
    };

    let mut iframe = IframeStateInner::new(iframe_interval);
    let mut prov = ProvenanceRing {
        inner: ProvenanceRingInner::with_start_id(4096, None, start_edge_id),
    };
    let writer = AsyncArchiveWriterInner::spawn(arch);

    // If starting fresh, persist year 0.
    if !opts.resume || (start_year == 0 && sim.tick.get() == 0 && !mid_year) {
        let y0 = sim.collect_yearly_summary(0)?;
        let payload =
            encode_sharded_year_inner(&sim, 0, &mut iframe, 1).map_err(SimError::Archive)?;
        let edges = prov.inner.drain_all();
        writer
            .send_year(0, y0.clone(), sim.yearly_peaks, payload, edges)
            .map_err(SimError::Archive)?;
        on_year(0, &y0);
    }

    let first_year_to_run = if mid_year {
        start_year
    } else {
        start_year.saturating_add(1)
    };

    let mut due_scratch = Vec::new();
    for year in first_year_to_run..=years {
        let target_tick = (year as u64).saturating_mul(TICKS_PER_YEAR);
        while sim.tick.get() < target_tick {
            sim.step_tick_internal(
                parallel,
                false,
                opts.backend,
                &mut due_scratch,
                Some(&mut prov),
                None,
            )?;
            if opts.checkpoint_every_ticks > 0
                && sim.tick.get().is_multiple_of(opts.checkpoint_every_ticks)
            {
                let kf = sim.to_dynamic_keyframe()?;
                let blob = encode_keyframe_zst_inner(&kf, 1).map_err(SimError::Archive)?;
                writer
                    .send_checkpoint(sim.tick.get(), year, blob)
                    .map_err(SimError::Archive)?;
            }
        }
        let summary = sim.collect_yearly_summary(year)?;
        let payload =
            encode_sharded_year_inner(&sim, year, &mut iframe, 1).map_err(SimError::Archive)?;
        let edges = prov.inner.drain_all();
        writer
            .send_year(year, summary.clone(), sim.yearly_peaks, payload, edges)
            .map_err(SimError::Archive)?;
        on_year(year, &summary);
    }

    let remaining_edges = prov.inner.drain_all();
    if !remaining_edges.is_empty() {
        writer
            .send_prov_batch(remaining_edges)
            .map_err(SimError::Archive)?;
    }

    writer.finalize().map_err(SimError::Archive)?;
    sim.collect_metrics()
}

pub fn decode_checkpoint_to_sim(blob: &[u8]) -> Result<WorldSimInner, ArchiveError> {
    let kf = decode_keyframe_zst_inner(blob, ArchiveLimits::default())?;
    WorldSimInner::from_dynamic_keyframe(&kf).map_err(|e| ArchiveError::Codec(e.to_string()))
}
