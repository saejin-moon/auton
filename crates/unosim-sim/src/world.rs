//! V5 `WorldSim`: zero-presumption embodied simulation adhering to all Six Guiding Mottos:
//! - True `O(due)` per-chunk bucketed 4-color Rayon parallelism + canonical `GlobalSync`
//! - Pure physical motors (`MotorPrim`), live `EvoMind` (`TypedOptions`, `ForwardModel`,
//!   `CompressionProgress`, `Empowerment`, recursive `GrammarExpr`, non-telepathic `Lexicon`,
//!   `Episode` recall, `TomModel`, `meta_contrast_salience`)
//! - Exact `40 B` `MatterComp`, `PhysicalGeometry`, `PhysicalMark`, and multi-node
//!   `StructuralAssembly` SI solvers with local reach, thermal/electrical coupling, and 2D vehicles
//! - De-biased evolvable biology (`Genome64` Kleiber allometry, ectotherm/endotherm, 4 repro modes,
//!   solitary-to-social polarity, locomotion modes) and bounded generational slot recycling.

use crate::provenance::{ChronicleDb, ProvenanceRing};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use unosim_ca::{
    AStarScratch, ActiveChunk, AssemblyEnv, AssemblyId, AssemblyMarker, AssemblyNode, BondPhase,
    CHUNK_DIM, ChunkCoord, DirtySparseGrid, Element, EmWavePulse, FaunaCohort, JointKind,
    MatterComp, PhysicalGeometry, PhysicalMark, PortalGraph, StructuralAssembly, TilePos,
    apply_kinematic_force, pathogen_exposure_risk, react_matter_pair, step_biochemistry,
};
use unosim_core::math::{atan2f, clamp_finite, sinf, sqrtf};
use unosim_core::{
    AgentId, DetRng, ItemId, ProfileConfig, SoaPool, TICKS_PER_DAY, TICKS_PER_YEAR, Tick,
    state_hash,
};
use unosim_mind::{
    ChunkTile, ColdAgentMind, Episode, ExprNode, Genome64, HotAgentState, ImitationBias,
    LocomotionMode, MotorPrim, OPTION_CAPACITY, ObservableSurface, ObservedMotorTrace, OptionStep, PeerPattern,
    ReproMode, SignalChannel, SignalPacket, TimingWheel, TypedOption, active_expr_count,
    bind_lexicon_symbol, decode_symbol, dialect_intelligibility, dialect_quantized_u16,
    drift_dialect, estimate_empowerment, eval_expr_pred, extract_expr_motor,
    imitate_observed_trace, intern_expr, meta_contrast_salience,
    quantize_context, quantize_external_scene, query_context_model, recall_salient_location,
    record_episode_hw, record_social_outcome, update_forward_model,
};
use unosim_worldgen::{
    ClimateConfig, WorldgenConfig, WorldgenSummary, generate_world, stratum_to_matter_comp,
};

use std::cell::RefCell;

thread_local! {
    /// Per-thread reusable zero-allocation A* scratch buffer (read-only pathfinding helper;
    /// epoch-reset on every call so result is 100% identical across threads and runs).
    static TLS_ASTAR: RefCell<AStarScratch> = RefCell::new(AStarScratch::default());
}

const MAX_CHUNK_ITEMS: usize = 64;
const MAX_WORLD_ASSEMBLIES: usize = 2048;
/// Maximum physical reach (meters) for binding, pushing, mounting, or unbinding an assembly (~2 tiles).
const ASSEMBLY_REACH_M: f32 = 8.5;

/// Loose physical matter item resting at concrete tile coordinates `(x, y)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WorldItem {
    pub id: ItemId,
    pub x: u16,
    pub y: u16,
    pub comp: MatterComp,
    pub geom: PhysicalGeometry,
    pub temp_k: f32,
    pub age_ticks: u32,
}

/// One spatial $32 \times 32$ chunk's local organism & loose-matter population (zero social structs).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkPopulation {
    pub coord: ChunkCoord,
    pub hot: Vec<HotAgentState>,
    pub cold: Vec<Box<ColdAgentMind>>,
    pub held_matter: Vec<Option<(MatterComp, PhysicalGeometry, f32)>>,
    pub repro_cooldown_tick: Vec<u64>,
    pub fauna: Vec<FaunaCohort>,
    pub ground_items: Vec<WorldItem>,
    pub needs_sort: bool,
}

struct PendingMigration {
    dest_chunk: ChunkCoord,
    hot: HotAgentState,
    cold: Box<ColdAgentMind>,
    held: Option<(MatterComp, PhysicalGeometry, f32)>,
    repro_cd: u64,
}

struct PendingBirth {
    dest_chunk: ChunkCoord,
    x: u16,
    y: u16,
    z: f32,
    parent_a: AgentId,
    parent_b: Option<AgentId>,
    dialect_bits: u16,
    dialect_vec: [f32; 8],
    genome: Genome64,
}

/// Deterministic assembly mutation queued during Phase 1 (4-color) and applied in Phase 2 (`GlobalSync`).
#[derive(Debug, Clone)]
enum AssemblyCmd {
    Create {
        source: AgentId,
        x_m: f32,
        y_m: f32,
        z_m: f32,
        node_a: AssemblyNode,
        node_b: AssemblyNode,
        joint: JointKind,
    },
    AttachNode {
        source: AgentId,
        assembly_id: AssemblyId,
        node: AssemblyNode,
        joint: JointKind,
    },
    FillCavity {
        source: AgentId,
        assembly_id: AssemblyId,
        fluid: MatterComp,
    },
    DrainCavity {
        source: AgentId,
        assembly_id: AssemblyId,
        dest_chunk: ChunkCoord,
        x: u16,
        y: u16,
    },
    UnbindNode {
        source: AgentId,
        assembly_id: AssemblyId,
        dest_chunk: ChunkCoord,
        x: u16,
        y: u16,
    },
    ApplyImpulse {
        source: AgentId,
        assembly_id: AssemblyId,
        torque: f32,
        thrust: f32,
        heading_rad: f32,
    },
}

/// Read-only per-phase wall-clock breakdown (never affects simulation state or determinism).
#[derive(Debug, Clone, Default)]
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

/// Strictly read-only localized intra-year peak telemetry (`#[serde(skip)]` on `WorldSim`
/// so V5 `.zst` binary layout and `canonical_hash()` stay 100% unchanged).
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

/// Seed-stripped dynamic simulation keyframe stored inside `WorldArchive::snapshots`
/// (omits static `grid.base` and `portals`, cutting `1024x1024` snapshots ~5x-10x).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynamicWorldKeyframe {
    pub config: ProfileConfig,
    pub climate: ClimateConfig,
    pub tick: Tick,
    pub grid_width: u16,
    pub grid_height: u16,
    pub active_chunks: Vec<Option<ActiveChunk>>,
    pub active_physics_bitmask: Vec<u64>,
    pub chunks: Vec<ChunkPopulation>,
    pub wheel: TimingWheel,
    pub assemblies: SoaPool<AssemblyMarker, StructuralAssembly>,
    pub active_em_pulses: Vec<EmWavePulse>,
    pub agent_chunk: Vec<u32>,
    pub agent_gen: Vec<u32>,
    pub free_agent_slots: Vec<u32>,
    pub next_item_idx: u32,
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
    pub max_temp_c: f32,
    pub max_current_a: f32,
    pub max_altitude_above_ground_m: f32,
    pub peak_pathogen_load: f32,
}

impl DynamicWorldKeyframe {
    /// Reattach deterministic seed-regenerated `base` strata and `portals` to reconstruct a bit-exact `WorldSim`.
    pub fn hydrate_with_base(self, base: Vec<unosim_ca::BaseTileStrata>, portals: PortalGraph) -> WorldSim {
        let mut grid = DirtySparseGrid::new(self.grid_width, self.grid_height);
        grid.base = base;
        grid.active_chunks = self.active_chunks;
        grid.active_physics_bitmask = self.active_physics_bitmask;
        let total_chunks = self.chunks.len();
        let mut color_chunks: [Vec<usize>; 4] = Default::default();
        for (idx, ch) in self.chunks.iter().enumerate() {
            color_chunks[ch.coord.checkerboard_color() as usize].push(idx);
        }
        WorldSim {
            config: self.config,
            climate: self.climate,
            tick: self.tick,
            grid,
            portals,
            chunks: self.chunks,
            wheel: self.wheel,
            assemblies: self.assemblies,
            active_em_pulses: self.active_em_pulses,
            agent_chunk: self.agent_chunk,
            agent_gen: self.agent_gen,
            free_agent_slots: self.free_agent_slots,
            next_item_idx: self.next_item_idx,
            start_population: self.start_population,
            min_population: self.min_population,
            max_population: self.max_population,
            total_births: self.total_births,
            total_deaths: self.total_deaths,
            total_migrations: self.total_migrations,
            social_contacts: self.social_contacts,
            provisions: self.provisions,
            force_impulses: self.force_impulses,
            signal_exchanges: self.signal_exchanges,
            scent_emissions: self.scent_emissions,
            marks_scratched: self.marks_scratched,
            excavations: self.excavations,
            assemblies_created: self.assemblies_created,
            em_pulses_emitted: self.em_pulses_emitted,
            max_temp_c: self.max_temp_c,
            max_current_a: self.max_current_a,
            max_altitude_above_ground_m: self.max_altitude_above_ground_m,
            peak_pathogen_load: self.peak_pathogen_load,
            yearly_peaks: YearlyPeakTelemetry::default(),
            color_chunks,
            chunk_due_lists: vec![Vec::new(); total_chunks],
            due_chunks_by_color: Default::default(),
            touched_chunks: Vec::new(),
            chunk_pop_scratch: vec![0; total_chunks],
            chunk_assemblies_scratch: vec![Vec::new(); total_chunks],
        }
    }
}

/// Read-only per-year observational summary (strictly zero simulation state impact).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
    /// Counts by `ReproMode`: `[AsexualFission, Hermaphrodite, MultiMatingType, BinarySexual]`.
    pub repro_counts: [u32; 4],
    /// Counts by `LocomotionMode`: `[Terrestrial, Amphibious, Climbing]`.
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

/// Purely value-neutral physical, ecological, and cognitive observables (Motto 5: "Expect Different").
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldMetrics {
    pub start_population: usize,
    pub final_population: usize,
    pub min_population: usize,
    pub max_population: usize,
    pub total_births: u64,
    pub total_deaths: u64,
    pub total_migrations: u64,
    pub ticks_simulated: u64,
    pub active_chunks_final: usize,
    pub social_contacts: u64,
    pub provisions: u64,
    pub force_impulses: u64,
    pub signal_exchanges: u64,
    pub scent_emissions: u64,
    pub marks_scratched: u64,
    pub active_marks_final: usize,
    pub excavations: u64,
    pub assemblies_created: u64,
    pub active_assemblies_final: usize,
    pub em_pulses_emitted: u64,
    pub max_temp_c: f32,
    pub max_current_a: f32,
    pub max_altitude_above_ground_m: f32,
    pub peak_pathogen_load: f32,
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

/// Full V5 deterministic simulation state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldSim {
    pub config: ProfileConfig,
    pub climate: ClimateConfig,
    pub tick: Tick,
    pub grid: DirtySparseGrid,
    pub portals: PortalGraph,
    pub chunks: Vec<ChunkPopulation>,
    pub wheel: TimingWheel,
    /// Global `SoaPool` read immutably in Phase 1 and mutated/stepped in canonical ID order in Phase 2.
    pub assemblies: SoaPool<AssemblyMarker, StructuralAssembly>,
    pub active_em_pulses: Vec<EmWavePulse>,
    /// Bounded slot-recycled agent tracking tables (`u32::MAX` = free slot; supports >65k chunks).
    pub agent_chunk: Vec<u32>,
    pub agent_gen: Vec<u32>,
    pub free_agent_slots: Vec<u32>,
    pub next_item_idx: u32,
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
    pub max_temp_c: f32,
    pub max_current_a: f32,
    pub max_altitude_above_ground_m: f32,
    pub peak_pathogen_load: f32,
    #[serde(skip)]
    pub yearly_peaks: YearlyPeakTelemetry,
    #[serde(skip)]
    color_chunks: [Vec<usize>; 4],
    #[serde(skip)]
    chunk_due_lists: Vec<Vec<AgentId>>,
    #[serde(skip)]
    due_chunks_by_color: [Vec<usize>; 4],
    #[serde(skip)]
    touched_chunks: Vec<usize>,
    #[serde(skip)]
    chunk_pop_scratch: Vec<u32>,
    #[serde(skip)]
    chunk_assemblies_scratch: Vec<Vec<(AssemblyId, f32, f32, f32, usize, bool, bool)>>,
}

/// Canonical state slice excluding `config.ablations` so ablation divergence checks are never tautological.
#[derive(Serialize)]
struct StateHashView<'a> {
    tick: Tick,
    grid: &'a DirtySparseGrid,
    chunks: &'a [ChunkPopulation],
    assemblies: &'a SoaPool<AssemblyMarker, StructuralAssembly>,
    active_em_pulses: &'a [EmWavePulse],
    agent_chunk: &'a [u32],
    agent_gen: &'a [u32],
    free_agent_slots: &'a [u32],
    next_item_idx: u32,
}

impl WorldSim {
    pub fn new(config: ProfileConfig, initial_agents: usize) -> (Self, WorldgenSummary) {
        assert!(
            config.grid_width >= 32
                && config.grid_height >= 32
                && config.grid_width <= 8192
                && config.grid_height <= 8192
                && config.grid_width % 32 == 0
                && config.grid_height % 32 == 0,
            "grid dimensions must be multiples of 32 in 32..=8192"
        );
        let climate = ClimateConfig::default();
        let wg_cfg = WorldgenConfig {
            width: config.grid_width as u16,
            height: config.grid_height as u16,
            seed: config.world_seed,
            valley_count: 4,
            seal_passes: config.ablations.ablate_passes,
            climate,
        };
        let (mut grid, summary) = generate_world(&wg_cfg);
        let portals = PortalGraph::build_from_grid(&grid, 175.0);

        let total_chunks = (grid.chunks_x as usize) * (grid.chunks_y as usize);
        let mut chunks: Vec<ChunkPopulation> = Vec::with_capacity(total_chunks);
        let mut color_chunks: [Vec<usize>; 4] = Default::default();
        for idx in 0..total_chunks {
            let cx = (idx % (grid.chunks_x as usize)) as u16;
            let cy = (idx / (grid.chunks_x as usize)) as u16;
            let coord = ChunkCoord { cx, cy };
            color_chunks[coord.checkerboard_color() as usize].push(idx);
            chunks.push(ChunkPopulation {
                coord,
                hot: Vec::new(),
                cold: Vec::new(),
                held_matter: Vec::new(),
                repro_cooldown_tick: Vec::new(),
                fauna: Vec::new(),
                ground_items: Vec::new(),
                needs_sort: false,
            });
        }

        // Collect habitable tiles across diverse ecological basins & climates (never empty-panic!)
        let w = grid.width as usize;
        let h = grid.height as usize;
        let margin = (w.min(h) / 16).clamp(1, 8);
        let mut habitable_by_basin: [Vec<TilePos>; 6] = Default::default();
        for y in margin..(h - margin) {
            for x in margin..(w - margin) {
                let b = &grid.base[y * w + x];
                if b.elevation_m > 1.0 && b.elevation_m < 155.0 && b.soil_npk >= 0.25 {
                    let bi = (b.basin_id as usize) % 6;
                    habitable_by_basin[bi].push(TilePos { x: x as u16, y: y as u16 });
                }
            }
        }
        // Fallback guarantee if an extreme seed had zero fertile interior tiles
        if habitable_by_basin.iter().all(|v| v.is_empty()) {
            for y in 1..(h - 1) {
                for x in 1..(w - 1) {
                    if grid.base[y * w + x].elevation_m > 0.0 {
                        habitable_by_basin[0].push(TilePos { x: x as u16, y: y as u16 });
                    }
                }
            }
            if habitable_by_basin[0].is_empty() {
                habitable_by_basin[0].push(TilePos {
                    x: (w / 2) as u16,
                    y: (h / 2) as u16,
                });
            }
        }

        let area_scale = ((w * h) / (256 * 256)).clamp(1, 16);
        let cohorts_per_basin = 8 * area_scale;
        let mut rng = DetRng::new(config.world_seed, 0, 0xF00D_BABE);
        for (bi, tiles) in habitable_by_basin.iter().enumerate() {
            if tiles.is_empty() {
                continue;
            }
            for k in 0..cohorts_per_basin {
                let pos = tiles[(k * 97 + bi * 13) % tiles.len()];
                let cc = ChunkCoord::from_tile(pos);
                let c_idx = grid.chunk_index(cc);
                let sp = (bi as u16) % 4;
                chunks[c_idx].fauna.push(FaunaCohort {
                    species_id: sp,
                    x: pos.x,
                    y: pos.y,
                    count: 14,
                    carrying_cap: 28,
                    flight_response: 0.25 + 0.15 * (sp as f32),
                    caloric_yield: 900.0 + 350.0 * (sp as f32),
                    body_mass_kg: 12.0 + 18.0 * (sp as f32),
                });
            }
        }

        let non_empty_basins: Vec<usize> = habitable_by_basin
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.is_empty())
            .map(|(i, _)| i)
            .collect();

        let mut wheel = TimingWheel::new(TICKS_PER_DAY as usize);
        let mut agent_chunk = vec![u32::MAX; initial_agents + 1];
        let mut agent_gen = vec![1u32; initial_agents + 1];

        for i in 0..initial_agents {
            let basin_slot = non_empty_basins[i % non_empty_basins.len()];
            let tiles = &habitable_by_basin[basin_slot];
            let anchor = tiles[(i * 73) % tiles.len()];
            let jx = (anchor.x as i32 + (rng.gen_range_u32(9) as i32 - 4))
                .clamp(1, w as i32 - 2) as u16;
            let jy = (anchor.y as i32 + (rng.gen_range_u32(9) as i32 - 4))
                .clamp(1, h as i32 - 2) as u16;
            let candidate_elev = grid.base[(jy as usize) * w + (jx as usize)].elevation_m;
            let pos = if candidate_elev > 0.0 && candidate_elev < 150.0 {
                TilePos { x: jx, y: jy }
            } else {
                anchor
            };
            let cc = ChunkCoord::from_tile(pos);
            let c_idx = grid.chunk_index(cc);
            grid.wake_chunk(cc);

            let slot_idx = (i + 1) as u32;
            let id = AgentId::new(slot_idx, 1);
            agent_chunk[slot_idx as usize] = c_idx as u32;
            agent_gen[slot_idx as usize] = 1;

            let genome = Genome64::random(&mut rng, basin_slot as u16);
            let mat_yrs = genome.maturity_years();
            let age_years = mat_yrs + rng.next_f32() * (mat_yrs * 1.4);
            let age_ticks = (age_years * (TICKS_PER_YEAR as f32)) as u32;
            let decision_offset = rng.gen_range_u32(6) as u32;

            // Neutral initial signal/dialect vectors (NO pre-clustered basin angles — divergence emerges!)
            let mut dialect_vec = [0.0_f32; 8];
            for d in &mut dialect_vec {
                *d = (rng.next_f32() - 0.5) * 0.45;
            }
            let dialect_bits = dialect_quantized_u16(&dialect_vec);
            let base_tile = &grid.base[(pos.y as usize) * w + (pos.x as usize)];
            let elev = base_tile.elevation_m;
            let cap_kcal = genome.energy_capacity_kcal();
            let start_temp = genome.thermal_pref_c() * genome.thermoregulation_homeothermy()
                + base_tile.temperature_mean_c * (1.0 - genome.thermoregulation_homeothermy());

            let posture = ObservableSurface::pack_posture(
                false,
                false,
                false,
                true,
                genome.mating_type(),
            );
            let hot = HotAgentState {
                id,
                surface: ObservableSurface::new(genome.bio_pheno_u16(), dialect_bits, 0, posture),
                x: pos.x,
                y: pos.y,
                z: elev,
                age_ticks,
                next_decision_tick: decision_offset,
                last_vital_tick: 0,
                energy_kcal: cap_kcal * (0.65 + 0.25 * rng.next_f32()),
                hydration: 0.95,
                core_temp_c: start_temp,
                tissue_integrity: 0.98,
                ..Default::default()
            };
            let mut cold = Box::new(ColdAgentMind::default());
            cold.genome = genome;
            cold.dialect_vec = dialect_vec;
            cold.options[0] = TypedOption::single(MotorPrim::Ingest, 0, 0);
            cold.options[1] = TypedOption::single(MotorPrim::Move, 0, 0);
            cold.options[2] = TypedOption::single(MotorPrim::Rest, 0, 0);

            wheel.schedule(decision_offset as u64, id);
            chunks[c_idx].hot.push(hot);
            chunks[c_idx].cold.push(cold);
            chunks[c_idx].held_matter.push(None);
            chunks[c_idx].repro_cooldown_tick.push(0);
            chunks[c_idx].needs_sort = true;
        }

        let sim = Self {
            config,
            climate,
            tick: Tick(0),
            grid,
            portals,
            chunks,
            wheel,
            assemblies: SoaPool::new(),
            active_em_pulses: Vec::new(),
            agent_chunk,
            agent_gen,
            free_agent_slots: Vec::new(),
            next_item_idx: 1,
            start_population: initial_agents,
            min_population: initial_agents,
            max_population: initial_agents,
            total_births: 0,
            total_deaths: 0,
            total_migrations: 0,
            social_contacts: 0,
            provisions: 0,
            force_impulses: 0,
            signal_exchanges: 0,
            scent_emissions: 0,
            marks_scratched: 0,
            excavations: 0,
            assemblies_created: 0,
            em_pulses_emitted: 0,
            max_temp_c: 20.0,
            max_current_a: 0.0,
            max_altitude_above_ground_m: 0.0,
            peak_pathogen_load: 0.0,
            yearly_peaks: YearlyPeakTelemetry::default(),
            color_chunks,
            chunk_due_lists: vec![Vec::new(); total_chunks],
            due_chunks_by_color: Default::default(),
            touched_chunks: Vec::new(),
            chunk_pop_scratch: vec![0; total_chunks],
            chunk_assemblies_scratch: vec![Vec::new(); total_chunks],
        };
        (sim, summary)
    }

    fn ensure_runtime_scratch(&mut self) {
        let total = self.chunks.len();
        if self.chunk_due_lists.len() != total {
            self.chunk_due_lists = vec![Vec::new(); total];
            self.chunk_pop_scratch = vec![0; total];
            self.chunk_assemblies_scratch = vec![Vec::new(); total];
            self.color_chunks = Default::default();
            for (idx, ch) in self.chunks.iter().enumerate() {
                self.color_chunks[ch.coord.checkerboard_color() as usize].push(idx);
            }
        }
    }

    /// Allocate a recycled or fresh generational `AgentId` (bounded pool over centuries).
    fn alloc_agent_id(&mut self, c_idx: u32) -> AgentId {
        if let Some(slot) = self.free_agent_slots.pop() {
            let s = slot as usize;
            self.agent_gen[s] = self.agent_gen[s].wrapping_add(1).max(1);
            self.agent_chunk[s] = c_idx;
            AgentId::new(slot, self.agent_gen[s])
        } else {
            let slot = self.agent_chunk.len() as u32;
            self.agent_chunk.push(c_idx);
            self.agent_gen.push(1);
            AgentId::new(slot, 1)
        }
    }

    fn free_agent_id(&mut self, id: AgentId) {
        let s = id.index as usize;
        if s > 0 && s < self.agent_chunk.len() && self.agent_chunk[s] != u32::MAX {
            self.agent_chunk[s] = u32::MAX;
            self.free_agent_slots.push(id.index);
        }
    }

    pub fn population(&self) -> usize {
        self.chunks.iter().map(|c| c.hot.len()).sum()
    }

    pub fn canonical_hash(&self) -> blake3::Hash {
        state_hash(self).expect("hash world state")
    }

    /// Canonical state hash EXCLUDING `self.config` so ablation divergence tests are non-tautological.
    pub fn canonical_state_hash_excluding_config(&self) -> blake3::Hash {
        let view = StateHashView {
            tick: self.tick,
            grid: &self.grid,
            chunks: &self.chunks,
            assemblies: &self.assemblies,
            active_em_pulses: &self.active_em_pulses,
            agent_chunk: &self.agent_chunk,
            agent_gen: &self.agent_gen,
            free_agent_slots: &self.free_agent_slots,
            next_item_idx: self.next_item_idx,
        };
        state_hash(&view).expect("hash world state without config")
    }

    /// Verify zero `NaN` / `Inf` values across all live organisms, active CA tiles, and assemblies.
    pub fn verify_all_finite(&self) -> Result<(), String> {
        for ch in &self.chunks {
            for h in &ch.hot {
                if !(h.z.is_finite()
                    && h.energy_kcal.is_finite()
                    && h.hydration.is_finite()
                    && h.core_temp_c.is_finite()
                    && h.tissue_integrity.is_finite()
                    && h.pain.is_finite()
                    && h.fatigue.is_finite()
                    && h.pathogen_load.is_finite()
                    && h.immune_response.is_finite()
                    && h.affiliation_stress.is_finite()
                    && h.gestation_progress.is_finite())
                {
                    return Err(format!("non-finite HotAgentState for {:?}", h.id));
                }
            }
        }
        for ac in self.grid.active_chunks.iter().flatten() {
            for t in &ac.tiles {
                if !(t.water_depth_m.is_finite()
                    && t.temperature_c.is_finite()
                    && t.pathogen_load.is_finite()
                    && t.flora_kcal.is_finite()
                    && t.elevation_delta_m.is_finite()
                    && t.surface_roughness.is_finite()
                    && t.scent_intensity.is_finite())
                {
                    return Err(format!("non-finite DynamicTileState in {:?}", ac.coord));
                }
            }
        }
        for (aid, asm) in self.assemblies.iter() {
            if !(asm.x_m.is_finite()
                && asm.y_m.is_finite()
                && asm.z_m.is_finite()
                && asm.vx_m_s.is_finite()
                && asm.vy_m_s.is_finite()
                && asm.vz_m_s.is_finite()
                && asm.angular_vel_rad_s.is_finite()
                && asm.circuit_current_a.is_finite())
            {
                return Err(format!("non-finite StructuralAssembly {:?}", aid));
            }
        }
        Ok(())
    }

    pub fn step_tick(
        &mut self,
        parallel: bool,
        due_scratch: &mut Vec<AgentId>,
        prov: Option<&mut ProvenanceRing>,
    ) {
        self.step_tick_internal(parallel, false, due_scratch, prov, None);
    }

    /// Force Rayon parallel paths regardless of grid size (guarantees real Rayon verification in soundness).
    pub fn step_tick_forced_rayon(
        &mut self,
        due_scratch: &mut Vec<AgentId>,
        prov: Option<&mut ProvenanceRing>,
    ) {
        self.step_tick_internal(true, true, due_scratch, prov, None);
    }

    /// Profiled tick step recording read-only phase nanoseconds (zero effect on simulation state).
    pub fn step_tick_profiled(
        &mut self,
        parallel: bool,
        due_scratch: &mut Vec<AgentId>,
        prov: Option<&mut ProvenanceRing>,
        prof: &mut StepProfile,
    ) {
        self.step_tick_internal(parallel, false, due_scratch, prov, Some(prof));
    }

    fn step_tick_internal(
        &mut self,
        parallel: bool,
        force_rayon: bool,
        due_scratch: &mut Vec<AgentId>,
        mut prov: Option<&mut ProvenanceRing>,
        mut prof: Option<&mut StepProfile>,
    ) {
        let t_start = prof.as_ref().map(|_| std::time::Instant::now());
        self.ensure_runtime_scratch();
        self.tick = self.tick.next();
        let t = self.tick.0;
        let is_day = self.tick.is_day_boundary();
        let is_hour = self.tick.is_hour_boundary();
        let ab = self.config.ablations;

        // Planetary axial-tilt seasonal oscillation (°C swing around annual mean)
        let year_phase = ((t % TICKS_PER_YEAR) as f32 / (TICKS_PER_YEAR as f32)) * std::f32::consts::TAU;
        let seasonal_temp_offset_c = sinf(year_phase) * (self.climate.axial_tilt_deg * 0.42);
        let season_repro_signal = 0.5 + 0.5 * sinf(year_phase);

        // 1. Drain TimingWheel -> O(due) per-chunk buckets with generational validation
        for &c_idx in &self.touched_chunks {
            self.chunk_due_lists[c_idx].clear();
        }
        self.touched_chunks.clear();
        for c in 0..4 {
            self.due_chunks_by_color[c].clear();
        }

        self.wheel.drain_tick_into(t, due_scratch);
        for &aid in due_scratch.iter() {
            let s = aid.index as usize;
            if s < self.agent_chunk.len() && self.agent_gen[s] == aid.generation {
                let c_idx = self.agent_chunk[s];
                if c_idx != u32::MAX && (c_idx as usize) < self.chunks.len() {
                    let ci = c_idx as usize;
                    if self.chunk_due_lists[ci].is_empty() {
                        self.touched_chunks.push(ci);
                        let col = self.chunks[ci].coord.checkerboard_color() as usize;
                        self.due_chunks_by_color[col].push(ci);
                    }
                    self.chunk_due_lists[ci].push(aid);
                }
            }
        }
        // Canonicalize chunk index order across sequential & Rayon paths
        for c in 0..4 {
            self.due_chunks_by_color[c].sort_unstable();
        }
        if let (Some(p), Some(ts)) = (prof.as_deref_mut(), t_start) {
            p.ticks += 1;
            p.wheel_drain_ns += ts.elapsed().as_nanos() as u64;
        }

        // 2. Parallel 2.5D CA physics step (hour/day boundaries only)
        let t_ca = prof.as_ref().map(|_| std::time::Instant::now());
        if is_hour || is_day {
            for (i, ch) in self.chunks.iter().enumerate() {
                self.chunk_pop_scratch[i] = ch.hot.len() as u32;
            }
            self.grid.step_active_physics_ex(
                self.tick,
                ab.ablate_pathogens,
                Some(&self.chunk_pop_scratch),
                force_rayon,
                seasonal_temp_offset_c,
            );
            if is_day {
                for ch in self.grid.active_chunks.iter().flatten() {
                    let base_x = (ch.coord.cx as usize) * CHUNK_DIM;
                    let base_y = (ch.coord.cy as usize) * CHUNK_DIM;
                    for (li, tile) in ch.tiles.iter().enumerate() {
                        if tile.pathogen_load > self.peak_pathogen_load {
                            self.peak_pathogen_load = tile.pathogen_load;
                        }
                        if tile.pathogen_load > self.yearly_peaks.peak_pathogen {
                            self.yearly_peaks.peak_pathogen = tile.pathogen_load;
                            self.yearly_peaks.peak_pathogen_x = (base_x + (li % CHUNK_DIM)) as u16;
                            self.yearly_peaks.peak_pathogen_y = (base_y + (li / CHUNK_DIM)) as u16;
                        }
                        if tile.temperature_c > self.yearly_peaks.max_temp_c {
                            self.yearly_peaks.max_temp_c = tile.temperature_c;
                            self.yearly_peaks.max_temp_x = (base_x + (li % CHUNK_DIM)) as u16;
                            self.yearly_peaks.max_temp_y = (base_y + (li / CHUNK_DIM)) as u16;
                        }
                    }
                }
                // Optional single-tile physical Beacon artifact (purely neutral EM pulse + mark;
                // sealed cleanly behind `--ablate-beacon`!)
                if !ab.ablate_beacon {
                    let bx = (self.grid.width / 2) as u16;
                    let by = (self.grid.height / 2) as u16;
                    let tm = self.config.scale.tile_meters;
                    let pulse_pattern = 0x55AA_33CC_00FF_00FF_u64 ^ ((t / TICKS_PER_DAY) & 0xFF);
                    self.active_em_pulses.push(EmWavePulse {
                        origin_x_m: (bx as f32) * tm,
                        origin_y_m: (by as f32) * tm,
                        freq_bin: 64,
                        amplitude: 12.0,
                        payload_u64: pulse_pattern,
                    });
                    self.em_pulses_emitted += 1;
                    self.grid.add_physical_mark(PhysicalMark::create(bx, by, pulse_pattern, 9.0));
                }
            }
        }
        if let (Some(p), Some(ts)) = (prof.as_deref_mut(), t_ca) {
            p.ca_physics_ns += ts.elapsed().as_nanos() as u64;
        }

        // 3. Phase 1: 4-Color Checkerboard Parallel Processing (`O(due)`)
        let seed = self.config.world_seed;
        let max_stride = self.config.scale.max_move_tiles_per_tick;
        let tile_meters = self.config.scale.tile_meters;
        let w = self.grid.width;
        let h = self.grid.height;
        let chunks_x = self.grid.chunks_x;
        let chunks_y = self.grid.chunks_y;

        let mut all_reschedules: Vec<(u64, AgentId)> = Vec::new();
        let mut all_migrations: Vec<PendingMigration> = Vec::new();
        let mut all_births: Vec<PendingBirth> = Vec::new();
        let mut all_assembly_cmds: Vec<AssemblyCmd> = Vec::new();
        let mut dirty_portal_chunks: Vec<ChunkCoord> = Vec::new();

        // Build O(assemblies) per-chunk spatial assembly index ONCE per tick (replaces O(chunks * 2048) scan!)
        for v in &mut self.chunk_assemblies_scratch {
            v.clear();
        }
        let chunk_span_m = (CHUNK_DIM as f32) * tile_meters;
        for (aid, asm) in self.assemblies.iter() {
            let has_hollow = asm.nodes.iter().any(|n| n.geom.hollowness > 0.35 && n.geom.porosity < 0.15);
            let has_fluid = asm.nodes.iter().any(|n| n.cavity_fluid.total_grams() > 1.0);
            let entry = (aid, asm.x_m, asm.y_m, asm.cache.open_circuit_emf_v, asm.nodes.len(), has_hollow, has_fluid);
            let min_cx = (((asm.x_m - ASSEMBLY_REACH_M).max(0.0) / chunk_span_m) as usize).min(chunks_x as usize - 1);
            let max_cx = (((asm.x_m + ASSEMBLY_REACH_M).max(0.0) / chunk_span_m) as usize).min(chunks_x as usize - 1);
            let min_cy = (((asm.y_m - ASSEMBLY_REACH_M).max(0.0) / chunk_span_m) as usize).min(chunks_y as usize - 1);
            let max_cy = (((asm.y_m + ASSEMBLY_REACH_M).max(0.0) / chunk_span_m) as usize).min(chunks_y as usize - 1);
            for cy in min_cy..=max_cy {
                for cx in min_cx..=max_cx {
                    self.chunk_assemblies_scratch[cy * (chunks_x as usize) + cx].push(entry);
                }
            }
        }

        for color in 0..4usize {
            let active_list: &[usize] = if is_day {
                &self.color_chunks[color]
            } else {
                &self.due_chunks_by_color[color]
            };
            if active_list.is_empty() {
                continue;
            }

            let due_in_color: usize = if is_day {
                active_list.len() * 4
            } else {
                active_list.iter().map(|&ci| self.chunk_due_lists[ci].len()).sum()
            };
            // Only pay Rayon thread-pool fork/join barrier when there is enough parallel work (~80+ due agents)
            let use_rayon = force_rayon || (parallel && due_in_color >= 80);
            let t_p1 = prof.as_ref().map(|_| std::time::Instant::now());
            if let Some(p) = prof.as_deref_mut() {
                if use_rayon {
                    p.rayon_color_calls += 1;
                } else {
                    p.seq_color_calls += 1;
                }
            }
            let grid_base = &self.grid.base;
            let portals = &self.portals;
            let chunk_asm_idx = &self.chunk_assemblies_scratch;
            let em_pulses = &self.active_em_pulses;
            let due_lists = &self.chunk_due_lists;
            let item_seed = self.next_item_idx;

            let outputs: Vec<(usize, ChunkTickOutput)> = if use_rayon {
                self.chunks
                    .par_iter_mut()
                    .zip(self.grid.active_chunks.par_iter_mut())
                    .enumerate()
                    .filter_map(|(c_idx, (pop, ca_slot))| {
                        if pop.coord.checkerboard_color() as usize != color {
                            return None;
                        }
                        if !is_day && due_lists[c_idx].is_empty() {
                            return None;
                        }
                        if pop.hot.is_empty() && pop.fauna.is_empty() && pop.ground_items.is_empty() {
                            return None;
                        }
                        let out = process_chunk_v5(
                            pop,
                            ca_slot.as_mut(),
                            grid_base,
                            portals,
                            &chunk_asm_idx[c_idx],
                            em_pulses,
                            &due_lists[c_idx],
                            t,
                            is_hour,
                            is_day,
                            seed,
                            w,
                            h,
                            chunks_x,
                            chunks_y,
                            max_stride,
                            tile_meters,
                            ab,
                            seasonal_temp_offset_c,
                            season_repro_signal,
                            item_seed.wrapping_add((c_idx as u32).wrapping_mul(1024)),
                        );
                        Some((c_idx, out))
                    })
                    .collect()
            } else {
                let mut seq_out = Vec::with_capacity(active_list.len());
                for &c_idx in active_list {
                    let pop = &mut self.chunks[c_idx];
                    if pop.hot.is_empty() && pop.fauna.is_empty() && pop.ground_items.is_empty() {
                        continue;
                    }
                    let out = process_chunk_v5(
                        pop,
                        self.grid.active_chunks[c_idx].as_mut(),
                        grid_base,
                        portals,
                        &chunk_asm_idx[c_idx],
                        em_pulses,
                        &due_lists[c_idx],
                        t,
                        is_hour,
                        is_day,
                        seed,
                        w,
                        h,
                        chunks_x,
                        chunks_y,
                        max_stride,
                        tile_meters,
                        ab,
                        seasonal_temp_offset_c,
                        season_repro_signal,
                        item_seed.wrapping_add((c_idx as u32).wrapping_mul(1024)),
                    );
                    seq_out.push((c_idx, out));
                }
                seq_out
            };
            if let (Some(p), Some(ts)) = (prof.as_deref_mut(), t_p1) {
                p.phase1_agents_ns += ts.elapsed().as_nanos() as u64;
            }
            let t_bar = prof.as_ref().map(|_| std::time::Instant::now());

            let mut freed_ids: Vec<AgentId> = Vec::new();
            let mut excav_ops: Vec<(ChunkCoord, TilePos, f32)> = Vec::new();
            let mut compact_ops: Vec<(TilePos, f32)> = Vec::new();
            let mut mark_ops: Vec<PhysicalMark> = Vec::new();
            let mut scent_ops: Vec<(TilePos, u64, f32)> = Vec::new();

            for (c_idx, mut o) in outputs {
                self.total_deaths += o.deaths;
                self.social_contacts += o.social_contacts;
                self.provisions += o.provisions;
                self.force_impulses += o.force_impulses;
                self.signal_exchanges += o.signal_exchanges;
                self.scent_emissions += o.scent_emissions;
                self.marks_scratched += o.marks_scratched;
                self.excavations += o.excavations;
                if o.items_minted > 0 {
                    self.next_item_idx = self.next_item_idx.wrapping_add(o.items_minted + 16);
                }
                if o.max_temp_c > self.max_temp_c {
                    self.max_temp_c = o.max_temp_c;
                }
                if o.max_temp_c > self.yearly_peaks.max_temp_c {
                    self.yearly_peaks.max_temp_c = o.max_temp_c;
                    self.yearly_peaks.max_temp_x = o.max_temp_pos.0;
                    self.yearly_peaks.max_temp_y = o.max_temp_pos.1;
                }
                all_reschedules.append(&mut o.reschedules);
                all_migrations.append(&mut o.migrations);
                all_births.append(&mut o.births);
                all_assembly_cmds.append(&mut o.assembly_cmds);
                freed_ids.append(&mut o.dead_ids);
                let src_cc = self.chunks[c_idx].coord;
                for (pos, depth) in o.excavations_pos {
                    excav_ops.push((src_cc, pos, depth));
                }
                compact_ops.append(&mut o.compactions);
                mark_ops.append(&mut o.new_marks);
                scent_ops.append(&mut o.scent_deposits);
            }

            freed_ids.sort();
            for dead_id in freed_ids {
                self.free_agent_id(dead_id);
                if let Some(p) = prov.as_deref_mut() {
                    p.record(self.tick, dead_id.as_u64(), 0xFE, 0, 0);
                }
            }

            // Apply deterministic excavations, road compactions, scents, and marks
            excav_ops.sort_by_key(|&(_, pos, _)| pos);
            for (src_cc, pos, depth) in excav_ops {
                let exposed_mineral = self.grid.excavate_tile(pos, depth);
                let lx = (pos.x as usize) % CHUNK_DIM;
                let ly = (pos.y as usize) % CHUNK_DIM;
                if lx == 0 || lx == CHUNK_DIM - 1 || ly == 0 || ly == CHUNK_DIM - 1 {
                    dirty_portal_chunks.push(src_cc);
                }
                let ci = self.grid.chunk_index(src_cc);
                let iid = ItemId::new(self.next_item_idx, 1);
                self.next_item_idx = self.next_item_idx.wrapping_add(1);
                let comp = stratum_to_matter_comp(exposed_mineral, 600.0);
                let b_t = self.grid.base[self.grid.base_index(pos)].temperature_mean_c + 273.15;
                let geom = PhysicalGeometry::from_matter(&comp, b_t);
                push_ground_item(
                    &mut self.chunks[ci].ground_items,
                    WorldItem {
                        id: iid,
                        x: pos.x,
                        y: pos.y,
                        comp,
                        geom,
                        temp_k: b_t,
                        age_ticks: 0,
                    },
                );
            }
            compact_ops.sort_by_key(|&(pos, _)| pos);
            for (pos, amt) in compact_ops {
                self.grid.compact_tile(pos, amt);
            }
            scent_ops.sort_by_key(|&(pos, bits, _)| (pos, bits));
            for (pos, bits, amt) in scent_ops {
                self.grid.deposit_scent(pos, bits, amt);
            }
            mark_ops.sort_by_key(|m| (m.y, m.x, m.motif_bits));
            for m in mark_ops {
                self.grid.add_physical_mark(m);
            }

            // Drain cross-chunk migrations deterministically (load chunk without forcing hourly CA wakeup!)
            all_migrations.sort_by_key(|m| m.hot.id);
            for mig in all_migrations.drain(..) {
                let c_idx = self.grid.chunk_index(mig.dest_chunk);
                self.grid.ensure_chunk_loaded(mig.dest_chunk);
                let s = mig.hot.id.index as usize;
                if s < self.agent_chunk.len() {
                    self.agent_chunk[s] = c_idx as u32;
                }
                self.chunks[c_idx].hot.push(mig.hot);
                self.chunks[c_idx].cold.push(mig.cold);
                self.chunks[c_idx].held_matter.push(mig.held);
                self.chunks[c_idx].repro_cooldown_tick.push(mig.repro_cd);
                self.chunks[c_idx].needs_sort = true;
                self.total_migrations += 1;
            }

            // Drain births deterministically (zero hardcoded kinship at birth!)
            all_births.sort_by_key(|b| (b.parent_a, b.x, b.y));
            for b in all_births.drain(..) {
                let c_idx = self.grid.chunk_index(b.dest_chunk);
                self.grid.ensure_chunk_loaded(b.dest_chunk);
                let child_id = self.alloc_agent_id(c_idx as u32);
                let mut cold = Box::new(ColdAgentMind::default());
                cold.genome = b.genome;
                cold.dialect_vec = b.dialect_vec;
                cold.options[0] = TypedOption::single(MotorPrim::Ingest, 0, 0);
                cold.options[1] = TypedOption::single(MotorPrim::Rest, 0, 0);
                let start_kcal = (b.genome.energy_capacity_kcal() * 0.78).clamp(500.0, 2600.0);
                let mat_cd = (b.genome.maturity_years() * (TICKS_PER_YEAR as f32)) as u64;
                let posture = ObservableSurface::pack_posture(
                    b.genome.dependent_years() > 0.25,
                    false,
                    false,
                    false,
                    b.genome.mating_type(),
                );
                let hot = HotAgentState {
                    id: child_id,
                    surface: ObservableSurface::new(b.genome.bio_pheno_u16(), b.dialect_bits, 0, posture),
                    x: b.x,
                    y: b.y,
                    z: b.z,
                    age_ticks: 0,
                    next_decision_tick: (t + 4) as u32,
                    last_vital_tick: t as u32,
                    energy_kcal: start_kcal,
                    hydration: 0.95,
                    core_temp_c: b.genome.thermal_pref_c(),
                    tissue_integrity: 0.96,
                    ..Default::default()
                };
                self.chunks[c_idx].hot.push(hot);
                self.chunks[c_idx].cold.push(cold);
                self.chunks[c_idx].held_matter.push(None);
                self.chunks[c_idx].repro_cooldown_tick.push(t + mat_cd);
                self.chunks[c_idx].needs_sort = true;
                all_reschedules.push((t + 4, child_id));
                self.total_births += 1;
                if let Some(p) = prov.as_deref_mut() {
                    p.record(
                        self.tick,
                        b.parent_a.as_u64(),
                        MotorPrim::Mate as u8,
                        child_id.as_u64(),
                        b.parent_b.map(|pb| pb.as_u64()).unwrap_or(0),
                    );
                }
            }
            if let (Some(p), Some(ts)) = (prof.as_deref_mut(), t_bar) {
                p.phase1_barrier_ns += ts.elapsed().as_nanos() as u64;
            }
        }

        // 4. Phase 2: Post-Barrier Deterministic GlobalSync (canonical sorted ID order!)
        let t_asm = prof.as_ref().map(|_| std::time::Instant::now());

        all_assembly_cmds.sort_by_key(|c| match c {
            AssemblyCmd::Create { source, .. } => (0u8, source.as_u64()),
            AssemblyCmd::AttachNode { source, .. } => (1u8, source.as_u64()),
            AssemblyCmd::FillCavity { source, .. } => (2u8, source.as_u64()),
            AssemblyCmd::DrainCavity { source, .. } => (3u8, source.as_u64()),
            AssemblyCmd::UnbindNode { source, .. } => (4u8, source.as_u64()),
            AssemblyCmd::ApplyImpulse { source, .. } => (5u8, source.as_u64()),
        });
        let max_x_m = (w as f32) * tile_meters - 1.0;
        let max_y_m = (h as f32) * tile_meters - 1.0;
        for cmd in all_assembly_cmds {
            match cmd {
                AssemblyCmd::Create { source, x_m, y_m, z_m, node_a, node_b, joint } => {
                    if self.assemblies.len() < MAX_WORLD_ASSEMBLIES {
                        let tmp = StructuralAssembly::new(AssemblyId::new(0, 1), x_m, y_m, z_m);
                        let aid = self.assemblies.insert(tmp);
                        if let Some(asm) = self.assemblies.get_mut(aid) {
                            asm.id = aid;
                            if let (Some(a), Some(b)) = (asm.add_node(node_a), asm.add_node(node_b)) {
                                asm.bind(a, b, joint, 0.3, 1200.0);
                                asm.rebuild_topology_cache();
                                self.assemblies_created += 1;
                                // Project multi-node rigid/canopy geometry onto local CA tile walls & shelter occlusion
                                let tx = ((asm.x_m / tile_meters) as usize).min(w as usize - 1);
                                let ty = ((asm.y_m / tile_meters) as usize).min(h as usize - 1);
                                let cc = ChunkCoord { cx: (tx / CHUNK_DIM) as u16, cy: (ty / CHUNK_DIM) as u16 };
                                let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
                                let has_canopy = asm.nodes.iter().any(|n| n.geom.hollowness > 0.30 || n.geom.curvature > 0.25);
                                let mass_kg = asm.cache.total_mass_kg;
                                let n_cnt = asm.nodes.len() as f32;
                                if mass_kg >= 0.8 || has_canopy {
                                    let ch = self.grid.wake_chunk(cc);
                                    if mass_kg >= 0.8 {
                                        let prev_w = ch.tiles[li].solid_wall_height;
                                        let new_w = prev_w.max((n_cnt * 0.45).min(4.0));
                                        ch.tiles[li].solid_wall_height = new_w;
                                        if prev_w < 1.5 && new_w >= 1.5 {
                                            dirty_portal_chunks.push(cc);
                                        }
                                    }
                                    if has_canopy {
                                        ch.tiles[li].roof_occlusion = ch.tiles[li].roof_occlusion.max((n_cnt * 0.25).min(0.90));
                                    }
                                }
                                if let Some(p) = prov.as_deref_mut() {
                                    p.record(self.tick, source.as_u64(), MotorPrim::Bind as u8, aid.as_u64(), 0);
                                }
                            }
                        }
                    }
                }
                AssemblyCmd::AttachNode { source: _, assembly_id, node, joint } => {
                    if let Some(asm) = self.assemblies.get_mut(assembly_id) {
                        let anchor = (asm.nodes.len().saturating_sub(1)) as u8;
                        if let Some(new_idx) = asm.add_node(node) {
                            asm.bind(anchor, new_idx, joint, 0.25, 1200.0);
                            asm.rebuild_topology_cache();
                            let tx = ((asm.x_m / tile_meters) as usize).min(w as usize - 1);
                            let ty = ((asm.y_m / tile_meters) as usize).min(h as usize - 1);
                            let cc = ChunkCoord { cx: (tx / CHUNK_DIM) as u16, cy: (ty / CHUNK_DIM) as u16 };
                            let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
                            let speed_sq = asm.vx_m_s * asm.vx_m_s + asm.vy_m_s * asm.vy_m_s;
                            let has_canopy = asm.nodes.iter().any(|n| n.geom.hollowness > 0.30 || n.geom.curvature > 0.25);
                            let n_cnt = asm.nodes.len() as f32;
                            if speed_sq < 0.09 && (asm.cache.total_mass_kg >= 0.8 || has_canopy) {
                                let ch = self.grid.wake_chunk(cc);
                                if asm.cache.total_mass_kg >= 0.8 {
                                    let prev_w = ch.tiles[li].solid_wall_height;
                                    let new_w = prev_w.max((n_cnt * 0.45).min(4.0));
                                    ch.tiles[li].solid_wall_height = new_w;
                                    if prev_w < 1.5 && new_w >= 1.5 {
                                        dirty_portal_chunks.push(cc);
                                    }
                                }
                                if has_canopy {
                                    ch.tiles[li].roof_occlusion = ch.tiles[li].roof_occlusion.max((n_cnt * 0.25).min(0.90));
                                }
                            }
                        }
                    }
                }
                AssemblyCmd::FillCavity { source: _, assembly_id, fluid } => {
                    let mut spilled: Option<(f32, f32, MatterComp, f32)> = None;
                    if let Some(asm) = self.assemblies.get_mut(assembly_id) {
                        if let Some(node) = asm.nodes.iter_mut().find(|n| n.geom.hollowness > 0.35 && n.geom.porosity < 0.15) {
                            if node.cavity_fluid.total_grams() > 1e-6 {
                                spilled = Some((asm.x_m, asm.y_m, std::mem::take(&mut node.cavity_fluid), node.temp_k));
                            }
                            node.cavity_fluid = fluid;
                            asm.topology_dirty = true;
                        }
                    }
                    if let Some((ax_m, ay_m, old_fluid, tk)) = spilled {
                        let tx = ((ax_m / tile_meters) as u16).min(w - 1);
                        let ty = ((ay_m / tile_meters) as u16).min(h - 1);
                        let ci = self.grid.chunk_index(ChunkCoord::from_tile(TilePos { x: tx, y: ty }));
                        let iid = ItemId::new(self.next_item_idx, 1);
                        self.next_item_idx = self.next_item_idx.wrapping_add(1);
                        let fgeom = PhysicalGeometry::from_matter(&old_fluid, tk);
                        push_ground_item(
                            &mut self.chunks[ci].ground_items,
                            WorldItem { id: iid, x: tx, y: ty, comp: old_fluid, geom: fgeom, temp_k: tk, age_ticks: 0 },
                        );
                    }
                }
                AssemblyCmd::DrainCavity { source, assembly_id, dest_chunk, x, y } => {
                    let drained = if let Some(asm) = self.assemblies.get_mut(assembly_id) {
                        if let Some(node) = asm.nodes.iter_mut().find(|n| n.cavity_fluid.total_grams() > 1.0) {
                            let fluid = std::mem::take(&mut node.cavity_fluid);
                            let tk = node.temp_k;
                            asm.topology_dirty = true;
                            Some((fluid, tk))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some((fluid, tk)) = drained {
                        let p = fluid.derive_props(tk);
                        let mut consumed = false;
                        let s_idx = source.index as usize;
                        if s_idx < self.agent_chunk.len() {
                            let aci = self.agent_chunk[s_idx] as usize;
                            if aci < self.chunks.len() {
                                if let Some(pos) = self.chunks[aci].hot.iter().position(|h| h.id == source && h.alive) {
                                    if p.edible_kcal_per_kg > 100.0 && p.toxicity < 0.5 {
                                        let cap_k = self.chunks[aci].cold[pos].genome.energy_capacity_kcal();
                                        self.chunks[aci].hot[pos].energy_kcal =
                                            (self.chunks[aci].hot[pos].energy_kcal + p.mass_kg * p.edible_kcal_per_kg).min(cap_k);
                                        self.chunks[aci].hot[pos].hydration = (self.chunks[aci].hot[pos].hydration + 0.30).min(1.0);
                                        consumed = true;
                                    } else if fluid.bond == BondPhase::IonicBrine && p.toxicity < 0.3 {
                                        self.chunks[aci].hot[pos].hydration = (self.chunks[aci].hot[pos].hydration + 0.45).min(1.0);
                                        consumed = true;
                                    }
                                }
                            }
                        }
                        if !consumed {
                            // Never discard cavity mass: spill non-potable/unconsumed fluid onto ground!
                            let ci = self.grid.chunk_index(dest_chunk);
                            let iid = ItemId::new(self.next_item_idx, 1);
                            self.next_item_idx = self.next_item_idx.wrapping_add(1);
                            let fgeom = PhysicalGeometry::from_matter(&fluid, tk);
                            push_ground_item(
                                &mut self.chunks[ci].ground_items,
                                WorldItem { id: iid, x, y, comp: fluid, geom: fgeom, temp_k: tk, age_ticks: 0 },
                            );
                        }
                    }
                }
                AssemblyCmd::UnbindNode { source: _, assembly_id, dest_chunk, x, y } => {
                    let popped = if let Some(asm) = self.assemblies.get_mut(assembly_id) {
                        let ax_m = asm.x_m;
                        let ay_m = asm.y_m;
                        let n = asm.pop_node();
                        let empty = asm.nodes.len() <= 1;
                        let rem_len = asm.nodes.len();
                        (n, empty, Some((ax_m, ay_m, rem_len)))
                    } else {
                        (None, false, None)
                    };
                    if let Some((ax_m, ay_m, rem_len)) = popped.2 {
                        let tx = ((ax_m / tile_meters) as usize).min(w as usize - 1);
                        let ty = ((ay_m / tile_meters) as usize).min(h as usize - 1);
                        let cc = ChunkCoord { cx: (tx / CHUNK_DIM) as u16, cy: (ty / CHUNK_DIM) as u16 };
                        let c_idx = self.grid.chunk_index(cc);
                        if let Some(ch) = self.grid.active_chunks[c_idx].as_mut() {
                            let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
                            let prev_w = ch.tiles[li].solid_wall_height;
                            if popped.1 {
                                ch.tiles[li].solid_wall_height = (prev_w - 0.90).max(0.0);
                                ch.tiles[li].roof_occlusion = (ch.tiles[li].roof_occlusion - 0.50).max(0.0);
                            } else {
                                ch.tiles[li].solid_wall_height = prev_w.min((rem_len as f32 * 0.45).min(4.0));
                                ch.tiles[li].roof_occlusion = ch.tiles[li].roof_occlusion.min((rem_len as f32 * 0.25).min(0.90));
                            }
                            if prev_w >= 1.5 && ch.tiles[li].solid_wall_height < 1.5 {
                                dirty_portal_chunks.push(cc);
                            }
                        }
                    }
                    if let Some(node) = popped.0 {
                        let ci = self.grid.chunk_index(dest_chunk);
                        let iid = ItemId::new(self.next_item_idx, 1);
                        self.next_item_idx = self.next_item_idx.wrapping_add(1);
                        push_ground_item(
                            &mut self.chunks[ci].ground_items,
                            WorldItem {
                                id: iid,
                                x,
                                y,
                                comp: node.comp,
                                geom: node.geom,
                                temp_k: node.temp_k,
                                age_ticks: 0,
                            },
                        );
                        // Strict mass conservation: never silently discard `cavity_fluid` on unbind!
                        if node.cavity_fluid.total_grams() > 1e-6 {
                            let fiid = ItemId::new(self.next_item_idx, 1);
                            self.next_item_idx = self.next_item_idx.wrapping_add(1);
                            let fgeom = PhysicalGeometry::from_matter(&node.cavity_fluid, node.temp_k);
                            push_ground_item(
                                &mut self.chunks[ci].ground_items,
                                WorldItem {
                                    id: fiid,
                                    x,
                                    y,
                                    comp: node.cavity_fluid,
                                    geom: fgeom,
                                    temp_k: node.temp_k,
                                    age_ticks: 0,
                                },
                            );
                        }
                    }
                    if popped.1 {
                        if let Some(rem) = self.assemblies.remove(assembly_id) {
                            let ci = self.grid.chunk_index(dest_chunk);
                            for node in rem.nodes {
                                let iid = ItemId::new(self.next_item_idx, 1);
                                self.next_item_idx = self.next_item_idx.wrapping_add(1);
                                push_ground_item(
                                    &mut self.chunks[ci].ground_items,
                                    WorldItem {
                                        id: iid,
                                        x,
                                        y,
                                        comp: node.comp,
                                        geom: node.geom,
                                        temp_k: node.temp_k,
                                        age_ticks: 0,
                                    },
                                );
                                if node.cavity_fluid.total_grams() > 1e-6 {
                                    let fiid = ItemId::new(self.next_item_idx, 1);
                                    self.next_item_idx = self.next_item_idx.wrapping_add(1);
                                    let fgeom = PhysicalGeometry::from_matter(&node.cavity_fluid, node.temp_k);
                                    push_ground_item(
                                        &mut self.chunks[ci].ground_items,
                                        WorldItem {
                                            id: fiid,
                                            x,
                                            y,
                                            comp: node.cavity_fluid,
                                            geom: fgeom,
                                            temp_k: node.temp_k,
                                            age_ticks: 0,
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
                AssemblyCmd::ApplyImpulse { source: _, assembly_id, torque, thrust, heading_rad } => {
                    if let Some(asm) = self.assemblies.get_mut(assembly_id) {
                        let tx = ((asm.x_m / tile_meters) as usize).min(w as usize - 1);
                        let ty = ((asm.y_m / tile_meters) as usize).min(h as usize - 1);
                        let b = &self.grid.base[ty * (w as usize) + tx];
                        let elev = self.grid.effective_elevation_m(tx, ty);
                        let cc = ChunkCoord { cx: (tx / CHUNK_DIM) as u16, cy: (ty / CHUNK_DIM) as u16 };
                        let (water_d, rough, dyn_temp_c) = self.grid.active_chunks[self.grid.chunk_index(cc)]
                            .as_ref()
                            .map(|ch| {
                                let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
                                (ch.tiles[li].water_depth_m, ch.tiles[li].surface_roughness, ch.tiles[li].temperature_c)
                            })
                            .unwrap_or_else(|| (self.grid.water_depth_at(tx, ty), 0.4, b.temperature_mean_c + seasonal_temp_offset_c));
                        // Biomechanical push-speed envelope: limb push impulse cannot accelerate a small
                        // mass past ~5 m/s in one step (`F <= m * (5.0 - v) / dt`)!
                        let speed_now = sqrtf(asm.vx_m_s * asm.vx_m_s + asm.vy_m_s * asm.vy_m_s);
                        let max_limb_thrust = asm.cache.total_mass_kg * (5.0 - speed_now).max(0.0);
                        let env = AssemblyEnv {
                            ambient_temp_k: dyn_temp_c + 273.15,
                            terrain_elev_m: elev,
                            terrain_roughness: rough,
                            water_depth_m: water_d,
                            external_torque_n_m: torque,
                            external_thrust_n: thrust.min(max_limb_thrust),
                            thrust_heading_rad: heading_rad,
                            ..Default::default()
                        };
                        let rep = asm.step_si(&env, 1.0);
                        asm.x_m = clamp_finite(asm.x_m, 1.0, max_x_m);
                        asm.y_m = clamp_finite(asm.y_m, 1.0, max_y_m);
                        let tx2 = ((asm.x_m / tile_meters) as usize).min(w as usize - 1);
                        let ty2 = ((asm.y_m / tile_meters) as usize).min(h as usize - 1);
                        let elev2 = self.grid.effective_elevation_m(tx2, ty2);
                        let alt = (asm.z_m - elev2).max(0.0);
                        if alt > self.max_altitude_above_ground_m {
                            self.max_altitude_above_ground_m = alt;
                        }
                        if alt > self.yearly_peaks.max_altitude_m {
                            self.yearly_peaks.max_altitude_m = alt;
                            self.yearly_peaks.max_altitude_x = tx2 as u16;
                            self.yearly_peaks.max_altitude_y = ty2 as u16;
                            self.yearly_peaks.max_altitude_asm_id = Some(assembly_id.as_u64());
                        }
                        let cur_abs = rep.circuit_current_a.abs();
                        if cur_abs > self.max_current_a {
                            self.max_current_a = cur_abs;
                        }
                        if cur_abs > self.yearly_peaks.max_current_a {
                            self.yearly_peaks.max_current_a = cur_abs;
                            self.yearly_peaks.max_current_x = tx as u16;
                            self.yearly_peaks.max_current_y = ty as u16;
                            self.yearly_peaks.max_current_asm_id = Some(assembly_id.as_u64());
                        }
                        if let Some(pulse) = rep.em_pulse {
                            self.active_em_pulses.push(pulse);
                            self.em_pulses_emitted += 1;
                        }
                    }
                }
            }
        }

        // Always expire stale EM pulses on the hourly boundary even if all assemblies were unbound
        if is_hour && (!is_day || ab.ablate_beacon) {
            self.active_em_pulses.clear();
        }

        // Level-2 cached stepping: step moving/energized/hot/rotating assemblies + anaerobic cavity fermentation
        if is_hour && !self.assemblies.is_empty() {
            let mut ids: Vec<AssemblyId> = self
                .assemblies
                .iter()
                .filter_map(|(id, asm)| {
                    let dynamic = asm.topology_dirty
                        || asm.vx_m_s.abs() > 0.05
                        || asm.vy_m_s.abs() > 0.05
                        || asm.vz_m_s.abs() > 0.05
                        || asm.angular_vel_rad_s.abs() > 0.05
                        || asm.cache.open_circuit_emf_v > 0.05
                        || asm.nodes.iter().any(|n| n.temp_k > 340.0 || n.cavity_fluid.total_grams() > 1.0);
                    if dynamic { Some(id) } else { None }
                })
                .collect();
            ids.sort();
            for aid in ids {
                if let Some(asm) = self.assemblies.get_mut(aid) {
                    let tx = ((asm.x_m / tile_meters) as usize).min(w as usize - 1);
                    let ty = ((asm.y_m / tile_meters) as usize).min(h as usize - 1);
                    let b = &self.grid.base[ty * (w as usize) + tx];
                    let elev = self.grid.effective_elevation_m(tx, ty);
                    let cc = ChunkCoord { cx: (tx / CHUNK_DIM) as u16, cy: (ty / CHUNK_DIM) as u16 };
                    let (water_d, rough, dyn_temp_c) = self.grid.active_chunks[self.grid.chunk_index(cc)]
                        .as_ref()
                        .map(|ch| {
                            let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
                            (ch.tiles[li].water_depth_m, ch.tiles[li].surface_roughness, ch.tiles[li].temperature_c)
                        })
                        .unwrap_or_else(|| (self.grid.water_depth_at(tx, ty), 0.4, b.temperature_mean_c + seasonal_temp_offset_c));
                    let env = AssemblyEnv {
                        ambient_temp_k: dyn_temp_c + 273.15,
                        terrain_elev_m: elev,
                        terrain_roughness: rough,
                        water_depth_m: water_d,
                        water_flow_m_s: (b.river_discharge * 0.02).min(3.5),
                        ..Default::default()
                    };
                    let rep = asm.step_si(&env, 10.0);
                    asm.x_m = clamp_finite(asm.x_m, 1.0, max_x_m);
                    asm.y_m = clamp_finite(asm.y_m, 1.0, max_y_m);
                    // Anaerobic fermentation inside hollow sealed assembly cavities!
                    if is_day {
                        for n in &mut asm.nodes {
                            if n.geom.hollowness > 0.35 && n.geom.porosity < 0.15 && n.cavity_fluid.bond == BondPhase::MolecularOrg {
                                let _ = step_biochemistry(&mut n.cavity_fluid, n.temp_k, 0.7, true, 1.0);
                            }
                        }
                    }
                    // Radiate hot assembly Joule/thermal energy & spinning rotor/bellows draft into active CA tile
                    if rep.joule_heat_w > 5.0 || asm.angular_vel_rad_s.abs() > 0.5 {
                        let ch = self.grid.wake_chunk(cc);
                        let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
                        if rep.joule_heat_w > 5.0 {
                            ch.tiles[li].temperature_c = clamp_finite(ch.tiles[li].temperature_c + rep.joule_heat_w * 0.02, -60.0, 2000.0);
                            if ch.tiles[li].temperature_c > self.max_temp_c {
                                self.max_temp_c = ch.tiles[li].temperature_c;
                            }
                            if ch.tiles[li].temperature_c > self.yearly_peaks.max_temp_c {
                                self.yearly_peaks.max_temp_c = ch.tiles[li].temperature_c;
                                self.yearly_peaks.max_temp_x = tx as u16;
                                self.yearly_peaks.max_temp_y = ty as u16;
                            }
                        }
                        if asm.angular_vel_rad_s.abs() > 0.5 {
                            ch.tiles[li].air_flow = ch.tiles[li].air_flow.max((asm.angular_vel_rad_s.abs() * 0.15).min(1.0));
                        }
                    }
                    let tx2 = ((asm.x_m / tile_meters) as usize).min(w as usize - 1);
                    let ty2 = ((asm.y_m / tile_meters) as usize).min(h as usize - 1);
                    let elev2 = self.grid.effective_elevation_m(tx2, ty2);
                    let alt = (asm.z_m - elev2).max(0.0);
                    if alt > self.max_altitude_above_ground_m {
                        self.max_altitude_above_ground_m = alt;
                    }
                    if alt > self.yearly_peaks.max_altitude_m {
                        self.yearly_peaks.max_altitude_m = alt;
                        self.yearly_peaks.max_altitude_x = tx2 as u16;
                        self.yearly_peaks.max_altitude_y = ty2 as u16;
                        self.yearly_peaks.max_altitude_asm_id = Some(aid.as_u64());
                    }
                    let cur_abs = rep.circuit_current_a.abs();
                    if cur_abs > self.max_current_a {
                        self.max_current_a = cur_abs;
                    }
                    if cur_abs > self.yearly_peaks.max_current_a {
                        self.yearly_peaks.max_current_a = cur_abs;
                        self.yearly_peaks.max_current_x = tx as u16;
                        self.yearly_peaks.max_current_y = ty as u16;
                        self.yearly_peaks.max_current_asm_id = Some(aid.as_u64());
                    }
                    if let Some(pulse) = rep.em_pulse {
                        self.active_em_pulses.push(pulse);
                        self.em_pulses_emitted += 1;
                    }
                }
            }
        }

        // Daily physical weathering of unmounted assemblies (strict mass conservation:
        // weathered nodes return to ground items, clear CA wall/roof footprints & dirty portals,
        // and use deterministic per-bond fracture probabilities without mutating `strain_m`).
        if is_day && !self.assemblies.is_empty() {
            let mut mounted_set = std::collections::BTreeSet::new();
            for ch in &self.chunks {
                for h_agent in &ch.hot {
                    if h_agent.alive {
                        if let Some(aid) = h_agent.mounted_assembly {
                            mounted_set.insert(aid);
                        }
                    }
                }
            }
            let all_aids: Vec<AssemblyId> = self.assemblies.iter().map(|(id, _)| id).collect();
            let mut weathered_drops: Vec<(u16, u16, MatterComp, PhysicalGeometry, f32)> = Vec::new();
            let mut ca_cleanups: Vec<(usize, usize, bool, usize)> = Vec::new();
            let mut to_remove: Vec<AssemblyId> = Vec::new();
            for aid in all_aids {
                if mounted_set.contains(&aid) {
                    continue;
                }
                if let Some(asm) = self.assemblies.get_mut(aid) {
                    if let Some(last) = asm.nodes.last() {
                        let base_p = match last.comp.bond {
                            BondPhase::MolecularOrg => 0.008_f32,
                            BondPhase::IonicBrine | BondPhase::Gas => 0.012,
                            BondPhase::CovalentNetwork => 0.0018,
                            BondPhase::Metallic => 0.0009,
                        };
                        let ox_mult = 1.0 + 0.5 * last.comp.oxidation;
                        let mut wrng = DetRng::new(self.config.world_seed ^ 0x5745_4154, self.tick.0, aid.as_u64());
                        if wrng.gen_bool((base_p * ox_mult).clamp(0.0, 0.25)) {
                            let ax_m = asm.x_m;
                            let ay_m = asm.y_m;
                            let tx = ((ax_m / tile_meters) as u16).min(w - 1);
                            let ty = ((ay_m / tile_meters) as u16).min(h - 1);
                            if let Some(node) = asm.pop_node() {
                                weathered_drops.push((tx, ty, node.comp, node.geom, node.temp_k));
                                if node.cavity_fluid.total_grams() > 1e-6 {
                                    let fgeom = PhysicalGeometry::from_matter(&node.cavity_fluid, node.temp_k);
                                    weathered_drops.push((tx, ty, node.cavity_fluid, fgeom, node.temp_k));
                                }
                            }
                            let removed_entire = asm.nodes.len() <= 1;
                            let rem_len = asm.nodes.len();
                            ca_cleanups.push((tx as usize, ty as usize, removed_entire, rem_len));
                            if removed_entire {
                                if let Some(rem) = asm.nodes.pop() {
                                    weathered_drops.push((tx, ty, rem.comp, rem.geom, rem.temp_k));
                                    if rem.cavity_fluid.total_grams() > 1e-6 {
                                        let fgeom = PhysicalGeometry::from_matter(&rem.cavity_fluid, rem.temp_k);
                                        weathered_drops.push((tx, ty, rem.cavity_fluid, fgeom, rem.temp_k));
                                    }
                                }
                                to_remove.push(aid);
                            }
                        }
                    } else {
                        to_remove.push(aid);
                    }
                }
            }
            for (tx, ty, removed_entire, rem_len) in ca_cleanups {
                let cc = ChunkCoord { cx: (tx / CHUNK_DIM) as u16, cy: (ty / CHUNK_DIM) as u16 };
                let c_idx = self.grid.chunk_index(cc);
                if let Some(ch) = self.grid.active_chunks[c_idx].as_mut() {
                    let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
                    let prev_w = ch.tiles[li].solid_wall_height;
                    if removed_entire {
                        ch.tiles[li].solid_wall_height = (prev_w - 0.90).max(0.0);
                        ch.tiles[li].roof_occlusion = (ch.tiles[li].roof_occlusion - 0.50).max(0.0);
                    } else {
                        ch.tiles[li].solid_wall_height = prev_w.min((rem_len as f32 * 0.45).min(4.0));
                        ch.tiles[li].roof_occlusion = ch.tiles[li].roof_occlusion.min((rem_len as f32 * 0.25).min(0.90));
                    }
                    if prev_w >= 1.5 && ch.tiles[li].solid_wall_height < 1.5 {
                        dirty_portal_chunks.push(cc);
                    }
                }
            }
            for aid in to_remove {
                let _ = self.assemblies.remove(aid);
            }
            for (tx, ty, comp, geom, temp_k) in weathered_drops {
                let ci = self.grid.chunk_index(ChunkCoord::from_tile(TilePos { x: tx, y: ty }));
                let iid = ItemId::new(self.next_item_idx, 1);
                self.next_item_idx = self.next_item_idx.wrapping_add(1);
                push_ground_item(
                    &mut self.chunks[ci].ground_items,
                    WorldItem { id: iid, x: tx, y: ty, comp, geom, temp_k, age_ticks: 0 },
                );
            }
        }

        // Sync mounted organisms to their riding assembly coordinates (including cross-chunk vehicle voyages
        // AND clearing stale `mounted_assembly` even if the final assembly in the world was disassembled!)
        {
            let mut cross_chunk_riders: Vec<(AgentId, usize, ChunkCoord, u16, u16, f32)> = Vec::new();
            for (src_ci, ch) in self.chunks.iter_mut().enumerate() {
                for h_agent in &mut ch.hot {
                    if let Some(aid) = h_agent.mounted_assembly {
                        if let Some(asm) = self.assemblies.get(aid) {
                            let nx = clamp_finite(asm.x_m / tile_meters, 0.0, (w - 1) as f32) as u16;
                            let ny = clamp_finite(asm.y_m / tile_meters, 0.0, (h - 1) as f32) as u16;
                            let dest_cc = ChunkCoord::from_tile(TilePos { x: nx, y: ny });
                            if dest_cc == ch.coord {
                                h_agent.x = nx;
                                h_agent.y = ny;
                                h_agent.z = asm.z_m;
                            } else {
                                cross_chunk_riders.push((h_agent.id, src_ci, dest_cc, nx, ny, asm.z_m));
                            }
                        } else {
                            h_agent.mounted_assembly = None;
                        }
                    }
                }
            }
            if !cross_chunk_riders.is_empty() {
                cross_chunk_riders.sort_by_key(|&(id, ..)| id);
                for (rid, src_ci, dest_cc, nx, ny, az) in cross_chunk_riders {
                    if let Some(pos) = self.chunks[src_ci].hot.iter().position(|h| h.id == rid) {
                        let mut r_hot = self.chunks[src_ci].hot.swap_remove(pos);
                        let r_cold = self.chunks[src_ci].cold.swap_remove(pos);
                        let r_held = self.chunks[src_ci].held_matter.swap_remove(pos);
                        let r_cd = self.chunks[src_ci].repro_cooldown_tick.swap_remove(pos);
                        self.chunks[src_ci].needs_sort = true;
                        r_hot.x = nx;
                        r_hot.y = ny;
                        r_hot.z = az;
                        let dst_ci = self.grid.chunk_index(dest_cc);
                        self.grid.ensure_chunk_loaded(dest_cc);
                        let s = rid.index as usize;
                        if s < self.agent_chunk.len() {
                            self.agent_chunk[s] = dst_ci as u32;
                        }
                        self.chunks[dst_ci].hot.push(r_hot);
                        self.chunks[dst_ci].cold.push(r_cold);
                        self.chunks[dst_ci].held_matter.push(r_held);
                        self.chunks[dst_ci].repro_cooldown_tick.push(r_cd);
                        self.chunks[dst_ci].needs_sort = true;
                        self.total_migrations += 1;
                    }
                }
            }
        }

        // Flush dirty HPA* portals (covers both excavations AND newly constructed assembly walls!)
        if let (Some(p), Some(ts)) = (prof.as_deref_mut(), t_asm) {
            p.phase2_assemblies_ns += ts.elapsed().as_nanos() as u64;
        }
        let t_port = prof.as_ref().map(|_| std::time::Instant::now());
        if !dirty_portal_chunks.is_empty() {
            dirty_portal_chunks.sort();
            dirty_portal_chunks.dedup();
            for cc in dirty_portal_chunks {
                self.portals.mark_dirty(cc);
            }
            self.portals.flush_dirty(&self.grid, 175.0);
        }
        if let (Some(p), Some(ts)) = (prof.as_deref_mut(), t_port) {
            p.phase2_portals_ns += ts.elapsed().as_nanos() as u64;
        }
        let t_resch = prof.as_ref().map(|_| std::time::Instant::now());
        all_reschedules.sort_by_key(|&(tick, id)| (tick, id));
        for (due_t, id) in all_reschedules {
            self.wheel.schedule(due_t, id);
        }
        if let (Some(p), Some(ts)) = (prof.as_deref_mut(), t_resch) {
            p.reschedule_ns += ts.elapsed().as_nanos() as u64;
        }

        if is_day {
            let pop = self.population();
            self.min_population = self.min_population.min(pop);
            self.max_population = self.max_population.max(pop);
        }
    }

    pub fn collect_metrics(&self) -> WorldMetrics {
        let mut pop_total = 0usize;
        let mut opt_count = 0usize;
        let mut opt_depth_sum = 0usize;
        let mut grammar_nodes = 0usize;
        let mut lex_bindings = 0usize;
        let mut val_sum = 0.0_f32;
        let mut att_sum = 0.0_f32;
        let mut fear_sum = 0.0_f32;
        let mut tom_n = 0usize;
        let mut dial_mean = [0.0_f32; 8];

        for ch in &self.chunks {
            for (i, h) in ch.hot.iter().enumerate() {
                if !h.alive {
                    continue;
                }
                pop_total += 1;
                let m = &ch.cold[i];
                for k in 0..8 {
                    dial_mean[k] += m.dialect_vec[k];
                }
                for o in m.options.iter() {
                    if o.occupied {
                        opt_count += 1;
                        opt_depth_sum += o.step_len as usize;
                    }
                }
                grammar_nodes += active_expr_count(&m.grammar);
                lex_bindings += m.lexicon.iter().filter(|l| l.occupied).count();
                for tm in m.tom_models.iter() {
                    if tm.occupied {
                        val_sum += tm.valence_ema;
                        att_sum += tm.attachment;
                        fear_sum += tm.fear;
                        tom_n += 1;
                    }
                }
            }
        }

        let mut mean_div = 0.0_f32;
        if pop_total > 0 {
            for k in 0..8 {
                dial_mean[k] /= pop_total as f32;
            }
            let mut d_sum = 0.0_f32;
            for ch in &self.chunks {
                for (i, h) in ch.hot.iter().enumerate() {
                    if h.alive {
                        let sq: f32 = ch.cold[i]
                            .dialect_vec
                            .iter()
                            .zip(dial_mean.iter())
                            .map(|(a, b)| (a - b) * (a - b))
                            .sum();
                        d_sum += sqrtf(sq);
                    }
                }
            }
            mean_div = d_sum / (pop_total as f32);
        }

        let active_marks: usize = self
            .grid
            .active_chunks
            .iter()
            .flatten()
            .map(|c| c.marks.len())
            .sum();

        WorldMetrics {
            start_population: self.start_population,
            final_population: pop_total,
            min_population: self.min_population,
            max_population: self.max_population,
            total_births: self.total_births,
            total_deaths: self.total_deaths,
            total_migrations: self.total_migrations,
            ticks_simulated: self.tick.0,
            active_chunks_final: self.grid.active_chunk_count(),
            social_contacts: self.social_contacts,
            provisions: self.provisions,
            force_impulses: self.force_impulses,
            signal_exchanges: self.signal_exchanges,
            scent_emissions: self.scent_emissions,
            marks_scratched: self.marks_scratched,
            active_marks_final: active_marks,
            excavations: self.excavations,
            assemblies_created: self.assemblies_created,
            active_assemblies_final: self.assemblies.len(),
            em_pulses_emitted: self.em_pulses_emitted,
            max_temp_c: self.max_temp_c,
            max_current_a: self.max_current_a,
            max_altitude_above_ground_m: self.max_altitude_above_ground_m,
            peak_pathogen_load: self.peak_pathogen_load,
            distinct_options_active: opt_count,
            mean_option_depth: if opt_count > 0 {
                opt_depth_sum as f32 / opt_count as f32
            } else {
                0.0
            },
            grammar_nodes_total: grammar_nodes,
            lexicon_bindings_total: lex_bindings,
            mean_dialect_divergence: mean_div,
            mean_valence: if tom_n > 0 { val_sum / tom_n as f32 } else { 0.0 },
            mean_attachment: if tom_n > 0 { att_sum / tom_n as f32 } else { 0.0 },
            mean_fear: if tom_n > 0 { fear_sum / tom_n as f32 } else { 0.0 },
            agent_slot_pool_len: self.agent_chunk.len(),
            state_hash_hex: self.canonical_hash().to_hex().to_string(),
            state_hash_no_cfg_hex: self.canonical_state_hash_excluding_config().to_hex().to_string(),
        }
    }

    /// Collect a lightweight read-only yearly telemetry summary including evolved genome averages.
    pub fn collect_yearly_summary(&self, year: u32) -> YearlySummary {
        let mut pop_total = 0usize;
        let mut mass_sum = 0.0_f32;
        let mut tpref_sum = 0.0_f32;
        let mut endo_sum = 0.0_f32;
        let mut aff_sum = 0.0_f32;
        let mut inv_sum = 0.0_f32;
        let mut repro_counts = [0u32; 4];
        let mut loco_counts = [0u32; 3];
        let mut opt_count = 0usize;
        let mut opt_depth_sum = 0usize;
        let mut grammar_nodes = 0usize;
        let mut lex_bindings = 0usize;
        let mut val_sum = 0.0_f32;
        let mut att_sum = 0.0_f32;
        let mut fear_sum = 0.0_f32;
        let mut tom_n = 0usize;
        let mut dial_mean = [0.0_f32; 8];

        for ch in &self.chunks {
            for (i, h) in ch.hot.iter().enumerate() {
                if !h.alive {
                    continue;
                }
                pop_total += 1;
                let m = &ch.cold[i];
                let g = &m.genome;
                mass_sum += g.body_mass_kg();
                tpref_sum += g.thermal_pref_c();
                endo_sum += g.thermoregulation_homeothermy();
                aff_sum += g.affiliation_polarity();
                inv_sum += g.offspring_investment();
                repro_counts[(g.repro_mode() as usize) % 4] += 1;
                loco_counts[(g.locomotion_mode() as usize) % 3] += 1;
                for k in 0..8 {
                    dial_mean[k] += m.dialect_vec[k];
                }
                for o in m.options.iter() {
                    if o.occupied {
                        opt_count += 1;
                        opt_depth_sum += o.step_len as usize;
                    }
                }
                grammar_nodes += active_expr_count(&m.grammar);
                lex_bindings += m.lexicon.iter().filter(|l| l.occupied).count();
                for tm in m.tom_models.iter() {
                    if tm.occupied {
                        val_sum += tm.valence_ema;
                        att_sum += tm.attachment;
                        fear_sum += tm.fear;
                        tom_n += 1;
                    }
                }
            }
        }

        let mut mean_div = 0.0_f32;
        if pop_total > 0 {
            let inv_n = 1.0 / (pop_total as f32);
            for k in 0..8 {
                dial_mean[k] *= inv_n;
            }
            let mut d_sum = 0.0_f32;
            for ch in &self.chunks {
                for (i, h) in ch.hot.iter().enumerate() {
                    if h.alive {
                        let sq: f32 = ch.cold[i]
                            .dialect_vec
                            .iter()
                            .zip(dial_mean.iter())
                            .map(|(a, b)| (a - b) * (a - b))
                            .sum();
                        d_sum += sqrtf(sq);
                    }
                }
            }
            mean_div = d_sum * inv_n;
        }

        let max_nodes = self.assemblies.iter().map(|(_, a)| a.nodes.len()).max().unwrap_or(0);
        let active_marks: usize = self
            .grid
            .active_chunks
            .iter()
            .flatten()
            .map(|c| c.marks.len())
            .sum();
        let inv_pop = if pop_total > 0 { 1.0 / (pop_total as f32) } else { 0.0 };

        YearlySummary {
            year,
            tick: self.tick.0,
            population: pop_total,
            total_births: self.total_births,
            total_deaths: self.total_deaths,
            total_migrations: self.total_migrations,
            active_chunks: self.grid.active_chunk_count(),
            mean_body_mass_kg: mass_sum * inv_pop,
            mean_thermal_pref_c: tpref_sum * inv_pop,
            mean_homeothermy: endo_sum * inv_pop,
            mean_affiliation_polarity: aff_sum * inv_pop,
            mean_offspring_investment: inv_sum * inv_pop,
            repro_counts,
            loco_counts,
            live_assemblies: self.assemblies.len(),
            max_assembly_nodes: max_nodes,
            max_temp_c: self.max_temp_c,
            max_current_a: self.max_current_a,
            max_altitude_m: self.max_altitude_above_ground_m,
            peak_pathogen_load: self.peak_pathogen_load,
            active_marks,
            distinct_options_active: opt_count,
            mean_option_depth: if opt_count > 0 {
                opt_depth_sum as f32 / opt_count as f32
            } else {
                0.0
            },
            grammar_nodes_total: grammar_nodes,
            lexicon_bindings_total: lex_bindings,
            mean_dialect_divergence: mean_div,
            mean_valence: if tom_n > 0 { val_sum / tom_n as f32 } else { 0.0 },
            mean_attachment: if tom_n > 0 { att_sum / tom_n as f32 } else { 0.0 },
            mean_fear: if tom_n > 0 { fear_sum / tom_n as f32 } else { 0.0 },
        }
    }

    /// Extract a seed-stripped `DynamicWorldKeyframe` (omits static `grid.base` and `portals`).
    pub fn to_dynamic_keyframe(&self) -> DynamicWorldKeyframe {
        DynamicWorldKeyframe {
            config: self.config.clone(),
            climate: self.climate,
            tick: self.tick,
            grid_width: self.grid.width,
            grid_height: self.grid.height,
            active_chunks: self.grid.active_chunks.clone(),
            active_physics_bitmask: self.grid.active_physics_bitmask.clone(),
            chunks: self.chunks.clone(),
            wheel: self.wheel.clone(),
            assemblies: self.assemblies.clone(),
            active_em_pulses: self.active_em_pulses.clone(),
            agent_chunk: self.agent_chunk.clone(),
            agent_gen: self.agent_gen.clone(),
            free_agent_slots: self.free_agent_slots.clone(),
            next_item_idx: self.next_item_idx,
            start_population: self.start_population,
            min_population: self.min_population,
            max_population: self.max_population,
            total_births: self.total_births,
            total_deaths: self.total_deaths,
            total_migrations: self.total_migrations,
            social_contacts: self.social_contacts,
            provisions: self.provisions,
            force_impulses: self.force_impulses,
            signal_exchanges: self.signal_exchanges,
            scent_emissions: self.scent_emissions,
            marks_scratched: self.marks_scratched,
            excavations: self.excavations,
            assemblies_created: self.assemblies_created,
            em_pulses_emitted: self.em_pulses_emitted,
            max_temp_c: self.max_temp_c,
            max_current_a: self.max_current_a,
            max_altitude_above_ground_m: self.max_altitude_above_ground_m,
            peak_pathogen_load: self.peak_pathogen_load,
        }
    }
}

#[derive(Default)]
struct ChunkTickOutput {
    deaths: u64,
    social_contacts: u64,
    provisions: u64,
    force_impulses: u64,
    signal_exchanges: u64,
    scent_emissions: u64,
    marks_scratched: u64,
    excavations: u64,
    items_minted: u32,
    max_temp_c: f32,
    max_temp_pos: (u16, u16),
    reschedules: Vec<(u64, AgentId)>,
    migrating_dests: Vec<(AgentId, ChunkCoord)>,
    migrations: Vec<PendingMigration>,
    births: Vec<PendingBirth>,
    dead_ids: Vec<AgentId>,
    assembly_cmds: Vec<AssemblyCmd>,
    excavations_pos: Vec<(TilePos, f32)>,
    new_marks: Vec<PhysicalMark>,
    compactions: Vec<(TilePos, f32)>,
    scent_deposits: Vec<(TilePos, u64, f32)>,
}

/// Attempt lossless elemental merge of `src` into `dst` (succeeds iff union of active elements <= 6).
fn try_merge_matter(dst: &mut MatterComp, src: &MatterComp) -> bool {
    let mut ids = [Element::EMPTY; 6];
    let mut len = 0usize;
    for s in 0..6 {
        if dst.ids[s] != Element::EMPTY && dst.grams[s] > 1e-6 {
            ids[len] = dst.ids[s];
            len += 1;
        }
    }
    for s in 0..6 {
        let el = src.ids[s];
        if el != Element::EMPTY && src.grams[s] > 1e-6 {
            if !ids[..len].contains(&el) {
                if len >= 6 {
                    return false;
                }
                ids[len] = el;
                len += 1;
            }
        }
    }
    let m_dst = dst.total_grams().max(0.0);
    let m_src = src.total_grams().max(0.0);
    let m_tot = (m_dst + m_src).max(1e-6);
    dst.oxidation = clamp_finite((dst.oxidation * m_dst + src.oxidation * m_src) / m_tot, 0.0, 1.0);
    dst.order = clamp_finite((dst.order * m_dst + src.order * m_src) / m_tot, 0.0, 1.0);
    for s in 0..6 {
        let el = src.ids[s];
        let g = src.grams[s];
        if el != Element::EMPTY && g > 1e-6 {
            let ok = dst.add_element(el, g);
            debug_assert!(ok, "union checked <= 6 elements");
        }
    }
    true
}

fn push_ground_item(items: &mut Vec<WorldItem>, item: WorldItem) {
    if items.len() >= MAX_CHUNK_ITEMS {
        // Strict mass conservation: coalesce into the nearest compatible ground item (preferring matching
        // bond phase & tile) instead of deleting mass!
        let mut best_idx: Option<(usize, u32)> = None;
        for (idx, existing) in items.iter().enumerate() {
            let bond_pen = if existing.comp.bond == item.comp.bond { 0u32 } else { 10_000 };
            let dist = existing.x.abs_diff(item.x) as u32 + existing.y.abs_diff(item.y) as u32;
            let score = bond_pen + dist;
            if best_idx.map(|(_, s)| score < s).unwrap_or(true) {
                let mut probe = existing.comp;
                if try_merge_matter(&mut probe, &item.comp) {
                    best_idx = Some((idx, score));
                }
            }
        }
        if let Some((idx, _)) = best_idx {
            let m_old = items[idx].comp.total_grams().max(0.0);
            let m_new = item.comp.total_grams().max(0.0);
            let m_tot = (m_old + m_new).max(1e-6);
            if try_merge_matter(&mut items[idx].comp, &item.comp) {
                items[idx].temp_k = clamp_finite((items[idx].temp_k * m_old + item.temp_k * m_new) / m_tot, 50.0, 4000.0);
                items[idx].geom = PhysicalGeometry::from_matter(&items[idx].comp, items[idx].temp_k);
                return;
            }
        }
        // Fallback: coalesce two oldest compatible existing items so the chunk stays bounded without mass loss.
        let mut pair: Option<(usize, usize)> = None;
        'outer: for i in 0..items.len() {
            for j in (i + 1)..items.len() {
                let mut probe = items[i].comp;
                if try_merge_matter(&mut probe, &items[j].comp) {
                    pair = Some((i, j));
                    break 'outer;
                }
            }
        }
        if let Some((i, j)) = pair {
            let other = items.swap_remove(j);
            let m_old = items[i].comp.total_grams().max(0.0);
            let m_new = other.comp.total_grams().max(0.0);
            let m_tot = (m_old + m_new).max(1e-6);
            let _ = try_merge_matter(&mut items[i].comp, &other.comp);
            items[i].temp_k = clamp_finite((items[i].temp_k * m_old + other.temp_k * m_new) / m_tot, 50.0, 4000.0);
            items[i].geom = PhysicalGeometry::from_matter(&items[i].comp, items[i].temp_k);
        }
    }
    items.push(item);
}

#[inline]
fn classify_held_matter(held: &Option<(MatterComp, PhysicalGeometry, f32)>) -> u8 {
    let Some((comp, _, tk)) = held else {
        return 0;
    };
    let p = comp.derive_props(*tk);
    if *tk > 550.0 {
        4
    } else if p.edible_kcal_per_kg > 100.0 && p.toxicity < 0.35 {
        1
    } else if p.hardness >= 4.0 {
        2
    } else if p.resistivity_ohm_m < 1e-2 {
        5
    } else {
        3
    }
}

/// Fast O(n log n) canonical chunk sort via index permutation (replaces O(n^2) insertion sort).
fn sort_chunk_by_id(pop: &mut ChunkPopulation) {
    let n = pop.hot.len();
    if n <= 1 {
        pop.needs_sort = false;
        return;
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_unstable_by_key(|&i| pop.hot[i].id);
    let mut new_hot = Vec::with_capacity(n);
    let mut new_held = Vec::with_capacity(n);
    let mut new_cd = Vec::with_capacity(n);
    for &i in &order {
        new_hot.push(pop.hot[i]);
        new_held.push(pop.held_matter[i]);
        new_cd.push(pop.repro_cooldown_tick[i]);
    }
    // Reorder Box<ColdAgentMind> without cloning 55 KB structs!
    let mut old_cold: Vec<Option<Box<ColdAgentMind>>> = pop.cold.drain(..).map(Some).collect();
    let mut new_cold = Vec::with_capacity(n);
    for &i in &order {
        if let Some(b) = old_cold[i].take() {
            new_cold.push(b);
        }
    }
    pop.hot = new_hot;
    pop.cold = new_cold;
    pop.held_matter = new_held;
    pop.repro_cooldown_tick = new_cd;
    pop.needs_sort = false;
}

#[inline]
fn tile_passable_for(
    loco: LocomotionMode,
    eff_elev: f32,
    water_d: f32,
    wall_h: f32,
) -> bool {
    let (min_e, max_e, max_w, max_wall) = match loco {
        LocomotionMode::Terrestrial => (0.0, 175.0, 1.2, 1.5),
        LocomotionMode::Amphibious => (-8.0, 160.0, 5.0, 1.2),
        LocomotionMode::Climbing => (0.0, 260.0, 1.0, 3.0),
    };
    eff_elev > min_e && eff_elev <= max_e && water_d < max_w && wall_h < max_wall
}

#[allow(clippy::too_many_arguments)]
fn process_chunk_v5(
    pop: &mut ChunkPopulation,
    mut ca: Option<&mut ActiveChunk>,
    grid_base: &[unosim_ca::BaseTileStrata],
    portals: &PortalGraph,
    chunk_assemblies: &[(AssemblyId, f32, f32, f32, usize, bool, bool)],
    em_pulses: &[EmWavePulse],
    due_ids: &[AgentId],
    t: u64,
    is_hour: bool,
    is_day: bool,
    seed: u64,
    w: u16,
    h: u16,
    chunks_x: u16,
    chunks_y: u16,
    max_stride: u16,
    tile_meters: f32,
    ab: unosim_core::AblationConfig,
    seasonal_temp_offset_c: f32,
    season_repro_signal: f32,
    mut item_id_cursor: u32,
) -> ChunkTickOutput {
    let mut out = ChunkTickOutput::default();

    if pop.needs_sort && pop.hot.len() > 1 {
        sort_chunk_by_id(pop);
    }

    // Hourly ground-item thermal equilibration with CA tile
    if is_hour && !pop.ground_items.is_empty() {
        if let Some(chunk) = ca.as_deref() {
            for gi in &mut pop.ground_items {
                let li = ((gi.y as usize) % CHUNK_DIM) * CHUNK_DIM + ((gi.x as usize) % CHUNK_DIM);
                let tile_k = chunk.tiles[li].temperature_c + 273.15;
                gi.temp_k = clamp_finite(gi.temp_k + (tile_k - gi.temp_k) * 0.20, 50.0, 2200.0);
            }
        }
    }

    // Daily local ecology & ground-item biochemical stepping
    if is_day {
        for (f_idx, f) in pop.fauna.iter_mut().enumerate() {
            let domain = ((pop.coord.cy as u64) << 40)
                | ((pop.coord.cx as u64) << 28)
                | ((f.y as u64) << 16)
                | ((f.x as u64) << 4)
                | (f_idx as u64);
            let mut frng = DetRng::new(seed, t, domain);
            f.step_daily(&mut frng);
        }
        for gi in &mut pop.ground_items {
            gi.age_ticks = gi.age_ticks.saturating_add(TICKS_PER_DAY as u32);
            let b = &grid_base[(gi.y as usize) * (w as usize) + (gi.x as usize)];
            // Open ground items spoil aerobically (fermentation occurs inside sealed assembly cavities!)
            let _ = step_biochemistry(&mut gi.comp, gi.temp_k, b.surface_moisture, false, 1.0);
        }
        let mut rng_sen = DetRng::new(seed, t, ((pop.coord.cy as u64) << 16) | (pop.coord.cx as u64));
        for i in 0..pop.hot.len() {
            if !pop.hot[i].alive {
                continue;
            }
            pop.hot[i].age_ticks = pop.hot[i].age_ticks.saturating_add(TICKS_PER_DAY as u32);
            let age_y = (pop.hot[i].age_ticks as f32) / (TICKS_PER_YEAR as f32);
            let g = &pop.cold[i].genome;
            let sen_onset = g.senescence_onset_years() / g.senescence_rate();
            let dep_y = g.dependent_years();
            let p_die = if age_y > sen_onset {
                ((age_y - sen_onset) * 0.0020 * g.senescence_rate()).clamp(0.0, 0.20)
            } else if dep_y > 0.25 && age_y < dep_y * 0.45 {
                0.0005
            } else {
                0.00003
            };
            if rng_sen.gen_bool(p_die) {
                pop.hot[i].alive = false;
            }
        }
    }

    if due_ids.is_empty() && !is_day {
        return out;
    }

    // Light cycle using deterministic `libm` sinf
    let day_phase = ((t % TICKS_PER_DAY) as f32 / (TICKS_PER_DAY as f32)) * std::f32::consts::TAU;
    let light_level = 0.5 + 0.5 * sinf(day_phase - 1.57);

    // `due_ids` is already canonically sorted by `TimingWheel::drain_tick_into`
    let mut prev_aid: Option<AgentId> = None;
    for &aid in due_ids {
        if prev_aid == Some(aid) {
            continue;
        }
        prev_aid = Some(aid);
        let Ok(i) = pop.hot.binary_search_by_key(&aid, |h| h.id) else {
            continue;
        };
        if !pop.hot[i].alive {
            continue;
        }

        let id = pop.hot[i].id;
        let x = pop.hot[i].x as usize;
        let y = pop.hot[i].y as usize;
        let b_idx = y * (w as usize) + x;
        let base_t = &grid_base[b_idx];
        let li = (y % CHUNK_DIM) * CHUNK_DIM + (x % CHUNK_DIM);

        let (tile_temp_c, tile_water, tile_pathogen, tile_flora, tile_rough, tile_scent, tile_scent_i, tile_air_flow) =
            if let Some(chunk) = ca.as_deref() {
                let dtile = &chunk.tiles[li];
                (
                    dtile.temperature_c,
                    dtile.water_depth_m,
                    dtile.pathogen_load,
                    dtile.flora_kcal,
                    dtile.surface_roughness,
                    dtile.scent_bits,
                    dtile.scent_intensity,
                    dtile.air_flow,
                )
            } else {
                (
                    base_t.temperature_mean_c + seasonal_temp_offset_c,
                    if base_t.river_discharge > 25.0 { 0.4 } else { 0.0 },
                    0.0,
                    if base_t.elevation_m > 0.0 && base_t.elevation_m < 195.0 {
                        (base_t.soil_npk * base_t.surface_moisture * 4800.0).clamp(0.0, 5500.0)
                    } else {
                        0.0
                    },
                    0.4,
                    0,
                    0.0,
                    0.0,
                )
            };

        let genome = pop.cold[i].genome;
        let mut rng = DetRng::new(seed, t, id.as_u64());

        // --- CONTINUOUS DELTA-T PHYSIOLOGY (Kleiber allometry, ectotherm/endotherm, SIR immunity) ---
        let dt_ticks = t.saturating_sub(pop.hot[i].last_vital_tick as u64).clamp(1, 24) as f32;
        let dt_days = dt_ticks / (TICKS_PER_DAY as f32);
        pop.hot[i].last_vital_tick = t as u32;

        let age_y = (pop.hot[i].age_ticks as f32) / (TICKS_PER_YEAR as f32);
        let mat_y = genome.maturity_years();
        let dep_y = genome.dependent_years();
        let age_scale = if age_y < mat_y * 0.7 { 0.55 } else { 1.0 };
        let gest_scale = if pop.hot[i].gestation_progress > 0.0 { 1.12 } else { 1.0 };
        let cap_kcal = genome.energy_capacity_kcal();
        let basal_burn = genome.basal_kcal_per_day() * age_scale * gest_scale * dt_days;
        pop.hot[i].energy_kcal = clamp_finite(pop.hot[i].energy_kcal - basal_burn, 0.0, cap_kcal * 1.1);
        pop.hot[i].hydration = clamp_finite(
            pop.hot[i].hydration - genome.hydration_loss_per_day() * dt_days,
            0.0,
            1.0,
        );

        // Ectotherm <-> Endotherm thermoregulation (ZERO hardcoded 37.0 C!)
        let pref_c = genome.thermal_pref_c();
        let homeo_k = genome.thermoregulation_homeothermy();
        let target_core = pref_c * homeo_k + tile_temp_c * (1.0 - homeo_k);
        pop.hot[i].core_temp_c = clamp_finite(
            pop.hot[i].core_temp_c + (target_core - pop.hot[i].core_temp_c) * (0.25 * dt_days).min(0.6),
            -20.0,
            60.0,
        );
        let t_err = (tile_temp_c - pref_c).abs();
        if t_err > genome.thermal_tolerance_span_c() {
            let excess = t_err - genome.thermal_tolerance_span_c();
            // Endotherms burn extra calories defending core temp; ectotherms lose mobility/tissue integrity
            pop.hot[i].energy_kcal = (pop.hot[i].energy_kcal - excess * 4.2 * homeo_k * dt_days).max(0.0);
            pop.hot[i].tissue_integrity = (pop.hot[i].tissue_integrity - excess * 0.003 * dt_days).max(0.0);
            pop.hot[i].pain = (pop.hot[i].pain + 0.05).min(1.0);
        }

        // Circadian fatigue aligned to evolvable nocturnal (-1) <-> diurnal (+1) locus
        let circ = genome.circadian_light_coupling();
        let off_phase = if circ * (light_level - 0.5) < -0.15 { 1.45 } else { 0.85 };
        pop.hot[i].fatigue = clamp_finite(pop.hot[i].fatigue + 0.55 * off_phase * dt_days, 0.0, 1.0);

        // Active SEIR-like pathogen infection, adaptive `immune_response`, & environmental shedding!
        if !ab.ablate_pathogens {
            let risk = pathogen_exposure_risk(tile_pathogen, genome.immune_strength(), false);
            let immunity_shield = (1.0 - 0.75 * pop.hot[i].immune_response).clamp(0.15, 1.0);
            if risk > 0.0 && rng.gen_bool(risk * immunity_shield * dt_days * 4.0) {
                pop.hot[i].pathogen_load = (pop.hot[i].pathogen_load + 0.25).min(1.0);
            }
            if pop.hot[i].pathogen_load > 0.01 {
                // Shed pathogen back onto current CA tile (enables cross-basin epidemic spread without 24h fluid wake!)
                if let Some(chunk) = ca.as_deref_mut() {
                    let shed = pop.hot[i].pathogen_load * 0.06 * dt_days;
                    chunk.tiles[li].pathogen_load = (chunk.tiles[li].pathogen_load + shed).min(1.0);
                }
                // Adaptive immune response ramps up while infected and accelerates clearance
                pop.hot[i].immune_response = clamp_finite(
                    pop.hot[i].immune_response + 0.22 * genome.immune_strength() * dt_days,
                    0.0,
                    1.0,
                );
                let clear = (0.14 * genome.immune_strength() + 0.35 * pop.hot[i].immune_response) * dt_days;
                pop.hot[i].pathogen_load = (pop.hot[i].pathogen_load - clear).max(0.0);
                pop.hot[i].tissue_integrity = (pop.hot[i].tissue_integrity - pop.hot[i].pathogen_load * 0.065 * dt_days).max(0.0);
            } else if pop.hot[i].immune_response > 0.001 {
                // Acquired immunity wanes slowly over weeks
                pop.hot[i].immune_response = (pop.hot[i].immune_response - 0.012 * dt_days).max(0.0);
            }
        } else {
            pop.hot[i].pathogen_load = 0.0;
            pop.hot[i].immune_response = 0.0;
        }

        if pop.hot[i].energy_kcal <= 10.0 || pop.hot[i].hydration <= 0.02 {
            pop.hot[i].tissue_integrity = (pop.hot[i].tissue_integrity - 0.16 * dt_days).max(0.0);
            pop.hot[i].pain = (pop.hot[i].pain + 0.12).min(1.0);
        } else {
            if pop.hot[i].tissue_integrity < 1.0
                && pop.hot[i].energy_kcal > cap_kcal * 0.35
                && pop.hot[i].hydration > 0.25
            {
                pop.hot[i].tissue_integrity = (pop.hot[i].tissue_integrity + 0.10 * dt_days).min(1.0);
            }
            if pop.hot[i].pain > 0.0 && t_err <= genome.thermal_tolerance_span_c() {
                pop.hot[i].pain = (pop.hot[i].pain - 0.14 * dt_days).max(0.0);
            }
        }

        // Gestation / incubation progression (evolvable duration & clutch size!)
        if pop.hot[i].gestation_progress > 0.0 {
            pop.hot[i].gestation_progress += dt_days / genome.gestation_days();
            if pop.hot[i].gestation_progress >= 1.0 {
                pop.hot[i].gestation_progress = 0.0;
                let base_child_g = pop.cold[i]
                    .fetal_genome
                    .take()
                    .unwrap_or_else(|| genome.clone_with_mutation(&mut rng));
                let co_parent = pop.cold[i].co_parent_id.take();
                let clutch = genome.clutch_size();
                for c_k in 0..clutch {
                    let child_g = if c_k == 0 {
                        base_child_g
                    } else {
                        base_child_g.clone_with_mutation(&mut rng)
                    };
                    // Generational articulatory drift enables true regional dialect divergence across basins!
                    let mut child_dial = pop.cold[i].dialect_vec;
                    for d in &mut child_dial {
                        *d = clamp_finite(*d + (rng.next_f32() - 0.5) * 0.28, -3.0, 3.0);
                    }
                    let d_bits = dialect_quantized_u16(&child_dial);
                    out.births.push(PendingBirth {
                        dest_chunk: pop.coord,
                        x: pop.hot[i].x,
                        y: pop.hot[i].y,
                        z: pop.hot[i].z,
                        parent_a: id,
                        parent_b: co_parent,
                        dialect_bits: d_bits,
                        dialect_vec: child_dial,
                        genome: child_g,
                    });
                }
            }
        }

        if pop.hot[i].tissue_integrity <= 0.0 {
            pop.hot[i].alive = false;
            continue;
        }

        // Update visible non-telepathic body cues on `ObservableSurface`
        let is_juvenile = dep_y > 0.25 && age_y < dep_y;
        let hungry_distress = pop.hot[i].energy_kcal < cap_kcal * 0.35;
        let injured = pop.hot[i].pain > 0.25 || pop.hot[i].tissue_integrity < 0.7;
        let repro_ready = age_y >= mat_y
            && pop.hot[i].gestation_progress == 0.0
            && t >= pop.repro_cooldown_tick[i]
            && pop.hot[i].energy_kcal > cap_kcal * 0.48
            && pop.hot[i].tissue_integrity > 0.50;
        let posture = ObservableSurface::pack_posture(
            is_juvenile,
            hungry_distress,
            injured,
            repro_ready,
            genome.mating_type(),
        );
        let carried_cue = classify_held_matter(&pop.held_matter[i]) as u16;
        pop.hot[i].surface = pop.hot[i].surface.with_posture(posture).with_carried(carried_cue);

        // Dedicated sleep/rest vital-only fast path (NEVER collides with `option_cursor`!)
        let crisis = pop.hot[i].energy_kcal < cap_kcal * 0.32
            || pop.hot[i].hydration < 0.30
            || pop.hot[i].pain > 0.4;
        if pop.hot[i].sleep_ticks > 0 && !crisis {
            pop.hot[i].sleep_ticks -= 1;
            pop.hot[i].fatigue = (pop.hot[i].fatigue - 0.14).max(0.0);
            let next_t = t + 6;
            pop.hot[i].next_decision_tick = next_t as u32;
            out.reschedules.push((next_t, id));
            continue;
        }

        // Stack-allocated scan of nearby peers within sensory radius <= 8 tiles (zero Vec heap alloc!)
        let mut nearby_peers = [(0usize, 0u16); 16];
        let mut nearby_len = 0usize;
        let mut touch_peers = [(0usize, 0u16); 8];
        let mut touch_len = 0usize;
        for j in 0..pop.hot.len() {
            if j == i || !pop.hot[j].alive {
                continue;
            }
            let d = pop.hot[i].x.abs_diff(pop.hot[j].x) + pop.hot[i].y.abs_diff(pop.hot[j].y);
            if d <= 8 && nearby_len < 16 {
                nearby_peers[nearby_len] = (j, d);
                nearby_len += 1;
            }
            if d <= 1 && touch_len < 8 {
                touch_peers[touch_len] = (j, d);
                touch_len += 1;
            }
        }

        // Proximity contagion (`d <= 2`, non-ablated pathogens)
        if !ab.ablate_pathogens && pop.hot[i].pathogen_load > 0.15 {
            for &(pj, d) in &nearby_peers[..nearby_len] {
                if d <= 2 && rng.gen_bool(pop.hot[i].pathogen_load * 0.15) {
                    let p_shield = (1.0 - 0.7 * pop.hot[pj].immune_response).clamp(0.2, 1.0);
                    pop.hot[pj].pathogen_load = (pop.hot[pj].pathogen_load + 0.18 * p_shield).min(1.0);
                }
            }
        }

        // Affiliation polarity spans [-1.0 solitary/territorial .. 0.0 neutral .. +1.0 contact-seeking]
        let aff_pol = genome.affiliation_polarity();
        if !ab.ablate_affiliation {
            if aff_pol > 0.0 {
                // Contact-seeking phenotypes accumulate isolation stress when alone
                if nearby_len == 0 {
                    pop.hot[i].affiliation_stress = (pop.hot[i].affiliation_stress + 0.08 * aff_pol * dt_days).min(1.0);
                } else {
                    pop.hot[i].affiliation_stress = (pop.hot[i].affiliation_stress - 0.12 * dt_days).max(0.0);
                }
            } else if aff_pol < 0.0 {
                // Solitary/territorial phenotypes accumulate CROWDING stress when peers encroach!
                if nearby_len >= 2 {
                    pop.hot[i].affiliation_stress =
                        (pop.hot[i].affiliation_stress + 0.12 * (-aff_pol) * dt_days).min(1.0);
                } else {
                    pop.hot[i].affiliation_stress = (pop.hot[i].affiliation_stress - 0.15 * dt_days).max(0.0);
                }
            } else {
                pop.hot[i].affiliation_stress = 0.0;
            }
        } else {
            pop.hot[i].affiliation_stress = 0.0;
        }

        // Nearby weathered PhysicalMark, local assembly, local fauna, and ambient EM pulse sensing
        let nearby_mark = ca.as_deref().and_then(|c| {
            c.marks
                .iter()
                .find(|m| m.x.abs_diff(pop.hot[i].x) <= 4 && m.y.abs_diff(pop.hot[i].y) <= 4)
                .map(|m| m.motif_bits)
        });
        let agent_x_m = (pop.hot[i].x as f32) * tile_meters;
        let agent_y_m = (pop.hot[i].y as f32) * tile_meters;
        let local_asm = chunk_assemblies.iter().find(|&&(_, ax, ay, _, _, _, _)| {
            let dx = ax - agent_x_m;
            let dy = ay - agent_y_m;
            dx * dx + dy * dy <= ASSEMBLY_REACH_M * ASSEMBLY_REACH_M
        }).copied();
        let nearby_fauna_idx = pop.fauna.iter().position(|f| {
            f.count > 1 && f.x.abs_diff(pop.hot[i].x) <= 3 && f.y.abs_diff(pop.hot[i].y) <= 3
        });
        let nearby_em = em_pulses.iter().any(|p| {
            let dx = p.origin_x_m - agent_x_m;
            let dy = p.origin_y_m - agent_y_m;
            dx * dx + dy * dy <= 2500.0 && p.amplitude > 0.2
        });

        let held_class = classify_held_matter(&pop.held_matter[i]);
        let pre_ctx = quantize_context(
            pop.hot[i].energy_kcal / cap_kcal.max(1.0),
            pop.hot[i].hydration,
            tile_temp_c - pref_c,
            pop.hot[i].pain,
            pop.hot[i].fatigue,
            tile_flora,
            nearby_len as u8,
            held_class,
            tile_temp_c,
            nearby_mark.is_some(),
            tile_water,
            local_asm.is_some(),
            nearby_fauna_idx.is_some(),
            light_level,
            tile_scent_i > 0.08,
            nearby_em,
            posture,
        );
        let ext_pre_ctx = quantize_external_scene(
            tile_flora,
            tile_water,
            held_class,
            tile_temp_c,
            nearby_mark.is_some(),
            local_asm.is_some(),
            nearby_fauna_idx.is_some(),
            posture,
        );

        // Quantized 8-channel sensory vector for `GrammarExpr` (`eval_expr_pred`)
        let sensors: [u8; 8] = [
            clamp_finite((pop.hot[i].energy_kcal / cap_kcal.max(1.0)) * 7.0, 0.0, 7.0) as u8,
            clamp_finite(pop.hot[i].hydration * 7.0, 0.0, 7.0) as u8,
            clamp_finite(tile_flora / 400.0, 0.0, 7.0) as u8,
            (nearby_len.min(7)) as u8,
            held_class,
            clamp_finite(tile_temp_c / 80.0, 0.0, 7.0) as u8,
            (local_asm.is_some() as u8) | ((nearby_fauna_idx.is_some() as u8) << 1) | ((nearby_em as u8) << 2),
            (nearby_mark.is_some() as u8) | (((tile_scent_i > 0.08) as u8) << 1),
        ];

        // Compute genuine Turner et al. (1987) Meta-Contrast Ratio across observable peers
        let mut mcr_boost = 0.0_f32;
        if nearby_len >= 2 {
            let mut peer_surfs = [ObservableSurface(0); 16];
            for k in 0..nearby_len {
                peer_surfs[k] = pop.hot[nearby_peers[k].0].surface;
            }
            let mcr = meta_contrast_salience(pop.hot[i].surface, &peer_surfs[..nearby_len]);
            mcr_boost = ((mcr[0] + mcr[1] + mcr[2] + mcr[3]) * 0.05).min(0.4);
        }

        // Decode any nearby weathered `PhysicalMark` through listener's own `Lexicon` + `GrammarExpr`!
        let mut grammar_motor_hint: Option<(MotorPrim, u8)> = None;
        if !ab.ablate_grammar && !ab.ablate_signals {
            if let Some(motif) = nearby_mark {
                if let Some(ex_idx) = decode_symbol(&pop.cold[i].lexicon, motif, ab.ablate_signals, ab.ablate_grammar) {
                    if eval_expr_pred(&pop.cold[i].grammar, ex_idx, &sensors, 0) {
                        if let Some((mp, mp_param)) = extract_expr_motor(&pop.cold[i].grammar, ex_idx, 0) {
                            grammar_motor_hint = Some((MotorPrim::from_u8(mp), mp_param));
                        }
                    }
                }
            }
        }

        // Compute baseline homeostatic + optional collective valence utility
        let self_homeo_before = (pop.hot[i].energy_kcal / cap_kcal.max(1.0))
            + pop.hot[i].hydration
            + pop.hot[i].tissue_integrity
            - pop.hot[i].pain
            - 0.35 * pop.hot[i].fatigue
            - 0.45 * pop.hot[i].affiliation_stress;
        let peer_distress_before = if genome.collective_valence_weight() > 0.01 && nearby_len > 0 {
            let distressed = nearby_peers[..nearby_len]
                .iter()
                .filter(|&&(pj, _)| (pop.hot[pj].surface.posture_u16() & 0b0110) != 0)
                .count();
            -(distressed as f32) * genome.collective_valence_weight()
        } else {
            0.0
        };
        let homeo_before = self_homeo_before + peer_distress_before;

        // --- LIVE EVOMIND DELIBERATION (Single-pass ForwardModel + Multi-Step TypedOption + Curiosity + Empowerment + TomModel) ---
        let (emp, ctx_preds) = query_context_model(
            &pop.cold[i].forward_model,
            pop.cold[i].forward_high_water,
            pre_ctx,
            ab.ablate_empowerment,
        );
        let cur_drive = if ab.ablate_curiosity {
            0.0
        } else {
            genome.curiosity_weight() * (1.0 - 0.55 * genome.neophobia_habituation())
                + pop.cold[i].recent_cp_ema * 0.45
        };

        // 1. Continue an active multi-step `TypedOption` if initiated and not yet terminated
        let mut chosen_opt_slot: Option<usize> = None;
        let mut chosen_step: Option<OptionStep> = None;
        let active_opt = pop.hot[i].active_option as usize;
        if active_opt < OPTION_CAPACITY && pop.cold[i].options[active_opt].occupied {
            let opt = pop.cold[i].options[active_opt];
            let terminated = opt.term_mask != 0 && (pre_ctx & opt.term_mask) == opt.term_mask;
            if !terminated && !crisis {
                if let Some(step) = opt.next_motor(pop.hot[i].option_cursor as usize) {
                    let cond_ok = step.cond_expr_idx == u16::MAX
                        || ab.ablate_grammar
                        || eval_expr_pred(&pop.cold[i].grammar, step.cond_expr_idx, &sensors, 0);
                    if cond_ok {
                        chosen_opt_slot = Some(active_opt);
                        chosen_step = Some(step);
                        pop.hot[i].option_cursor = pop.hot[i].option_cursor.saturating_add(1);
                    } else {
                        pop.hot[i].active_option = u16::MAX;
                        pop.hot[i].option_cursor = 0;
                    }
                } else {
                    pop.hot[i].active_option = u16::MAX;
                    pop.hot[i].option_cursor = 0;
                }
            } else {
                pop.hot[i].active_option = u16::MAX;
                pop.hot[i].option_cursor = 0;
            }
        }

        // 2. If no active multi-step option step, score candidate `TypedOption`s + all 16 `MotorPrim`s
        let chosen_prim;
        let mut chosen_param = 0u8;
        let mut foraging_move = false;

        if let Some(step) = chosen_step {
            chosen_prim = step.prim;
            chosen_param = step.param;
        } else {
            // Check acute physiological survival needs first (pure biological homeostasis, not social script!)
            let holding_edible = held_class == 1;
            let cur_eff_e = base_t.elevation_m + ca.as_deref().map(|c| c.tiles[li].elevation_delta_m).unwrap_or(0.0);
            let cur_wall = ca.as_deref().map(|c| c.tiles[li].solid_wall_height).unwrap_or(0.0);
            let safe_to_dismount = tile_passable_for(genome.locomotion_mode(), cur_eff_e, tile_water, cur_wall)
                && (pop.hot[i].z - cur_eff_e).abs() <= 2.5;
            if pop.hot[i].hydration < 0.34 {
                if tile_water > 0.03 || base_t.surface_moisture > 0.22 || tile_flora > 60.0 {
                    chosen_prim = MotorPrim::Ingest;
                } else if pop.hot[i].mounted_assembly.is_some() && safe_to_dismount {
                    // Step off a stationary/heavy assembly when thirsty (only when current tile is physically safe!)
                    chosen_prim = MotorPrim::Dismount;
                } else {
                    chosen_prim = MotorPrim::Move;
                    foraging_move = true;
                }
            } else if pop.hot[i].energy_kcal < cap_kcal * 0.55 {
                if tile_flora > 40.0 || holding_edible {
                    chosen_prim = MotorPrim::Ingest;
                } else if pop.hot[i].mounted_assembly.is_some() && safe_to_dismount {
                    // Step off a stationary/heavy assembly to forage nearby flora (only when current tile is physically safe!)
                    chosen_prim = MotorPrim::Dismount;
                } else {
                    chosen_prim = MotorPrim::Move;
                    foraging_move = true;
                }
            } else if pop.hot[i].fatigue > 0.85 {
                chosen_prim = MotorPrim::Rest;
            } else {
                // Open-ended value scoring across learned `TypedOption`s & all 16 `MotorPrim`s!
                let mut best_score = f32::NEG_INFINITY;
                let mut best_prim = MotorPrim::Move;
                let mut best_param = rng.gen_range_u32(8) as u8;
                let mut best_opt: Option<usize> = None;

                // Evaluate matching `TypedOption`s (initiation mask + mean reward + grammar condition)
                for (oi, opt) in pop.cold[i].options.iter().enumerate() {
                    if !opt.occupied {
                        continue;
                    }
                    let init_match = opt.init_mask == 0 || (pre_ctx & opt.init_mask) != 0;
                    if !init_match {
                        continue;
                    }
                    let Some(s0) = opt.next_motor(0) else {
                        continue;
                    };
                    if s0.cond_expr_idx != u16::MAX
                        && !ab.ablate_grammar
                        && !eval_expr_pred(&pop.cold[i].grammar, s0.cond_expr_idx, &sensors, 0)
                    {
                        continue;
                    }
                    let mut sc = opt.mean_reward
                        + 0.09 * (opt.distinct_prim_count().saturating_sub(1) as f32).min(3.0);
                    if let Some((ehd, cp, next_ctx)) = ctx_preds[(s0.prim as usize) % 16] {
                        sc += ehd + cur_drive * cp;
                        if !ab.ablate_empowerment {
                            let succ_emp = estimate_empowerment(
                                &pop.cold[i].forward_model,
                                pop.cold[i].forward_high_water,
                                next_ctx,
                                false,
                            );
                            sc += 0.22 * succ_emp;
                        }
                    }
                    sc += (rng.next_f32() - 0.5) * (0.25 + cur_drive * 0.35 + emp * 0.12);
                    if sc > best_score {
                        best_score = sc;
                        best_prim = s0.prim;
                        best_param = s0.param;
                        best_opt = Some(oi);
                    }
                }

                // Evaluate all 16 physical `MotorPrim`s using ForwardModel, Empowerment, Curiosity,
                // Grammar hints, TomModel valence/fear/attachment, and biological drives
                let has_touch_peer = touch_len > 0;
                let mut best_peer_valence = 0.0_f32;
                let mut max_peer_fear = 0.0_f32;
                let mut best_peer_attach = 0.0_f32;
                if !ab.ablate_tom && nearby_len > 0 {
                    for &(pj, _) in &nearby_peers[..nearby_len] {
                        let pid = pop.hot[pj].id;
                        for tm in &pop.cold[i].tom_models {
                            if !tm.occupied {
                                break;
                            }
                            if tm.agent == Some(pid) {
                                best_peer_valence = best_peer_valence.max(tm.valence_ema);
                                max_peer_fear = max_peer_fear.max(tm.fear);
                                best_peer_attach = best_peer_attach.max(tm.attachment);
                                break;
                            }
                        }
                    }
                }
                let has_touch_distressed_juv = touch_peers[..touch_len].iter().any(|&(pj, _)| {
                    let p_bits = pop.hot[pj].surface.posture_u16();
                    (p_bits & 0b0011) == 0b0011 // visible juvenile + visible emaciation/distress (non-telepathic!)
                });
                let has_touch_repro_peer = touch_peers[..touch_len].iter().any(|&(pj, _)| {
                    (pop.hot[pj].surface.posture_u16() & 0b1000) != 0
                });
                let has_visible_repro_peer = repro_ready
                    && genome.repro_mode() != ReproMode::AsexualFission
                    && !has_touch_repro_peer
                    && nearby_peers[..nearby_len].iter().any(|&(pj, d)| {
                        d > 1 && (pop.hot[pj].surface.posture_u16() & 0b1000) != 0
                    });

                for p_u8 in 0..16u8 {
                    let prim = MotorPrim::from_u8(p_u8);
                    // Skip physically impossible primitives in current context
                    match prim {
                        MotorPrim::Release | MotorPrim::Bind if pop.held_matter[i].is_none() => continue,
                        MotorPrim::Unbind | MotorPrim::Mount if local_asm.is_none() => continue,
                        MotorPrim::Dismount if pop.hot[i].mounted_assembly.is_none() => continue,
                        MotorPrim::EmitSignal if ab.ablate_signals || nearby_len == 0 => continue,
                        MotorPrim::SocialContact if !has_touch_peer || ab.ablate_affiliation => continue,
                        MotorPrim::ProvisionDependent if !has_touch_distressed_juv || genome.offspring_investment() < 0.15 => continue,
                        MotorPrim::Mate => {
                            let season_ok = rng.gen_bool(1.0 - genome.fertility_seasonality() * (1.0 - season_repro_signal));
                            let asexual = genome.repro_mode() == ReproMode::AsexualFission;
                            if !repro_ready || !season_ok || (!asexual && !has_touch_repro_peer) {
                                continue;
                            }
                        }
                        _ => {}
                    }

                    let mut sc = 0.0_f32;
                    if let Some((ehd, cp, next_ctx)) = ctx_preds[p_u8 as usize] {
                        sc += ehd * 1.2 + cur_drive * cp * 1.5;
                        // Action-agnostic Klyubin successor-state channel capacity (ZERO hardcoded verb list!)
                        if !ab.ablate_empowerment {
                            let succ_emp = estimate_empowerment(
                                &pop.cold[i].forward_model,
                                pop.cold[i].forward_high_water,
                                next_ctx,
                                false,
                            );
                            sc += 0.28 * succ_emp;
                        }
                    } else {
                        if !ab.ablate_curiosity {
                            // Unexplored action gets mild curiosity bonus proportional to curiosity_weight
                            sc += 0.18 * cur_drive;
                        }
                        if !ab.ablate_empowerment && emp < 1.8 {
                            // Symmetric channel-capacity expansion tie-breaker across ALL 16 primitives
                            sc += 0.14 * (1.8 - emp);
                        }
                    }

                    // Decoded `GrammarExpr` / `PhysicalMark` behavioral guidance (strictly 0 when ablate_grammar!)
                    if let Some((g_prim, _)) = grammar_motor_hint {
                        if g_prim == prim {
                            sc += 0.35;
                        }
                    }

                    // Biological & TomModel-grounded modulations (zero forced pro-sociality for solitary genomes!)
                    match prim {
                        MotorPrim::SocialContact => {
                            if aff_pol > 0.0 {
                                sc += 0.45 * pop.hot[i].affiliation_stress + 0.25 * best_peer_attach + 0.15 * best_peer_valence - 0.6 * max_peer_fear;
                            } else {
                                // Solitary/territorial organisms actively avoid unwanted contact!
                                sc -= 0.55;
                            }
                        }
                        MotorPrim::ProvisionDependent => {
                            sc += 0.55 * genome.offspring_investment() + 0.30 * best_peer_attach + 0.40 * genome.collective_valence_weight();
                        }
                        MotorPrim::Mate => {
                            // Intrinsic biological reproductive drive scaling with surplus energy & time since cooldown
                            // (prevents short-term conception calorie expenditure from inducing learned voluntary sterility!)
                            let e_surplus = ((pop.hot[i].energy_kcal / cap_kcal.max(1.0)) - 0.50).clamp(0.0, 0.5);
                            let wait_yrs = (t.saturating_sub(pop.repro_cooldown_tick[i]) as f32) / (TICKS_PER_YEAR as f32);
                            let repro_drive = 1.15 + (0.60 * wait_yrs).min(1.20) + 0.80 * e_surplus;
                            sc += repro_drive - 0.8 * max_peer_fear + 0.2 * best_peer_valence;
                        }
                        MotorPrim::Move => {
                            // Flee when fearful of nearby peer or when solitary organism is crowded;
                            // approach visible mating-display peer when sexually ready!
                            if max_peer_fear > 0.25 || (aff_pol < 0.0 && pop.hot[i].affiliation_stress > 0.25) {
                                sc += 0.55;
                            }
                            if has_visible_repro_peer && max_peer_fear < 0.25 {
                                sc += 0.75;
                            }
                        }
                        MotorPrim::ApplyForce => {
                            // Territorial/fearful/hungry-near-fauna pressure can drive physical force
                            if nearby_fauna_idx.is_some() && pop.hot[i].energy_kcal < cap_kcal * 0.7 {
                                sc += 0.35;
                            }
                            if aff_pol < -0.2 && has_touch_peer && pop.hot[i].affiliation_stress > 0.25 {
                                sc += 0.30;
                            }
                        }
                        MotorPrim::EmitSignal => {
                            let last_len = (pop.cold[i].recent_trace_len as usize).min(4);
                            let repeated = last_len > 0
                                && pop.cold[i].recent_ext_trace[last_len - 1].1 == MotorPrim::EmitSignal as u8;
                            sc += 0.15 + mcr_boost + 0.15 * best_peer_valence - if repeated { 0.28 } else { 0.0 };
                        }
                        MotorPrim::EmitScent => {
                            let last_len = (pop.cold[i].recent_trace_len as usize).min(4);
                            let repeated = last_len > 0
                                && pop.cold[i].recent_ext_trace[last_len - 1].1 == MotorPrim::EmitScent as u8;
                            sc += 0.14 + if aff_pol < 0.0 { 0.20 } else { 0.05 } - if repeated { 0.28 } else { 0.0 };
                        }
                        MotorPrim::ScratchMark => {
                            let last_len = (pop.cold[i].recent_trace_len as usize).min(4);
                            let repeated = last_len > 0
                                && pop.cold[i].recent_ext_trace[last_len - 1].1 == MotorPrim::ScratchMark as u8;
                            sc += 0.12 + mcr_boost * 0.5 - if repeated { 0.28 } else { 0.0 };
                        }
                        MotorPrim::Rest => {
                            sc += pop.hot[i].fatigue * 0.55 - 0.15;
                        }
                        _ => {}
                    }

                    // Soft stochastic exploration noise
                    let noise = (rng.next_f32() - 0.5) * (0.35 + cur_drive * 0.40);
                    sc += noise;
                    if sc > best_score {
                        best_score = sc;
                        best_prim = prim;
                        best_param = rng.gen_range_u32(8) as u8;
                        best_opt = None;
                    }
                }

                chosen_prim = best_prim;
                chosen_param = best_param;
                if let Some(oi) = best_opt {
                    chosen_opt_slot = Some(oi);
                    if pop.cold[i].options[oi].step_len > 1 {
                        pop.hot[i].active_option = oi as u16;
                        pop.hot[i].option_cursor = 1;
                    }
                }
            }
        }

        // --- EXECUTE PURE PHYSICAL MOTOR PRIMITIVE ---
        let mut migrated = false;
        let mut visible_success_cue = false;
        let mut mated_ok = false;
        let loco = genome.locomotion_mode();

        match chosen_prim {
            MotorPrim::Ingest => {
                if tile_water > 0.03 {
                    if let Some(chunk) = ca.as_deref_mut() {
                        chunk.tiles[li].water_depth_m = (chunk.tiles[li].water_depth_m - 0.005).max(0.0);
                    }
                    pop.hot[i].hydration = (pop.hot[i].hydration + 0.55).min(1.0);
                    visible_success_cue = true;
                } else if base_t.surface_moisture > 0.22 {
                    let dew = (0.20 + 0.38 * base_t.surface_moisture).min(0.48);
                    pop.hot[i].hydration = (pop.hot[i].hydration + dew).min(1.0);
                }
                let mut ate = false;
                if let Some((comp, _, tk)) = pop.held_matter[i] {
                    let p = comp.derive_props(tk);
                    if p.edible_kcal_per_kg > 100.0 && p.toxicity < 0.5 {
                        pop.hot[i].energy_kcal = (pop.hot[i].energy_kcal + p.mass_kg * p.edible_kcal_per_kg).min(cap_kcal);
                        pop.hot[i].hydration = (pop.hot[i].hydration + 0.15).min(1.0);
                        if p.toxicity > 0.15 {
                            pop.hot[i].pain = (pop.hot[i].pain + p.toxicity * 0.4).min(1.0);
                        }
                        pop.held_matter[i] = None;
                        pop.hot[i].held_item = None;
                        ate = true;
                        visible_success_cue = true;
                    }
                }
                if !ate && tile_flora > 40.0 {
                    let take = (cap_kcal * 0.65).min(tile_flora);
                    if let Some(chunk) = ca.as_deref_mut() {
                        chunk.tiles[li].flora_kcal = (chunk.tiles[li].flora_kcal - take).max(0.0);
                    }
                    pop.hot[i].energy_kcal = (pop.hot[i].energy_kcal + take).min(cap_kcal);
                    pop.hot[i].hydration = (pop.hot[i].hydration + 0.22).min(1.0);
                    visible_success_cue = true;
                } else if !ate {
                    // Drain stored/fermented fluid from a reachable hollow vessel assembly!
                    if let Some((aid, _, _, _, _, _, true)) = local_asm {
                        out.assembly_cmds.push(AssemblyCmd::DrainCavity {
                            source: id,
                            assembly_id: aid,
                            dest_chunk: pop.coord,
                            x: pop.hot[i].x,
                            y: pop.hot[i].y,
                        });
                        visible_success_cue = true;
                    }
                }
            }
            MotorPrim::Move => {
                let mut moved = false;
                let seek_water = pop.hot[i].hydration < 0.45;

                // 1. Check episodic memory (`episodes`) for remembered resource sites or hazard avoidance!
                let remembered_goal = if foraging_move {
                    let ci_m = &mut *pop.cold[i];
                    recall_salient_location(
                        &mut ci_m.episodes,
                        ci_m.episode_high_water,
                        t as u32,
                        true,
                    )
                } else {
                    None
                };

                // 1b. Non-telepathic mate-seeking approach toward nearest visible `mating_cue` peer (`d <= 8`)
                if !foraging_move && !seek_water && repro_ready && genome.repro_mode() != ReproMode::AsexualFission {
                    if let Some(&(pj, _)) = nearby_peers[..nearby_len]
                        .iter()
                        .filter(|&&(pj, d)| d > 1 && (pop.hot[pj].surface.posture_u16() & 0b1000) != 0)
                        .min_by_key(|&&(_, d)| d)
                    {
                        let stride = (max_stride as i32).min(6);
                        let dx = (pop.hot[pj].x as i32 - pop.hot[i].x as i32).clamp(-stride, stride);
                        let dy = (pop.hot[pj].y as i32 - pop.hot[i].y as i32).clamp(-stride, stride);
                        let nx = (pop.hot[i].x as i32 + dx).clamp(0, w as i32 - 1) as u16;
                        let ny = (pop.hot[i].y as i32 + dy).clamp(0, h as i32 - 1) as u16;
                        let nb = &grid_base[(ny as usize) * (w as usize) + (nx as usize)];
                        let (eff_e, nw, nwall) = if let Some(chunk) = ca.as_deref().filter(|_| ChunkCoord::from_tile(TilePos { x: nx, y: ny }) == pop.coord) {
                            let nli = ((ny as usize) % CHUNK_DIM) * CHUNK_DIM + ((nx as usize) % CHUNK_DIM);
                            let nt = &chunk.tiles[nli];
                            (nb.elevation_m + nt.elevation_delta_m, nt.water_depth_m, nt.solid_wall_height)
                        } else {
                            (nb.elevation_m, if nb.river_discharge > 25.0 { 0.4 } else { 0.0 }, 0.0)
                        };
                        if tile_passable_for(loco, eff_e, nw, nwall) {
                            pop.hot[i].x = nx;
                            pop.hot[i].y = ny;
                            pop.hot[i].z = eff_e;
                            moved = true;
                        }
                    }
                }

                // 2. If foraging/thirsty, search within local sensory radius <= 6 tiles (24m sight, across chunk edges cleanly!)
                if !moved && (foraging_move || seek_water) {
                    let mut best_tx = pop.hot[i].x as i32;
                    let mut best_ty = pop.hot[i].y as i32;
                    let mut best_score = if seek_water {
                        (tile_water * 5.0 + base_t.surface_moisture).max(0.25)
                    } else {
                        tile_flora.max(120.0)
                    };
                    if let Some(mem_tile) = remembered_goal {
                        let d_mem = mem_tile.x.abs_diff(pop.hot[i].x) + mem_tile.y.abs_diff(pop.hot[i].y);
                        if d_mem > 2 && d_mem <= 48 {
                            pop.cold[i].goal_chunk_x = mem_tile.x / (CHUNK_DIM as u16);
                            pop.cold[i].goal_chunk_y = mem_tile.y / (CHUNK_DIM as u16);
                        }
                    }
                    for sample_idx in 0..16 {
                        let (dx, dy) = match sample_idx {
                            0 => (3, 0),
                            1 => (-3, 0),
                            2 => (0, 3),
                            3 => (0, -3),
                            4 => (5, 5),
                            5 => (-5, 5),
                            6 => (5, -5),
                            7 => (-5, -5),
                            _ => (
                                (rng.gen_range_u32(13) as i32) - 6,
                                (rng.gen_range_u32(13) as i32) - 6,
                            ),
                        };
                        let gx = (pop.hot[i].x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                        let gy = (pop.hot[i].y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                        let rb = &grid_base[gy * (w as usize) + gx];
                        let same_chunk = ChunkCoord::from_tile(TilePos { x: gx as u16, y: gy as u16 }) == pop.coord;
                        let est_f = if rb.elevation_m > 0.0 && rb.elevation_m < 195.0 {
                            (rb.soil_npk * rb.surface_moisture * 4800.0).clamp(0.0, 5500.0)
                        } else {
                            0.0
                        };
                        let (eff_e, nw, nwall, nflora) = if same_chunk {
                            if let Some(chunk) = ca.as_deref() {
                                let rli = (gy % CHUNK_DIM) * CHUNK_DIM + (gx % CHUNK_DIM);
                                let nt = &chunk.tiles[rli];
                                (rb.elevation_m + nt.elevation_delta_m, nt.water_depth_m, nt.solid_wall_height, nt.flora_kcal)
                            } else {
                                (rb.elevation_m, if rb.river_discharge > 25.0 { 0.4 } else { 0.0 }, 0.0, est_f)
                            }
                        } else {
                            (rb.elevation_m, if rb.river_discharge > 25.0 { 0.4 } else { 0.0 }, 0.0, est_f)
                        };
                        if !tile_passable_for(loco, eff_e, nw, nwall) {
                            continue;
                        }
                        let sc = if seek_water {
                            nw * 5.0 + rb.surface_moisture
                        } else {
                            nflora
                        };
                        if sc > best_score {
                            best_score = sc;
                            best_tx = gx as i32;
                            best_ty = gy as i32;
                        }
                    }
                    if best_tx != pop.hot[i].x as i32 || best_ty != pop.hot[i].y as i32 {
                        let stride = (max_stride as i32).min(6);
                        let dx = (best_tx - pop.hot[i].x as i32).clamp(-stride, stride);
                        let dy = (best_ty - pop.hot[i].y as i32).clamp(-stride, stride);
                        let nx = (pop.hot[i].x as i32 + dx).clamp(0, w as i32 - 1) as u16;
                        let ny = (pop.hot[i].y as i32 + dy).clamp(0, h as i32 - 1) as u16;
                        let nb = &grid_base[(ny as usize) * (w as usize) + (nx as usize)];
                        let same_c = ChunkCoord::from_tile(TilePos { x: nx, y: ny }) == pop.coord;
                        let (eff_e, nw, nwall) = if same_c {
                            if let Some(chunk) = ca.as_deref() {
                                let nli = ((ny as usize) % CHUNK_DIM) * CHUNK_DIM + ((nx as usize) % CHUNK_DIM);
                                let nt = &chunk.tiles[nli];
                                (nb.elevation_m + nt.elevation_delta_m, nt.water_depth_m, nt.solid_wall_height)
                            } else {
                                (nb.elevation_m, if nb.river_discharge > 25.0 { 0.4 } else { 0.0 }, 0.0)
                            }
                        } else {
                            (nb.elevation_m, if nb.river_discharge > 25.0 { 0.4 } else { 0.0 }, 0.0)
                        };
                        if tile_passable_for(loco, eff_e, nw, nwall) {
                            pop.hot[i].x = nx;
                            pop.hot[i].y = ny;
                            pop.hot[i].z = eff_e;
                            moved = true;
                        }
                    }
                }

                // 3. Multi-chunk migration or unbiased exploratory locomotion via HPA*
                if !moved {
                    // Pick or continue a multi-chunk target (supports genuine long-range basin migrations!)
                    let mut goal = if pop.cold[i].goal_chunk_x < chunks_x && pop.cold[i].goal_chunk_y < chunks_y {
                        let g = ChunkCoord { cx: pop.cold[i].goal_chunk_x, cy: pop.cold[i].goal_chunk_y };
                        if g == pop.coord {
                            pop.cold[i].goal_chunk_x = u16::MAX;
                            pop.cold[i].goal_chunk_y = u16::MAX;
                            g
                        } else {
                            g
                        }
                    } else {
                        pop.coord
                    };
                    if goal == pop.coord {
                        if rng.gen_bool(0.18) {
                            // Blind local multi-chunk exploration bearing (<= 4 chunks, zero distant terrain omniscience
                            // and zero terrestrial elevation bias; HPA* portals + local locomotion validate passability).
                            let dx_c = (rng.gen_range_u32(9) as i32) - 4;
                            let dy_c = (rng.gen_range_u32(9) as i32) - 4;
                            let gcx = (pop.coord.cx as i32 + dx_c).clamp(0, chunks_x as i32 - 1) as u16;
                            let gcy = (pop.coord.cy as i32 + dy_c).clamp(0, chunks_y as i32 - 1) as u16;
                            if gcx != pop.coord.cx || gcy != pop.coord.cy {
                                goal = ChunkCoord { cx: gcx, cy: gcy };
                                pop.cold[i].goal_chunk_x = gcx;
                                pop.cold[i].goal_chunk_y = gcy;
                            }
                        } else {
                            // Cardinal neighbor (avoids unnecessary diagonal A* calls!)
                            let (dcx, dcy) = match chosen_param % 4 {
                                0 => (1i32, 0i32),
                                1 => (-1, 0),
                                2 => (0, 1),
                                _ => (0, -1),
                            };
                            goal = ChunkCoord {
                                cx: (pop.coord.cx as i32 + dcx).clamp(0, chunks_x as i32 - 1) as u16,
                                cy: (pop.coord.cy as i32 + dcy).clamp(0, chunks_y as i32 - 1) as u16,
                            };
                        }
                    }
                    let next_cc_opt = TLS_ASTAR.with(|cell| {
                        let mut scratch = cell.borrow_mut();
                        portals.next_chunk_step_with_scratch(pop.coord, goal, &mut scratch)
                    });
                    if let Some(next_cc) = next_cc_opt {
                        let tx = next_cc.cx * (CHUNK_DIM as u16) + 4 + (rng.gen_range_u32(24) as u16);
                        let ty = next_cc.cy * (CHUNK_DIM as u16) + 4 + (rng.gen_range_u32(24) as u16);
                        let dx = (tx as i32 - pop.hot[i].x as i32).clamp(-(max_stride as i32), max_stride as i32);
                        let dy = (ty as i32 - pop.hot[i].y as i32).clamp(-(max_stride as i32), max_stride as i32);
                        let nx = (pop.hot[i].x as i32 + dx).clamp(0, w as i32 - 1) as u16;
                        let ny = (pop.hot[i].y as i32 + dy).clamp(0, h as i32 - 1) as u16;
                        let nb = &grid_base[(ny as usize) * (w as usize) + (nx as usize)];
                        let (eff_e, nw, nwall) = if ChunkCoord::from_tile(TilePos { x: nx, y: ny }) == pop.coord {
                            if let Some(chunk) = ca.as_deref() {
                                let nli = ((ny as usize) % CHUNK_DIM) * CHUNK_DIM + ((nx as usize) % CHUNK_DIM);
                                let nt = &chunk.tiles[nli];
                                (nb.elevation_m + nt.elevation_delta_m, nt.water_depth_m, nt.solid_wall_height)
                            } else {
                                (nb.elevation_m, if nb.river_discharge > 25.0 { 0.4 } else { 0.0 }, 0.0)
                            }
                        } else {
                            let water_est = if nb.river_discharge > 25.0 { 0.4 } else { 0.0 };
                            (nb.elevation_m, water_est, 0.0)
                        };
                        // Always validate physical passability of the actual landing tile (never ocean-walk or cliff-teleport!)
                        let passable = tile_passable_for(loco, eff_e, nw, nwall);
                        if passable {
                            pop.hot[i].x = nx;
                            pop.hot[i].y = ny;
                            pop.hot[i].z = eff_e;
                            moved = true;
                        }
                    } else {
                        pop.cold[i].goal_chunk_x = u16::MAX;
                        pop.cold[i].goal_chunk_y = u16::MAX;
                    }
                }
                // 4. Local coastal/ridge obstacle-avoidance fallback: march 1..=step_r tile-by-tile
                //    along each of 8 bearings (stopping at any wall/cliff/ocean barrier so organisms
                //    never tunnel through obstacles!) and pick the highest-forage reachable neighbor.
                if !moved {
                    let mut best_step: Option<(u16, u16, f32, f32)> = None;
                    let step_r = (max_stride as i32).clamp(1, 3);
                    const DIRS8: [(i32, i32); 8] = [
                        (1, 0), (-1, 0), (0, 1), (0, -1),
                        (1, 1), (1, -1), (-1, 1), (-1, -1),
                    ];
                    let rot = (rng.gen_range_u32(8) as usize) & 7;
                    for k in 0..8 {
                        let (ddx, ddy) = DIRS8[(k + rot) & 7];
                        let mut cur_x = pop.hot[i].x as i32;
                        let mut cur_y = pop.hot[i].y as i32;
                        for _s in 1..=step_r {
                            let nx_i = (cur_x + ddx).clamp(0, w as i32 - 1);
                            let ny_i = (cur_y + ddy).clamp(0, h as i32 - 1);
                            if nx_i == cur_x && ny_i == cur_y {
                                break;
                            }
                            let nx = nx_i as u16;
                            let ny = ny_i as u16;
                            let nb = &grid_base[(ny as usize) * (w as usize) + (nx as usize)];
                            let est_f = if nb.elevation_m > 0.0 && nb.elevation_m < 195.0 {
                                (nb.soil_npk * nb.surface_moisture * 4800.0).clamp(0.0, 5500.0)
                            } else {
                                0.0
                            };
                            let (eff_e, nw, nwall, nflora) = if ChunkCoord::from_tile(TilePos { x: nx, y: ny }) == pop.coord {
                                if let Some(chunk) = ca.as_deref() {
                                    let nli = ((ny as usize) % CHUNK_DIM) * CHUNK_DIM + ((nx as usize) % CHUNK_DIM);
                                    let nt = &chunk.tiles[nli];
                                    (nb.elevation_m + nt.elevation_delta_m, nt.water_depth_m, nt.solid_wall_height, nt.flora_kcal)
                                } else {
                                    (nb.elevation_m, if nb.river_discharge > 25.0 { 0.4 } else { 0.0 }, 0.0, est_f)
                                }
                            } else {
                                (nb.elevation_m, if nb.river_discharge > 25.0 { 0.4 } else { 0.0 }, 0.0, est_f)
                            };
                            if !tile_passable_for(loco, eff_e, nw, nwall) {
                                break;
                            }
                            cur_x = nx_i;
                            cur_y = ny_i;
                            let sc = if seek_water { nw * 5000.0 + nb.surface_moisture * 1000.0 + nflora * 0.2 } else { nflora };
                            if best_step.map(|b| sc > b.3).unwrap_or(true) {
                                best_step = Some((nx, ny, eff_e, sc));
                            }
                        }
                    }
                    if let Some((nx, ny, eff_e, _)) = best_step {
                        pop.hot[i].x = nx;
                        pop.hot[i].y = ny;
                        pop.hot[i].z = eff_e;
                        moved = true;
                        pop.cold[i].goal_chunk_x = u16::MAX;
                        pop.cold[i].goal_chunk_y = u16::MAX;
                    }
                }
                if moved {
                    out.compactions.push((TilePos { x: pop.hot[i].x, y: pop.hot[i].y }, 0.04));
                    // Roads / compacted trails genuinely reduce locomotion fatigue!
                    let rough_cost = 0.02 + 0.04 * tile_rough;
                    pop.hot[i].fatigue = (pop.hot[i].fatigue + rough_cost).min(1.0);
                    // Mounted propulsion: moving while mounted pushes the riding assembly along heading!
                    if let Some(aid) = pop.hot[i].mounted_assembly {
                        let heading = atan2f(
                            (pop.hot[i].y as f32 * tile_meters) - agent_y_m,
                            (pop.hot[i].x as f32 * tile_meters) - agent_x_m,
                        );
                        out.assembly_cmds.push(AssemblyCmd::ApplyImpulse {
                            source: id,
                            assembly_id: aid,
                            torque: 6.0 * genome.muscle_strength(),
                            thrust: 35.0 * genome.muscle_strength(),
                            heading_rad: heading,
                        });
                    }
                }
            }
            MotorPrim::Grasp => {
                if pop.held_matter[i].is_none() {
                    if let Some(gi_idx) = pop.ground_items.iter().position(|it| {
                        it.x.abs_diff(pop.hot[i].x) <= 2 && it.y.abs_diff(pop.hot[i].y) <= 2
                    }) {
                        let it = pop.ground_items.swap_remove(gi_idx);
                        pop.hot[i].held_item = Some(it.id);
                        pop.held_matter[i] = Some((it.comp, it.geom, it.temp_k));
                        visible_success_cue = true;
                    } else if tile_flora > 180.0 {
                        // Mass-conserving harvest: deduct biomass calories from tile flora!
                        if let Some(chunk) = ca.as_deref_mut() {
                            chunk.tiles[li].flora_kcal = (chunk.tiles[li].flora_kcal - 160.0).max(0.0);
                        }
                        let comp = MatterComp::from_pairs(
                            &[(Element::C, 220.0), (Element::H, 30.0), (Element::O, 250.0)],
                            0.05,
                            0.72,
                            BondPhase::MolecularOrg,
                        );
                        let tk = tile_temp_c + 273.15;
                        let geom = PhysicalGeometry {
                            anisotropic_tensile: 0.55,
                            ..PhysicalGeometry::from_matter(&comp, tk)
                        };
                        let iid = ItemId::new(item_id_cursor, 1);
                        item_id_cursor = item_id_cursor.wrapping_add(1);
                        out.items_minted += 1;
                        pop.hot[i].held_item = Some(iid);
                        pop.held_matter[i] = Some((comp, geom, tk));
                    } else {
                        // Surface mineral pickup physically excavates 0.10 m from tile strata (bounded mass, no infinite free rock!)
                        let cur_delta = ca.as_deref().map(|c| c.tiles[li].elevation_delta_m).unwrap_or(0.0);
                        if cur_delta > -15.95 {
                            if let Some(chunk) = ca.as_deref_mut() {
                                chunk.tiles[li].elevation_delta_m = (chunk.tiles[li].elevation_delta_m - 0.10).max(-16.0);
                            }
                            let depth_idx = (((-cur_delta) / 2.0) as usize).min(7);
                            let comp = stratum_to_matter_comp(base_t.strata_layers[depth_idx], 500.0);
                            let tk = tile_temp_c + 273.15;
                            let geom = PhysicalGeometry::from_matter(&comp, tk);
                            let iid = ItemId::new(item_id_cursor, 1);
                            item_id_cursor = item_id_cursor.wrapping_add(1);
                            out.items_minted += 1;
                            pop.hot[i].held_item = Some(iid);
                            pop.held_matter[i] = Some((comp, geom, tk));
                        }
                    }
                }
            }
            MotorPrim::Release => {
                if let Some((comp, geom, tk)) = pop.held_matter[i].take() {
                    let iid = pop.hot[i].held_item.take().unwrap_or(ItemId::new(item_id_cursor, 1));
                    push_ground_item(
                        &mut pop.ground_items,
                        WorldItem { id: iid, x: pop.hot[i].x, y: pop.hot[i].y, comp, geom, temp_k: tk, age_ticks: 0 },
                    );
                }
            }
            MotorPrim::ApplyForce => {
                out.force_impulses += 1;
                let impulse = 45.0 * genome.muscle_strength();
                let held_hardness = pop.held_matter[i]
                    .map(|(c, _, tk)| c.derive_props(tk).hardness)
                    .unwrap_or(0.8); // Realistic bare-limb hardness (not Mohs 4.35!)
                let held_sharp_mult = pop.held_matter[i]
                    .map(|(_, g, _)| (0.05 / g.edge_radius_m.max(0.002)).clamp(1.0, 2.5))
                    .unwrap_or(1.0);
                // Derive kinematic contact parameters deterministically from `chosen_param`
                let tang = ((chosen_param & 0x03) as f32) * 0.28;
                let area = 0.0005 + (((chosen_param >> 2) & 0x03) as f32) * 0.0012;

                // Target selection driven by physical proximity & param (never global telekinesis!):
                // (a) Fauna harvesting (predation/hunting)
                if let Some(fi) = nearby_fauna_idx.filter(|_| chosen_param % 4 == 0) {
                    let hit_prob = (0.30 * genome.muscle_strength() * held_sharp_mult * (1.0 - 0.5 * pop.fauna[fi].flight_response)).clamp(0.05, 0.85);
                    if rng.gen_bool(hit_prob) {
                        if let Some((_kcal, meat_comp)) = pop.fauna[fi].harvest_one() {
                            let tk = tile_temp_c + 273.15;
                            let geom = PhysicalGeometry::from_matter(&meat_comp, tk);
                            let iid = ItemId::new(item_id_cursor, 1);
                            item_id_cursor = item_id_cursor.wrapping_add(1);
                            out.items_minted += 1;
                            push_ground_item(
                                &mut pop.ground_items,
                                WorldItem { id: iid, x: pop.hot[i].x, y: pop.hot[i].y, comp: meat_comp, geom, temp_k: tk, age_ticks: 0 },
                            );
                            visible_success_cue = true;
                        }
                    }
                // (b) Physical strike against touching peer (`d <= 1`) driven by actual territorial/hostile stress (not accidental craft friendly-fire!)
                } else if touch_len > 0 && {
                    let pj_id = pop.hot[touch_peers[0].0].id;
                    let hostile_tom = !ab.ablate_tom
                        && pop.cold[i]
                            .tom_models
                            .iter()
                            .any(|m| m.occupied && m.agent == Some(pj_id) && (m.fear > 0.30 || m.valence_ema < -0.20));
                    (aff_pol < -0.2 && pop.hot[i].affiliation_stress > 0.25) || (chosen_param == 7 && hostile_tom)
                } {
                    let pj = touch_peers[0].0;
                    let dmg = (0.04 * genome.muscle_strength() * (held_hardness * 0.35).max(0.5)).clamp(0.02, 0.14);
                    pop.hot[pj].tissue_integrity = (pop.hot[pj].tissue_integrity - dmg).max(0.0);
                    pop.hot[pj].pain = (pop.hot[pj].pain + dmg * 1.4).min(1.0);
                    if !ab.ablate_tom {
                        // Victim learns genuine FEAR and negative valence toward attacker!
                        record_social_outcome(&mut pop.cold[pj].tom_models, id, -0.35, -0.15, 0.40, 0.15, -0.2, 0.05, t as u32);
                        let pid = pop.hot[pj].id;
                        record_social_outcome(&mut pop.cold[i].tom_models, pid, -0.10, 0.0, 0.05, 0.05, 0.0, 0.05, t as u32);
                    }
                // (c) Physical excavation (WORKS EVEN BETTER when holding a hard/sharp tool!)
                } else if chosen_param % 4 == 1 {
                    out.excavations += 1;
                    let dig_depth = (0.25 * genome.muscle_strength() * (0.6 + 0.15 * held_hardness) * held_sharp_mult).clamp(0.15, 1.5);
                    out.excavations_pos.push((TilePos { x: pop.hot[i].x, y: pop.hot[i].y }, dig_depth));
                // (d) Push/spin a strictly LOCAL assembly within reach (`<= 8.5 m`) — ZERO telekinesis!
                } else if let Some((aid, _, _, _, _, _, _)) = local_asm.filter(|_| chosen_param % 4 == 2) {
                    let heading = ((chosen_param as f32) / 8.0) * std::f32::consts::TAU;
                    out.assembly_cmds.push(AssemblyCmd::ApplyImpulse {
                        source: id,
                        assembly_id: aid,
                        torque: 8.0 * genome.muscle_strength(),
                        thrust: 25.0 * genome.muscle_strength(),
                        heading_rad: heading,
                    });
                // (e) Shape held matter, generate flint/friction sparks, & trigger thermal/electrolytic reactions!
                } else if let Some((ref mut comp, ref mut geom, ref mut tk)) = pop.held_matter[i] {
                    // Use nearby ground stone hardness as anvil/hammer if present, else bare-limb hardness
                    let anvil_h = pop.ground_items.iter()
                        .find(|g| g.x.abs_diff(pop.hot[i].x) <= 2 && g.y.abs_diff(pop.hot[i].y) <= 2)
                        .map(|g| g.comp.derive_props(g.temp_k).hardness)
                        .unwrap_or(0.8);
                    let def = apply_kinematic_force(comp, geom, anvil_h, impulse, area, tang, *tk);
                    if def.heat_generated_j > 0.0 {
                        let p = comp.derive_props(*tk);
                        let cap = (p.mass_kg * p.specific_heat_j_kgk).max(10.0);
                        *tk = clamp_finite(*tk + def.heat_generated_j / cap, 50.0, 2000.0);
                    }
                    // Strictly conserve brittle fracture chips as loose ground items!
                    if let Some(chip) = def.chipped_matter {
                        let cgeom = PhysicalGeometry::from_matter(&chip, *tk);
                        let iid = ItemId::new(item_id_cursor, 1);
                        item_id_cursor = item_id_cursor.wrapping_add(1);
                        out.items_minted += 1;
                        push_ground_item(
                            &mut pop.ground_items,
                            WorldItem { id: iid, x: pop.hot[i].x, y: pop.hot[i].y, comp: chip, geom: cgeom, temp_k: *tk, age_ticks: 0 },
                        );
                    }
                    // Pass nearby energized assembly EMF voltage & local forced-draft `air_flow` into reaction!
                    let applied_v = local_asm.map(|(_, _, _, emf, _, _, _)| emf).unwrap_or(0.0);
                    let oxygen_g = 25.0 + 40.0 * tile_air_flow;
                    if let Some(gi) = pop.ground_items.iter_mut().find(|g| {
                        g.x.abs_diff(pop.hot[i].x) <= 2 && g.y.abs_diff(pop.hot[i].y) <= 2
                    }) {
                        let rx_temp = (*tk).max(gi.temp_k).max(def.spark_temp_k).max(tile_temp_c + 273.15);
                        let rx = react_matter_pair(comp, &mut gi.comp, rx_temp, applied_v, oxygen_g, 12.0);
                        if rx.net_heat_j.abs() > 10.0 {
                            // First-Law partition: 75% heats reacting matter pair, 25% radiates to ambient CA tile
                            let pa = comp.derive_props(*tk);
                            let pb = gi.comp.derive_props(gi.temp_k);
                            let cap_pair = (pa.mass_kg * pa.specific_heat_j_kgk + pb.mass_kg * pb.specific_heat_j_kgk).max(20.0);
                            let dt_k = clamp_finite((0.75 * rx.net_heat_j) / cap_pair, -400.0, 900.0);
                            *tk = clamp_finite(*tk + dt_k, 50.0, 2200.0);
                            gi.temp_k = clamp_finite(gi.temp_k + dt_k, 50.0, 2200.0);
                            if let Some(chunk) = ca.as_deref_mut() {
                                let tile_dt = clamp_finite((0.25 * rx.net_heat_j) / 200_000.0, -50.0, 400.0);
                                chunk.tiles[li].temperature_c = clamp_finite(chunk.tiles[li].temperature_c + tile_dt, -60.0, 1800.0);
                                chunk.dirty_ticks_remaining = chunk.dirty_ticks_remaining.max(16);
                            }
                            visible_success_cue = true;
                        }
                    }
                    if (*tk - 273.15) > out.max_temp_c {
                        out.max_temp_c = *tk - 273.15;
                        out.max_temp_pos = (pop.hot[i].x, pop.hot[i].y);
                    }
                } else {
                    out.excavations += 1;
                    out.excavations_pos.push((TilePos { x: pop.hot[i].x, y: pop.hot[i].y }, 0.25 * genome.muscle_strength()));
                }
                pop.hot[i].energy_kcal = (pop.hot[i].energy_kcal - 16.0).max(0.0);
            }
            MotorPrim::ScratchMark => {
                // Stable motif tied to agent's own sensory/surface state (no tick scramble!)
                let motif = (pop.hot[i].surface.0 & 0xFFFF_FFFF) ^ ((chosen_param as u64) << 32) ^ (genome.scent_signature() & 0xFFFF);
                // Weathering depends on SUBSTRATE hardness (ground strata), not held stylus hardness!
                let sub_comp = stratum_to_matter_comp(base_t.strata_layers[0], 1000.0);
                let sub_h = sub_comp.derive_props(tile_temp_c + 273.15).hardness;
                out.new_marks.push(PhysicalMark::create(pop.hot[i].x, pop.hot[i].y, motif, sub_h));
                out.marks_scratched += 1;
                if !ab.ablate_grammar && !ab.ablate_signals {
                    let act = intern_expr(
                        &mut pop.cold[i].grammar,
                        ExprNode::MotorAtom { prim: chosen_param % 16, param: chosen_param },
                    );
                    let pred = intern_expr(
                        &mut pop.cold[i].grammar,
                        ExprNode::SensorPred { field: chosen_param % 8, threshold_bin: sensors[(chosen_param % 8) as usize].saturating_sub(1), greater_than: true },
                    );
                    let rule = intern_expr(&mut pop.cold[i].grammar, ExprNode::Cause { cause: pred, effect: act });
                    bind_lexicon_symbol(&mut pop.cold[i].lexicon, motif, rule, 0.55, t as u32);
                }
            }
            MotorPrim::Bind => {
                if let Some((comp_a, geom_a, tk_a)) = pop.held_matter[i].take() {
                    let joint = match chosen_param % 6 {
                        0 => JointKind::Rigid,
                        1 => JointKind::AxleHinge,
                        2 => JointKind::FlexibleTether,
                        3 => JointKind::SealedCavity,
                        4 => JointKind::ConductiveTouch,
                        _ => JointKind::CompliantGap,
                    };
                    // Multi-node assembly construction: attach held node to nearby existing assembly (up to 64 nodes!)
                    if let Some((aid, _, _, _, n_len, has_hollow, _)) = local_asm {
                        if has_hollow && (comp_a.bond == BondPhase::IonicBrine || comp_a.bond == BondPhase::MolecularOrg) && chosen_param % 2 == 0 {
                            pop.hot[i].held_item = None;
                            out.assembly_cmds.push(AssemblyCmd::FillCavity { source: id, assembly_id: aid, fluid: comp_a });
                            visible_success_cue = true;
                        } else if n_len < 64 {
                            pop.hot[i].held_item = None;
                            out.assembly_cmds.push(AssemblyCmd::AttachNode {
                                source: id,
                                assembly_id: aid,
                                node: AssemblyNode { comp: comp_a, geom: geom_a, temp_k: tk_a, ..Default::default() },
                                joint,
                            });
                            visible_success_cue = true;
                        } else {
                            pop.held_matter[i] = Some((comp_a, geom_a, tk_a));
                        }
                    } else if let Some(gi_idx) = pop.ground_items.iter().position(|g| {
                        g.x.abs_diff(pop.hot[i].x) <= 2 && g.y.abs_diff(pop.hot[i].y) <= 2
                    }) {
                        let gi = pop.ground_items.swap_remove(gi_idx);
                        pop.hot[i].held_item = None;
                        out.assembly_cmds.push(AssemblyCmd::Create {
                            source: id,
                            x_m: (pop.hot[i].x as f32) * tile_meters,
                            y_m: (pop.hot[i].y as f32) * tile_meters,
                            z_m: pop.hot[i].z,
                            node_a: AssemblyNode { comp: comp_a, geom: geom_a, temp_k: tk_a, ..Default::default() },
                            node_b: AssemblyNode { comp: gi.comp, geom: gi.geom, temp_k: gi.temp_k, ..Default::default() },
                            joint,
                        });
                        visible_success_cue = true;
                    } else {
                        pop.held_matter[i] = Some((comp_a, geom_a, tk_a));
                    }
                }
            }
            MotorPrim::Unbind => {
                if let Some((aid, _, _, _, _, _, _)) = local_asm {
                    out.assembly_cmds.push(AssemblyCmd::UnbindNode {
                        source: id,
                        assembly_id: aid,
                        dest_chunk: pop.coord,
                        x: pop.hot[i].x,
                        y: pop.hot[i].y,
                    });
                }
            }
            MotorPrim::Mount => {
                if let Some((aid, _, _, _, _, _, _)) = local_asm {
                    pop.hot[i].mounted_assembly = Some(aid);
                }
            }
            MotorPrim::Dismount => {
                pop.hot[i].mounted_assembly = None;
            }
            MotorPrim::EmitSignal => {
                // Strictly sealed under `--ablate-signals`: ZERO sender grammar/lexicon mutation when ablated!
                let chan = genome.preferred_signal_channel();
                // Modality-differentiated physical propagation range:
                // Tactile strictly requires touch (d <= 1); VisualDisplay attenuates in darkness (d <= 2 if dim).
                let target_peer = match chan {
                    SignalChannel::Tactile => {
                        if touch_len > 0 {
                            Some(touch_peers[rng.gen_range_u32(touch_len as u32) as usize].0)
                        } else {
                            None
                        }
                    }
                    SignalChannel::VisualDisplay if light_level < 0.25 => {
                        nearby_peers[..nearby_len]
                            .iter()
                            .find(|&&(_, d)| d <= 2)
                            .map(|&(idx, _)| idx)
                    }
                    _ => {
                        if nearby_len > 0 {
                            Some(nearby_peers[rng.gen_range_u32(nearby_len as u32) as usize].0)
                        } else {
                            None
                        }
                    }
                };
                if !ab.ablate_signals {
                    if let Some(peer_idx) = target_peer {
                        // Stable arbitrary high-entropy waveform keyed by dialect + salient sensory context
                        // (distinct dialects invent distinct symbols; identical context in same dialect stays learnable!)
                        let salient_field = (chosen_param % 8) as u8;
                        let salient_val = sensors[salient_field as usize];
                        let dial_band = ((pop.hot[i].surface.0 >> 16) & 0xFFFF) ^ 0x5A3C;
                        let raw_wave = (dial_band << 20)
                            ^ ((salient_field as u64) << 12)
                            ^ ((salient_val as u64) << 4)
                            ^ (chosen_param as u64);
                        let mut wave = raw_wave.wrapping_add(0x9E37_79B9_7F4A_7C15);
                        wave = (wave ^ (wave >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                        wave = (wave ^ (wave >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                        wave ^= wave >> 31;

                        // Sender optionally binds its own grounded `GrammarExpr` into its OWN lexicon
                        if !ab.ablate_grammar {
                            let cond = intern_expr(
                                &mut pop.cold[i].grammar,
                                ExprNode::SensorPred {
                                    field: salient_field,
                                    threshold_bin: salient_val.saturating_sub(1),
                                    greater_than: true,
                                },
                            );
                            let act_prim = pop.cold[i].options[0].steps[0].prim as u8;
                            let act = intern_expr(
                                &mut pop.cold[i].grammar,
                                ExprNode::MotorAtom { prim: act_prim, param: chosen_param },
                            );
                            let pat = if let Some(m) = nearby_mark {
                                PeerPattern::MarkMotif(m)
                            } else if tile_scent_i > 0.08 {
                                PeerPattern::ScentMask { mask: 0xFFFF, value: tile_scent & 0xFFFF }
                            } else {
                                PeerPattern::SurfaceMask { mask: 0xFFFF, value: pop.hot[i].surface.0 & 0xFFFF }
                            };
                            let ex = intern_expr(
                                &mut pop.cold[i].grammar,
                                ExprNode::ExpectOther { pattern: pat, cond, action: act },
                            );
                            bind_lexicon_symbol(&mut pop.cold[i].lexicon, wave, ex, 0.6, t as u32);
                        }

                        // Transmit purely physical non-telepathic `SignalPacket` (NO `expr_hint` mind copy!)
                        let pkt = SignalPacket {
                            sender: id,
                            channel: chan,
                            sender_surface: pop.hot[i].surface,
                            sender_scent: genome.scent_signature(),
                            waveform_bits: wave,
                            dialect: pop.cold[i].dialect_vec,
                            arousal: pop.hot[i].pain + pop.hot[i].affiliation_stress,
                        };
                        let intel = dialect_intelligibility(&pkt.dialect, &pop.cold[peer_idx].dialect_vec);
                        if intel >= 0.25 {
                            let decoded = decode_symbol(
                                &pop.cold[peer_idx].lexicon,
                                pkt.waveform_bits,
                                ab.ablate_signals,
                                ab.ablate_grammar,
                            );
                            if let Some(ex_idx) = decoded {
                                // Live evaluation of decoded `GrammarExpr` & `PeerPattern::matches` on listener side!
                                let node = pop.cold[peer_idx].grammar.get(ex_idx as usize).copied().unwrap_or(ExprNode::Empty);
                                let pat_ok = match node {
                                    ExprNode::ExpectOther { pattern, .. } => pattern.matches(
                                        pkt.sender,
                                        pkt.sender_surface.0,
                                        pkt.sender_scent,
                                        nearby_mark,
                                    ),
                                    _ => true,
                                };
                                // Build listener-local sensor vector (zero reading of sender's private energy/hydration!)
                                let peer_cap = pop.cold[peer_idx].genome.energy_capacity_kcal().max(1.0);
                                let peer_sensors: [u8; 8] = [
                                    clamp_finite((pop.hot[peer_idx].energy_kcal / peer_cap) * 7.0, 0.0, 7.0) as u8,
                                    clamp_finite(pop.hot[peer_idx].hydration * 7.0, 0.0, 7.0) as u8,
                                    sensors[2],
                                    sensors[3],
                                    classify_held_matter(&pop.held_matter[peer_idx]),
                                    sensors[5],
                                    sensors[6],
                                    sensors[7],
                                ];
                                if pat_ok && eval_expr_pred(&pop.cold[peer_idx].grammar, ex_idx, &peer_sensors, 0) {
                                    bind_lexicon_symbol(
                                        &mut pop.cold[peer_idx].lexicon,
                                        pkt.waveform_bits,
                                        ex_idx,
                                        (0.65 * intel).min(1.0),
                                        t as u32,
                                    );
                                    if !ab.ablate_tom {
                                        record_social_outcome(
                                            &mut pop.cold[peer_idx].tom_models,
                                            pkt.sender,
                                            0.03 * intel,
                                            0.02 * intel,
                                            0.0,
                                            0.0,
                                            0.0,
                                            0.05,
                                            t as u32,
                                        );
                                    }
                                }
                            } else if !ab.ablate_grammar {
                                // Non-telepathic grounded cross-situational learning from listener's OWN external scene
                                // & sender's visibly observed recent external action (never copying sender's AST!).
                                let obs_field = if tile_temp_c > 80.0 {
                                    5
                                } else if local_asm.is_some() || nearby_fauna_idx.is_some() || nearby_em {
                                    6
                                } else if nearby_mark.is_some() || tile_scent_i > 0.08 {
                                    7
                                } else if tile_flora > 200.0 {
                                    2
                                } else {
                                    3
                                };
                                let obs_cond = intern_expr(
                                    &mut pop.cold[peer_idx].grammar,
                                    ExprNode::SensorPred {
                                        field: obs_field,
                                        threshold_bin: sensors[obs_field as usize].saturating_sub(1),
                                        greater_than: true,
                                    },
                                );
                                let last_ext_len = (pop.cold[i].recent_trace_len as usize).min(4);
                                let visible_prim = if last_ext_len > 0 {
                                    pop.cold[i].recent_ext_trace[last_ext_len - 1].1
                                } else if pkt.arousal > 0.4 {
                                    MotorPrim::Move as u8
                                } else {
                                    MotorPrim::Ingest as u8
                                };
                                let obs_act = intern_expr(
                                    &mut pop.cold[peer_idx].grammar,
                                    ExprNode::MotorAtom { prim: visible_prim, param: 0 },
                                );
                                let pat = PeerPattern::SurfaceMask {
                                    mask: 0xFFFF,
                                    value: pkt.sender_surface.0 & 0xFFFF,
                                };
                                let loc = intern_expr(
                                    &mut pop.cold[peer_idx].grammar,
                                    ExprNode::ExpectOther { pattern: pat, cond: obs_cond, action: obs_act },
                                );
                                bind_lexicon_symbol(
                                    &mut pop.cold[peer_idx].lexicon,
                                    pkt.waveform_bits,
                                    loc,
                                    0.45 * intel,
                                    t as u32,
                                );
                            }
                            // Only the LISTENER drifts its dialect gently toward an intelligible heard signal!
                            let bits_b = drift_dialect(&mut pop.cold[peer_idx].dialect_vec, &pkt.dialect, 0.0006 * intel);
                            pop.hot[peer_idx].surface = pop.hot[peer_idx].surface.with_dialect(bits_b);
                            out.signal_exchanges += 1;
                        }
                    }
                }
            }
            MotorPrim::EmitScent => {
                out.scent_emissions += 1;
                out.scent_deposits.push((
                    TilePos { x: pop.hot[i].x, y: pop.hot[i].y },
                    genome.scent_signature(),
                    0.75,
                ));
            }
            MotorPrim::SocialContact => {
                // Strictly physical touch (`d <= 1`) AND gated on `!ab.ablate_affiliation`!
                if !ab.ablate_affiliation && touch_len > 0 {
                    let peer_idx = touch_peers[0].0;
                    let peer_aff = pop.cold[peer_idx].genome.affiliation_polarity();
                    if aff_pol > 0.0 && peer_aff >= 0.0 {
                        // Mutual calming, grooming & warmth exchange for contact-tolerant phenotypes
                        pop.hot[i].affiliation_stress = (pop.hot[i].affiliation_stress - 0.30).max(0.0);
                        pop.hot[peer_idx].affiliation_stress = (pop.hot[peer_idx].affiliation_stress - 0.30).max(0.0);
                        pop.hot[peer_idx].pathogen_load = (pop.hot[peer_idx].pathogen_load - 0.05).max(0.0);
                        // Mass-weighted conductive warmth exchange (20% toward thermal equilibrium)
                        let ma = genome.body_mass_kg();
                        let mb = pop.cold[peer_idx].genome.body_mass_kg();
                        let eq_t = (ma * pop.hot[i].core_temp_c + mb * pop.hot[peer_idx].core_temp_c) / (ma + mb).max(1.0);
                        pop.hot[i].core_temp_c += 0.20 * (eq_t - pop.hot[i].core_temp_c);
                        pop.hot[peer_idx].core_temp_c += 0.20 * (eq_t - pop.hot[peer_idx].core_temp_c);
                        if !ab.ablate_tom {
                            let pid = pop.hot[peer_idx].id;
                            record_social_outcome(&mut pop.cold[i].tom_models, pid, 0.06, 0.06, -0.04, 0.0, 0.01, 0.05, t as u32);
                            record_social_outcome(&mut pop.cold[peer_idx].tom_models, id, 0.06, 0.06, -0.04, 0.0, 0.01, 0.05, t as u32);
                        }
                    } else {
                        // Unwanted contact with a solitary/territorial peer causes stress & aversive valence!
                        pop.hot[peer_idx].affiliation_stress = (pop.hot[peer_idx].affiliation_stress + 0.20).min(1.0);
                        if !ab.ablate_tom {
                            record_social_outcome(&mut pop.cold[peer_idx].tom_models, id, -0.12, 0.0, 0.12, 0.10, 0.0, 0.04, t as u32);
                        }
                    }
                    out.social_contacts += 1;
                }
            }
            MotorPrim::ProvisionDependent => {
                // Strictly physical touch (`d <= 1`) guided ONLY by visible juvenile+distress posture!
                if let Some(&(dep_idx, _)) = touch_peers[..touch_len].iter().find(|&&(j, _)| {
                    (pop.hot[j].surface.posture_u16() & 0b0011) == 0b0011
                }) {
                    let transferred = if held_class == 1 {
                        // Physical food transfer from held edible matter
                        if let Some((comp, _, tk)) = pop.held_matter[i].take() {
                            pop.hot[i].held_item = None;
                            let p = comp.derive_props(tk);
                            let dep_cap = pop.cold[dep_idx].genome.energy_capacity_kcal();
                            pop.hot[dep_idx].energy_kcal = (pop.hot[dep_idx].energy_kcal + p.mass_kg * p.edible_kcal_per_kg).min(dep_cap);
                            true
                        } else {
                            false
                        }
                    } else if pop.hot[i].energy_kcal > cap_kcal * 0.60 && genome.offspring_investment() > 0.35 {
                        // Biological nutrient secretion/regurgitation scaled by `offspring_investment()`
                        let give = (cap_kcal * 0.14 * genome.offspring_investment()).min(380.0);
                        pop.hot[i].energy_kcal -= give;
                        let dep_cap = pop.cold[dep_idx].genome.energy_capacity_kcal();
                        pop.hot[dep_idx].energy_kcal = (pop.hot[dep_idx].energy_kcal + give).min(dep_cap);
                        true
                    } else {
                        false
                    };
                    if transferred {
                        if !ab.ablate_tom {
                            let did = pop.hot[dep_idx].id;
                            record_social_outcome(&mut pop.cold[i].tom_models, did, 0.06, 0.12, 0.0, 0.0, -0.05, 0.05, t as u32);
                            record_social_outcome(&mut pop.cold[dep_idx].tom_models, id, 0.08, 0.14, -0.05, 0.0, 0.08, 0.06, t as u32);
                        }
                        out.provisions += 1;
                        visible_success_cue = true;
                    }
                }
            }
            MotorPrim::Mate => {
                if repro_ready {
                    if genome.repro_mode() == ReproMode::AsexualFission {
                        let fetal = genome.clone_with_mutation(&mut rng);
                        pop.cold[i].fetal_genome = Some(fetal);
                        pop.cold[i].co_parent_id = None;
                        pop.hot[i].gestation_progress = 0.01;
                        let cd_ticks = ((genome.gestation_days() * 1.4) as u64) * TICKS_PER_DAY;
                        pop.repro_cooldown_tick[i] = t + cd_ticks;
                        pop.hot[i].energy_kcal = (pop.hot[i].energy_kcal - cap_kcal * 0.08).max(0.0);
                        mated_ok = true;
                    } else if let Some(&(p_idx, _)) = touch_peers[..touch_len].iter().find(|&&(j, _)| {
                        // Select touching candidate strictly by observable mating-readiness cues (no genome reading!)
                        (pop.hot[j].surface.posture_u16() & 0b1000) != 0
                    }) {
                        let partner_id = pop.hot[p_idx].id;
                        let fear_a = if ab.ablate_tom {
                            0.0
                        } else {
                            pop.cold[i].tom_models.iter().find(|m| m.occupied && m.agent == Some(partner_id)).map(|m| m.fear).unwrap_or(0.0)
                        };
                        let fear_b = if ab.ablate_tom {
                            0.0
                        } else {
                            pop.cold[p_idx].tom_models.iter().find(|m| m.occupied && m.agent == Some(id)).map(|m| m.fear).unwrap_or(0.0)
                        };
                        // Biological gamete compatibility is resolved strictly during conception after physical contact!
                        if fear_a < 0.35 && fear_b < 0.35 && genome.compatible_mate(&pop.cold[p_idx].genome) {
                            let fetal = Genome64::recombine(&genome, &pop.cold[p_idx].genome, &mut rng);
                            pop.cold[i].fetal_genome = Some(fetal);
                            pop.cold[i].co_parent_id = Some(partner_id);
                            pop.hot[i].gestation_progress = 0.01;
                            let cd_ticks = ((genome.gestation_days() * 1.5) as u64) * TICKS_PER_DAY;
                            pop.repro_cooldown_tick[i] = t + cd_ticks;
                            pop.hot[i].energy_kcal = (pop.hot[i].energy_kcal - cap_kcal * 0.08).max(0.0);
                            mated_ok = true;
                        }
                    }
                }
            }
            MotorPrim::Rest => {
                pop.hot[i].fatigue = (pop.hot[i].fatigue - 0.35).max(0.0);
                pop.hot[i].sleep_ticks = 2; // Dedicated rest countdown (NEVER set by non-Rest actions!)
            }
        }

        // --- POST-ACTION FORWARD MODEL, COMPRESSION PROGRESS, ACT-R EPISODE & NON-TELEPATHIC IMITATION ---
        let held_class_after = if matches!(
            chosen_prim,
            MotorPrim::Grasp
                | MotorPrim::Release
                | MotorPrim::ApplyForce
                | MotorPrim::Bind
                | MotorPrim::Ingest
                | MotorPrim::ProvisionDependent
        ) {
            classify_held_matter(&pop.held_matter[i])
        } else {
            held_class
        };
        let post_ctx = quantize_context(
            pop.hot[i].energy_kcal / cap_kcal.max(1.0),
            pop.hot[i].hydration,
            tile_temp_c - pref_c,
            pop.hot[i].pain,
            pop.hot[i].fatigue,
            tile_flora,
            nearby_len as u8,
            held_class_after,
            tile_temp_c,
            nearby_mark.is_some(),
            tile_water,
            local_asm.is_some(),
            nearby_fauna_idx.is_some(),
            light_level,
            tile_scent_i > 0.08,
            nearby_em,
            pop.hot[i].surface.posture_u16(),
        );
        let ext_post_ctx = quantize_external_scene(
            tile_flora,
            tile_water,
            held_class_after,
            tile_temp_c,
            nearby_mark.is_some(),
            local_asm.is_some(),
            nearby_fauna_idx.is_some(),
            pop.hot[i].surface.posture_u16(),
        );

        let self_homeo_after = (pop.hot[i].energy_kcal / cap_kcal.max(1.0))
            + pop.hot[i].hydration
            + pop.hot[i].tissue_integrity
            - pop.hot[i].pain
            - 0.35 * pop.hot[i].fatigue
            - 0.45 * pop.hot[i].affiliation_stress;
        let peer_distress_after = if genome.collective_valence_weight() > 0.01 && nearby_len > 0 {
            let distressed = nearby_peers[..nearby_len]
                .iter()
                .filter(|&&(pj, _)| (pop.hot[pj].surface.posture_u16() & 0b0110) != 0)
                .count();
            -(distressed as f32) * genome.collective_valence_weight()
        } else {
            0.0
        };
        // Include intrinsic biological reproductive reward on successful conception so
        // `ForwardModel` does not treat reproduction's short-term caloric cost as aversive!
        let repro_reward = if mated_ok { 0.35 } else { 0.0 };
        let homeo_delta = (self_homeo_after + peer_distress_after) - homeo_before + repro_reward;

        let cp = {
            let ci_m = &mut *pop.cold[i];
            update_forward_model(
                &mut ci_m.forward_model,
                &mut ci_m.forward_high_water,
                pre_ctx,
                chosen_prim as u16,
                post_ctx,
                homeo_delta,
                t as u32,
                ab.ablate_curiosity,
            )
        };
        pop.cold[i].recent_cp_ema = if ab.ablate_curiosity {
            0.0
        } else {
            0.8 * pop.cold[i].recent_cp_ema + 0.2 * cp
        };
        pop.cold[i].last_ctx_hash = post_ctx;

        // Update mean_reward of executed option
        if let Some(oi) = chosen_opt_slot {
            let opt = &mut pop.cold[i].options[oi];
            opt.mean_reward = 0.8 * opt.mean_reward + 0.2 * (homeo_delta + cp);
            opt.uses = opt.uses.saturating_add(1);
            if opt.uses >= 4 {
                opt.compiled_macro = true;
            }
        }

        // Record bounded ACT-R episode (O(1) tournament eviction!)
        {
            let ci_m = &mut *pop.cold[i];
            record_episode_hw(
                &mut ci_m.episodes,
                &mut ci_m.episode_high_water,
                t as u32,
                genome.memory_decay_exp(),
                Episode {
                    occupied: true,
                    tick: t as u32,
                    actor_cue: id.as_u64(),
                    motor_prim: chosen_prim as u8,
                    target_cue: post_ctx,
                    location: ChunkTile { x: pop.hot[i].x, y: pop.hot[i].y },
                    homeo_delta,
                    prediction_error: cp,
                    access_count: 1,
                    last_rehearsed: t as u32,
                },
            );
        }

        // Evolve TypedOptions via intrinsic Compression-Progress + Homeostatic + Empowerment reward
        if homeo_delta + cp * genome.curiosity_weight() > 0.08 {
            let slot = (rng.gen_range_u32(OPTION_CAPACITY as u32) as usize).max(3) % OPTION_CAPACITY;
            if !pop.cold[i].options[slot].occupied {
                let mut opt = TypedOption::single(chosen_prim, chosen_param, pre_ctx & 0xFF);
                opt.mean_reward = homeo_delta + cp;
                opt.mutate(&mut rng);
                pop.cold[i].options[slot] = opt;
            } else if rng.gen_bool(0.18) {
                let mut cloned = pop.cold[i].options[slot];
                cloned.mutate(&mut rng);
                cloned.mean_reward = 0.5 * cloned.mean_reward + 0.5 * (homeo_delta + cp);
                let dst = ((slot + 1) % (OPTION_CAPACITY - 3)) + 3;
                pop.cold[i].options[dst] = cloned;
            }
        }

        // Push purely EXTERNAL trace into 4-step observable window for multi-step Byrne & Russon imitation
        let t_len = (pop.cold[i].recent_trace_len as usize).min(4);
        if t_len < 4 {
            pop.cold[i].recent_ext_trace[t_len] = (ext_pre_ctx, chosen_prim as u8, chosen_param, ext_post_ctx);
            pop.cold[i].recent_trace_len = (t_len + 1) as u8;
        } else {
            pop.cold[i].recent_ext_trace.rotate_left(1);
            pop.cold[i].recent_ext_trace[3] = (ext_pre_ctx, chosen_prim as u8, chosen_param, ext_post_ctx);
        }

        // Non-telepathic observational imitation implementing ALL 5 Boyd & Richerson `ImitationBias` strategies!
        if !ab.ablate_imitation && nearby_len > 0 {
            let obs_idx = nearby_peers[rng.gen_range_u32(nearby_len as u32) as usize].0;
            let bias = pop.cold[obs_idx].genome.imitation_bias();
            let should_imitate = match bias {
                ImitationBias::SoloExplorer => false,
                ImitationBias::SuccessBiased => visible_success_cue,
                ImitationBias::Conformist => {
                    // Imitate when multiple peers are present & action is frequent/familiar
                    nearby_len >= 2 && rng.gen_bool(0.35)
                }
                ImitationBias::AntiConformist => {
                    // Prefer rare/manipulative motors over common foraging/resting
                    !matches!(chosen_prim, MotorPrim::Move | MotorPrim::Ingest | MotorPrim::Rest)
                }
                ImitationBias::SimilarityGated => {
                    // Strictly observable `ObservableSurface` + scent Hamming similarity (zero kinship reading!)
                    let surf_diff = (pop.hot[i].surface.0 ^ pop.hot[obs_idx].surface.0).count_ones();
                    surf_diff <= 26
                }
            };
            if should_imitate {
                let win_len = (pop.cold[i].recent_trace_len as usize).clamp(1, 4);
                let mut trace_buf = [ObservedMotorTrace {
                    pre_ctx_hash: 0,
                    prim: MotorPrim::Rest,
                    param: 0,
                    post_ctx_hash: 0,
                }; 4];
                for k in 0..win_len {
                    let (ep, pr, pa, epo) = pop.cold[i].recent_ext_trace[k];
                    trace_buf[k] = ObservedMotorTrace {
                        pre_ctx_hash: ep,
                        prim: MotorPrim::from_u8(pr),
                        param: pa,
                        post_ctx_hash: epo,
                    };
                }
                imitate_observed_trace(
                    &mut pop.cold[obs_idx].options,
                    &trace_buf[..win_len],
                    ab.ablate_imitation,
                );
            }
        }

        // Reschedule via timing wheel (`max_dt <= 6` ticks guarantees vital-check safety!)
        let next_t = t + 6;
        pop.hot[i].next_decision_tick = next_t as u32;
        out.reschedules.push((next_t, id));

        // Detect chunk boundary crossing -> record index for zero-copy Box migration during compaction
        // (avoids `std::mem::take` allocating & zeroing a dummy 55 KB ColdAgentMind on every migration!)
        let dest_cc = ChunkCoord::from_tile(TilePos { x: pop.hot[i].x, y: pop.hot[i].y });
        if dest_cc != pop.coord {
            migrated = true;
            pop.hot[i].alive = false;
            out.migrating_dests.push((id, dest_cc));
        }
        let _ = migrated;
    }

    // Compact dead / migrated entries with ZERO 55 KB Box reallocations on migration!
    let mut k = 0usize;
    while k < pop.hot.len() {
        if !pop.hot[k].alive {
            let dead_hot = pop.hot.swap_remove(k);
            let dead_cold = pop.cold.swap_remove(k);
            let dead_held = pop.held_matter.swap_remove(k);
            let dead_cd = pop.repro_cooldown_tick.swap_remove(k);
            pop.needs_sort = true;

            if let Some(pos) = out.migrating_dests.iter().position(|&(mid, _)| mid == dead_hot.id) {
                let (_, dest_cc) = out.migrating_dests.swap_remove(pos);
                let mut mig_hot = dead_hot;
                mig_hot.alive = true;
                out.migrations.push(PendingMigration {
                    dest_chunk: dest_cc,
                    hot: mig_hot,
                    cold: dead_cold,
                    held: dead_held,
                    repro_cd: dead_cd,
                });
            } else {
                out.deaths += 1;
                out.dead_ids.push(dead_hot.id);
                // Strict mass conservation on death: drop held item & deposit corpse organic detritus + pathogen!
                if let Some((comp, geom, tk)) = dead_held {
                    let iid = dead_hot.held_item.unwrap_or(ItemId::new(item_id_cursor, 1));
                    item_id_cursor = item_id_cursor.wrapping_add(1);
                    out.items_minted += 1;
                    push_ground_item(
                        &mut pop.ground_items,
                        WorldItem { id: iid, x: dead_hot.x, y: dead_hot.y, comp, geom, temp_k: tk, age_ticks: 0 },
                    );
                }
                if let Some(chunk) = ca.as_deref_mut() {
                    let dli = ((dead_hot.y as usize) % CHUNK_DIM) * CHUNK_DIM + ((dead_hot.x as usize) % CHUNK_DIM);
                    chunk.tiles[dli].detritus_mass = (chunk.tiles[dli].detritus_mass + 2.5).min(50.0);
                    if !ab.ablate_pathogens && dead_hot.pathogen_load > 0.05 {
                        chunk.tiles[dli].pathogen_load = (chunk.tiles[dli].pathogen_load + dead_hot.pathogen_load * 0.4).min(1.0);
                    }
                    chunk.dirty_ticks_remaining = chunk.dirty_ticks_remaining.max(4);
                }
            }
        } else {
            k += 1;
        }
    }

    out
}

/// Run a headless V5 observation sweep for `years` simulated years, invoking `on_year(year, &sim, &summary)`
/// at Year 0 (initial founder baseline) and at the end of every simulated year `1..=years`.
/// Strictly read-only observation: produces bit-for-bit identical simulation state to `run_sweep`.
pub fn run_sweep_with_observer<F>(
    config: ProfileConfig,
    years: u32,
    initial_agents: usize,
    parallel: bool,
    mut on_year: F,
) -> WorldMetrics
where
    F: FnMut(u32, &WorldSim, &YearlySummary),
{
    let chronicle_enabled = !config.disable_chronicle_db;
    let seed = config.world_seed;
    let (mut sim, _summary) = WorldSim::new(config, initial_agents);
    let mut prov = if chronicle_enabled {
        let db_path = std::env::temp_dir().join(format!("unosim_chronicle_{}_{}.sqlite", seed, std::process::id()));
        let db = ChronicleDb::open(&db_path).ok();
        Some(ProvenanceRing::new(8192, db))
    } else {
        None
    };
    let y0 = sim.collect_yearly_summary(0);
    on_year(0, &sim, &y0);

    let mut due_scratch = Vec::with_capacity(initial_agents);
    for yr in 1..=years {
        for _ in 0..TICKS_PER_YEAR {
            sim.step_tick(parallel, &mut due_scratch, prov.as_mut());
        }
        let ys = sim.collect_yearly_summary(yr);
        on_year(yr, &sim, &ys);
    }
    if let Some(ref mut p) = prov {
        let _ = p.flush_spill();
    }
    sim.collect_metrics()
}

/// Run a headless V5 observation sweep for `years` simulated years, saving all metadata,
/// yearly summaries, localized intra-year peaks, exact provenance edges, and compact seed-stripped
/// dynamic Zstd keyframes into a single self-contained SQLite `WorldArchive`.
pub fn run_sweep_to_archive<F>(
    config: ProfileConfig,
    years: u32,
    initial_agents: usize,
    parallel: bool,
    archive_path: &std::path::Path,
    mut on_year: F,
) -> Result<WorldMetrics, String>
where
    F: FnMut(u32, &YearlySummary),
{
    let (mut sim, _summary) = WorldSim::new(config.clone(), initial_agents);
    let meta = crate::archive::ArchiveMeta::from_sim(&sim, initial_agents);
    let mut arch = crate::archive::WorldArchive::create(archive_path, &meta)
        .map_err(|e| format!("create archive: {e}"))?;
    let mut prov = ProvenanceRing::new(8192, None);

    let y0 = sim.collect_yearly_summary(0);
    let kf0 = crate::archive::encode_keyframe_zst(&sim.to_dynamic_keyframe(), 3)
        .map_err(|e| format!("encode y0 keyframe: {e}"))?;
    arch.write_year(0, &y0, &sim.yearly_peaks, &kf0)
        .map_err(|e| format!("write y0: {e}"))?;
    on_year(0, &y0);

    let mut due_scratch = Vec::with_capacity(initial_agents);
    for yr in 1..=years {
        sim.yearly_peaks = YearlyPeakTelemetry::default();
        for _ in 0..TICKS_PER_YEAR {
            sim.step_tick(parallel, &mut due_scratch, Some(&mut prov));
            if prov.ram_len() >= 4096 {
                let batch = prov.drain_all();
                arch.write_provenance_batch(&batch)
                    .map_err(|e| format!("write y{yr} provenance batch: {e}"))?;
            }
        }
        let ys = sim.collect_yearly_summary(yr);
        let kf = crate::archive::encode_keyframe_zst(&sim.to_dynamic_keyframe(), 3)
            .map_err(|e| format!("encode y{yr} keyframe: {e}"))?;
        let edges = prov.drain_all();
        arch.write_year_with_edges(yr, &ys, &sim.yearly_peaks, &kf, &edges)
            .map_err(|e| format!("write y{yr}: {e}"))?;
        on_year(yr, &ys);
    }
    arch.finalize()
        .map_err(|e| format!("finalize archive: {e}"))?;
    Ok(sim.collect_metrics())
}

/// Run a headless V5 observation sweep for `years` simulated years.
pub fn run_sweep(config: ProfileConfig, years: u32, initial_agents: usize, parallel: bool) -> WorldMetrics {
    run_sweep_with_observer(config, years, initial_agents, parallel, |_, _, _| {})
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn push_ground_item_conserves_total_elemental_mass_at_capacity() {
        let mut items: Vec<WorldItem> = Vec::new();
        let mut expected_grams = 0.0_f64;
        for idx in 0..(MAX_CHUNK_ITEMS + 24) {
            let (el, bond) = match idx % 4 {
                0 => (Element::Si, BondPhase::CovalentNetwork),
                1 => (Element::C, BondPhase::MolecularOrg),
                2 => (Element::Fe, BondPhase::Metallic),
                _ => (Element::Na, BondPhase::IonicBrine),
            };
            let grams = 250.0 + (idx as f32) * 3.0;
            expected_grams += grams as f64;
            let comp = MatterComp::from_pairs(&[(el, grams)], 0.2, 0.5, bond);
            let geom = PhysicalGeometry::from_matter(&comp, 293.15);
            push_ground_item(
                &mut items,
                WorldItem {
                    id: ItemId::new(idx as u32, 1),
                    x: (idx % 16) as u16,
                    y: ((idx / 16) % 16) as u16,
                    comp,
                    geom,
                    temp_k: 293.15,
                    age_ticks: idx as u32,
                },
            );
        }
        assert!(items.len() <= MAX_CHUNK_ITEMS, "chunk item vec should coalesce at cap");
        let actual_grams: f64 = items.iter().map(|it| it.comp.total_grams() as f64).sum();
        assert!(
            (actual_grams - expected_grams).abs() < 1e-1,
            "mass must be strictly conserved across coalescing (expected {expected_grams}, got {actual_grams})"
        );
    }

    #[test]
    fn assembly_weathering_clears_ca_walls_and_preserves_tether_strain_and_mass() {
        let mut cfg = ProfileConfig::research_default(12345, 64);
        cfg.ablations.ablate_beacon = true;
        let (mut sim, _) = WorldSim::new(cfg, 0);
        let tile_m = sim.config.scale.tile_meters;
        let tx = 20usize;
        let ty = 20usize;
        let cc = ChunkCoord::from_tile(TilePos { x: tx as u16, y: ty as u16 });
        let ch = sim.grid.wake_chunk(cc);
        let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
        ch.tiles[li].solid_wall_height = 2.0;
        ch.tiles[li].roof_occlusion = 0.6;

        let mut asm = StructuralAssembly::new(
            AssemblyId::new(0, 1),
            tx as f32 * tile_m + 0.5,
            ty as f32 * tile_m + 0.5,
            sim.grid.effective_elevation_m(tx, ty),
        );
        let mut n0 = AssemblyNode {
            comp: MatterComp::from_pairs(&[(Element::C, 400.0)], 0.3, 0.2, BondPhase::MolecularOrg),
            geom: PhysicalGeometry::default(),
            temp_k: 293.15,
            strain_m: 0.42,
            cavity_fluid: MatterComp::from_pairs(&[(Element::H, 0.25)], 0.0, 0.0, BondPhase::IonicBrine),
        };
        let n1 = AssemblyNode {
            comp: MatterComp::from_pairs(&[(Element::Na, 300.0)], 0.9, 0.1, BondPhase::IonicBrine),
            geom: PhysicalGeometry::default(),
            temp_k: 293.15,
            strain_m: 0.17,
            cavity_fluid: MatterComp::from_pairs(&[(Element::O, 0.20)], 0.0, 0.0, BondPhase::IonicBrine),
        };
        let expected_grams = n0.comp.total_grams() + n0.cavity_fluid.total_grams()
            + n1.comp.total_grams() + n1.cavity_fluid.total_grams();
        let a = asm.add_node(n0).unwrap();
        let b = asm.add_node(n1).unwrap();
        asm.joints.push(unosim_ca::AssemblyJoint {
            a,
            b,
            kind: JointKind::FlexibleTether,
            rest_length_m: 1.0,
            stiffness_n_m: 100.0,
            gap_closed: false,
            snapped: false,
        });
        asm.topology_dirty = true;
        let aid = sim.assemblies.insert(asm);
        sim.assemblies.get_mut(aid).unwrap().id = aid;
        // Suppress unused warning on n0
        let _ = &mut n0;

        let mut due = Vec::new();
        let mut saw_unmutated_strain = false;
        // Step up to 400 days until the unmounted brine/organic assembly weathers away
        for _ in 0..(400 * TICKS_PER_DAY) {
            sim.step_tick(false, &mut due, None);
            if let Some(a_ref) = sim.assemblies.get(aid) {
                if let Some(last) = a_ref.nodes.last() {
                    // Weathering must NEVER mutate `strain_m`!
                    assert!(
                        (last.strain_m - 0.17).abs() < 1e-5 || (last.strain_m - 0.42).abs() < 1e-5,
                        "weathering must not alias/mutate FlexibleTether strain_m (got {})",
                        last.strain_m
                    );
                    saw_unmutated_strain = true;
                }
            } else {
                break;
            }
        }
        assert!(saw_unmutated_strain);
        assert!(sim.assemblies.get(aid).is_none(), "unmounted brine/organic assembly should weather within 400 days");
        let ci = sim.grid.chunk_index(cc);
        let wall_after = sim.grid.active_chunks[ci].as_ref().unwrap().tiles[li].solid_wall_height;
        assert!(wall_after < 1.5, "weathering must clear solid_wall_height (got {wall_after})");
        let ground_grams: f32 = sim.chunks[ci].ground_items.iter().map(|it| it.comp.total_grams()).sum();
        assert!(
            (ground_grams - expected_grams).abs() < 1e-2,
            "weathering must conserve all node + <0.5g cavity_fluid mass (expected {expected_grams}, got {ground_grams})"
        );
    }
}
