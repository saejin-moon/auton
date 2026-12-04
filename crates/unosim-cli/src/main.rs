//! Strictly headless V5 CLI for `unosim` (zero LLMs, zero social presets, Motto 1–6).

use clap::{Args, Parser, Subcommand};
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use unosim_ca::{MatterComp, PhysicalGeometry, PhysicalMark, StructuralAssembly};
use unosim_core::{
    AblationConfig, MINUTES_PER_TICK, ProfileConfig, ProfileKind, ScaleConfig, TICKS_PER_DAY,
    TICKS_PER_YEAR, save_snapshot,
};
use unosim_mind::{
    ColdAgentMind, Episode, ExprNode, ForwardTransition, Genome64, HotAgentState, TypedOption,
};
use unosim_worldgen::{ClimateConfig, WorldgenConfig, generate_world};

#[derive(Parser)]
#[command(name = "unosim", version, about = "unosim V5 headless emergent world simulator (Motto 1-6)")]
struct Cli {
    #[command(flatten)]
    ablations: AblationFlags,

    /// Disable SQLite chronicle spill for maximum sweep throughput.
    #[arg(long, global = true)]
    no_chronicle_db: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Args, Clone, Copy)]
struct AblationFlags {
    #[arg(long, global = true)]
    ablate_empowerment: bool,
    #[arg(long, global = true)]
    ablate_curiosity: bool,
    #[arg(long, global = true)]
    ablate_grammar: bool,
    #[arg(long, global = true)]
    ablate_signals: bool,
    #[arg(long, global = true)]
    ablate_imitation: bool,
    #[arg(long, global = true)]
    ablate_tom: bool,
    #[arg(long, global = true)]
    ablate_affiliation: bool,
    #[arg(long, global = true)]
    ablate_pathogens: bool,
    #[arg(long, global = true)]
    ablate_passes: bool,
    #[arg(long, global = true)]
    ablate_beacon: bool,
}

impl From<AblationFlags> for AblationConfig {
    fn from(f: AblationFlags) -> Self {
        Self {
            ablate_empowerment: f.ablate_empowerment,
            ablate_curiosity: f.ablate_curiosity,
            ablate_grammar: f.ablate_grammar,
            ablate_signals: f.ablate_signals,
            ablate_imitation: f.ablate_imitation,
            ablate_tom: f.ablate_tom,
            ablate_affiliation: f.ablate_affiliation,
            ablate_pathogens: f.ablate_pathogens,
            ablate_passes: f.ablate_passes,
            ablate_beacon: f.ablate_beacon,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// Print V5 canonical clock, spatial invariants, and compiled struct memory sizes.
    Info,
    /// Run a headless geomorphology pass and print value-neutral geological summary.
    Worldgen {
        #[arg(long, default_value_t = 256)]
        size: u32,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    /// Headless multi-year V5 observation sweep (`--profile research|persistent`, `--size 256|512|1024`).
    Sweep {
        #[arg(long, default_value_t = 10)]
        years: u32,
        #[arg(long, default_value_t = 500)]
        agents: u32,
        #[arg(long, default_value_t = 256)]
        size: u32,
        #[arg(long, default_value = "research")]
        profile: String,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        /// Print a read-only yearly telemetry line (population, evolved genome stats, physics, culture).
        #[arg(long)]
        yearly: bool,
        /// Optional directory to write legacy atomic Zstd yearly snapshots (`year_0000.zst`, ...).
        #[arg(long)]
        snapshot_dir: Option<PathBuf>,
        /// Optional path to write a single self-contained SQLite world archive (`world.sqlite`).
        #[arg(long)]
        archive: Option<PathBuf>,
    },
    /// Serve the read-only local Rust web UI (`unosim-translate`) for a SQLite archive or legacy `.zst` folder.
    View {
        /// Path to a single-file SQLite world archive (`world.sqlite`) or legacy `.zst` snapshot folder.
        #[arg(long)]
        archive: PathBuf,
        /// Optional comparison archive or `.zst` folder for side-by-side counterfactual Lab diffing.
        #[arg(long)]
        compare: Option<PathBuf>,
        /// TCP port to bind on the local interface.
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// Local bind address (default `127.0.0.1`).
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
    },
    /// Run V5 Per-Mechanic Soundness & Structural Invariant Suite (no rigged historical quotas).
    Soundness {
        #[arg(long, default_value_t = 128)]
        size: u32,
        #[arg(long, default_value_t = 120)]
        agents: u32,
    },
    /// Run a per-phase wall-clock performance profile (read-only instrumentation, zero state impact).
    Profile {
        #[arg(long, default_value_t = 90)]
        days: u64,
        #[arg(long, default_value_t = 500)]
        agents: u32,
        #[arg(long, default_value_t = 1024)]
        size: u32,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
}

fn validate_size(size: u32) -> u32 {
    if !(32..=8192).contains(&size) || size % 32 != 0 {
        eprintln!("error: --size must be a multiple of 32 in 32..=8192 (got {size})");
        std::process::exit(2);
    }
    size
}

fn main() {
    let cli = Cli::parse();
    let ablations: AblationConfig = cli.ablations.into();

    match cli.command {
        Command::Info => {
            let scale = ScaleConfig::default();
            println!("unosim V5 (headless, Motto 1–6)");
            println!(
                "  Canonical tick: {} sim-min ({} ticks/day, {} ticks/year)",
                MINUTES_PER_TICK, TICKS_PER_DAY, TICKS_PER_YEAR
            );
            println!(
                "  Spatial scale:  {:.1} m/tile, chunk={}x{}, local_stride<={} tiles/tick (+ GlobalSync)",
                scale.tile_meters, scale.chunk_size, scale.chunk_size, scale.max_move_tiles_per_tick
            );
            println!("  Struct sizes:");
            println!("    HotAgentState:      {} B (budget <= 192 B)", size_of::<HotAgentState>());
            println!("    MatterComp:         {} B (exact 40 B SoA)", size_of::<MatterComp>());
            println!("    PhysicalGeometry:   {} B", size_of::<PhysicalGeometry>());
            println!("    PhysicalMark:       {} B", size_of::<PhysicalMark>());
            println!("    Genome64:           {} B", size_of::<Genome64>());
            println!("    Episode:            {} B", size_of::<Episode>());
            println!("    ForwardTransition:  {} B", size_of::<ForwardTransition>());
            println!("    TypedOption:        {} B", size_of::<TypedOption>());
            println!("    ExprNode:           {} B", size_of::<ExprNode>());
            println!("    StructuralAssembly: {} B (header)", size_of::<StructuralAssembly>());
            println!("    ColdAgentMind:      {} B (single contiguous Box per organism)", size_of::<ColdAgentMind>());
        }
        Command::Worldgen { size, seed } => {
            let sz = validate_size(size) as u16;
            let cfg = WorldgenConfig {
                width: sz,
                height: sz,
                seed,
                valley_count: 4,
                seal_passes: ablations.ablate_passes,
                climate: ClimateConfig::default(),
            };
            let (_grid, summary) = generate_world(&cfg);
            println!(
                "Worldgen {}x{}: elev=[{:.1}m, {:.1}m] max_Q={:.1} vegetated={} mineral_tiles={} mineral_types={} biomes={} ore_basins={} chunks={}",
                summary.width,
                summary.height,
                summary.min_elevation_m,
                summary.max_elevation_m,
                summary.max_river_discharge,
                summary.vegetated_land_tiles,
                summary.mineral_deposit_tiles,
                summary.distinct_mineral_types,
                summary.distinct_biomes,
                summary.distinct_basins_with_ores,
                summary.chunk_count
            );
        }
        Command::Sweep {
            years,
            agents,
            size,
            profile,
            seed,
            yearly,
            snapshot_dir,
            archive,
        } => {
            if archive.is_some() && snapshot_dir.is_some() {
                eprintln!("error: --archive and --snapshot-dir are mutually exclusive");
                std::process::exit(2);
            }
            let sz = validate_size(size);
            let mut cfg = ProfileConfig::research_default(seed, sz);
            cfg.profile = if profile.eq_ignore_ascii_case("persistent") {
                ProfileKind::PersistentWorld
            } else {
                ProfileKind::ResearchSweep
            };
            cfg.ablations = ablations;
            cfg.disable_chronicle_db = cli.no_chronicle_db;
            let prof = cfg.profile;
            if let Some(ref dir) = snapshot_dir {
                if let Err(e) = std::fs::create_dir_all(dir) {
                    eprintln!("error: failed to create snapshot dir {}: {e}", dir.display());
                    std::process::exit(1);
                }
            }
            if let Some(ref arch_path) = archive {
                if let Some(parent) = arch_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        if let Err(e) = std::fs::create_dir_all(parent) {
                            eprintln!("error: failed to create archive dir {}: {e}", parent.display());
                            std::process::exit(1);
                        }
                    }
                }
            }
            let print_yearly = yearly || snapshot_dir.is_some();
            let t0 = Instant::now();
            let mut last_t = t0;
            let m = if let Some(ref arch_path) = archive {
                match unosim_sim::run_sweep_to_archive(cfg, years, agents as usize, true, arch_path, |yr, ys| {
                    if yearly {
                        let dt_s = last_t.elapsed().as_secs_f64();
                        last_t = Instant::now();
                        let main_b = std::fs::metadata(arch_path).map(|md| md.len()).unwrap_or(0);
                        let wal_path = PathBuf::from(format!("{}-wal", arch_path.display()));
                        let wal_b = std::fs::metadata(&wal_path).map(|md| md.len()).unwrap_or(0);
                        let kb = (main_b + wal_b) / 1024;
                        println!(
                            "  [Y{:03}] {:5.1}s pop={:4} (b={:<4} d={:<4} mig={:<6}) bio(m={:4.1}kg T={:4.1}C endo={:.2} aff={:+.2} repro={}/{}/{}/{}) phys(asm={:4}/maxN={:2} maxT={:5.1}C path={:.3}) mind(opt={:5} d={:.2} gr={:5} dial={:.2} val={:+.2}) archive={}KB",
                            yr,
                            dt_s,
                            ys.population,
                            ys.total_births,
                            ys.total_deaths,
                            ys.total_migrations,
                            ys.mean_body_mass_kg,
                            ys.mean_thermal_pref_c,
                            ys.mean_homeothermy,
                            ys.mean_affiliation_polarity,
                            ys.repro_counts[0],
                            ys.repro_counts[1],
                            ys.repro_counts[2],
                            ys.repro_counts[3],
                            ys.live_assemblies,
                            ys.max_assembly_nodes,
                            ys.max_temp_c,
                            ys.peak_pathogen_load,
                            ys.distinct_options_active,
                            ys.mean_option_depth,
                            ys.grammar_nodes_total,
                            ys.mean_dialect_divergence,
                            ys.mean_valence,
                            kb,
                        );
                    }
                }) {
                    Ok(metrics) => {
                        let main_b = std::fs::metadata(arch_path).map(|md| md.len()).unwrap_or(0);
                        let wal_path = PathBuf::from(format!("{}-wal", arch_path.display()));
                        let wal_b = std::fs::metadata(&wal_path).map(|md| md.len()).unwrap_or(0);
                        let kb = (main_b + wal_b) / 1024;
                        println!("  Saved SQLite world archive: {} ({} KB)", arch_path.display(), kb);
                        metrics
                    }
                    Err(e) => {
                        eprintln!("error: failed to write archive {}: {e}", arch_path.display());
                        std::process::exit(1);
                    }
                }
            } else {
                unosim_sim::run_sweep_with_observer(cfg, years, agents as usize, true, |yr, sim, ys| {
                    let snap_note = if let Some(ref dir) = snapshot_dir {
                        let path = dir.join(format!("year_{yr:04}.zst"));
                        match save_snapshot(&path, sim, 3) {
                            Ok(()) => {
                                let kb = std::fs::metadata(&path).map(|md| md.len() / 1024).unwrap_or(0);
                                format!(" snap={}KB", kb)
                            }
                            Err(e) => {
                                eprintln!("warning: snapshot write failed for {}: {e}", path.display());
                                " snap=ERR".to_string()
                            }
                        }
                    } else {
                        String::new()
                    };
                    if print_yearly {
                        let dt_s = last_t.elapsed().as_secs_f64();
                        last_t = Instant::now();
                        println!(
                            "  [Y{:03}] {:5.1}s pop={:4} (b={:<4} d={:<4} mig={:<6}) bio(m={:4.1}kg T={:4.1}C endo={:.2} aff={:+.2} repro={}/{}/{}/{}) phys(asm={:4}/maxN={:2} maxT={:5.1}C path={:.3}) mind(opt={:5} d={:.2} gr={:5} dial={:.2} val={:+.2}){}",
                            yr,
                            dt_s,
                            ys.population,
                            ys.total_births,
                            ys.total_deaths,
                            ys.total_migrations,
                            ys.mean_body_mass_kg,
                            ys.mean_thermal_pref_c,
                            ys.mean_homeothermy,
                            ys.mean_affiliation_polarity,
                            ys.repro_counts[0],
                            ys.repro_counts[1],
                            ys.repro_counts[2],
                            ys.repro_counts[3],
                            ys.live_assemblies,
                            ys.max_assembly_nodes,
                            ys.max_temp_c,
                            ys.peak_pathogen_load,
                            ys.distinct_options_active,
                            ys.mean_option_depth,
                            ys.grammar_nodes_total,
                            ys.mean_dialect_divergence,
                            ys.mean_valence,
                            snap_note,
                        );
                    }
                })
            };
            let elapsed = t0.elapsed();
            let us_per_tick = (elapsed.as_secs_f64() * 1_000_000.0) / (m.ticks_simulated.max(1) as f64);
            println!(
                "V5 Sweep {}x{} {}y ({} ticks, {:?}) in {:.2}s ({:.2} us/tick): pop {} -> {} [min={}, max={}] births={} deaths={} mig={} slots={}",
                sz,
                sz,
                years,
                m.ticks_simulated,
                prof,
                elapsed.as_secs_f64(),
                us_per_tick,
                m.start_population,
                m.final_population,
                m.min_population,
                m.max_population,
                m.total_births,
                m.total_deaths,
                m.total_migrations,
                m.agent_slot_pool_len,
            );
            println!(
                "  Physics/Ecology: excav={} assemblies={} (live={}) em_pulses={} max_T={:.1}C max_I={:.2}A max_alt={:.1}m peak_pathogen={:.3}",
                m.excavations,
                m.assemblies_created,
                m.active_assemblies_final,
                m.em_pulses_emitted,
                m.max_temp_c,
                m.max_current_a,
                m.max_altitude_above_ground_m,
                m.peak_pathogen_load,
            );
            println!(
                "  Motor/Symbols:   contacts={} provisions={} force={} signals={} scents={} marks={} (active={})",
                m.social_contacts,
                m.provisions,
                m.force_impulses,
                m.signal_exchanges,
                m.scent_emissions,
                m.marks_scratched,
                m.active_marks_final,
            );
            println!(
                "  EvoMind/Culture: options={} (depth={:.2}) grammar_nodes={} lexicon={} dialect_div={:.2} tom(val={:.2}, att={:.2}, fear={:.2}) hash={}..",
                m.distinct_options_active,
                m.mean_option_depth,
                m.grammar_nodes_total,
                m.lexicon_bindings_total,
                m.mean_dialect_divergence,
                m.mean_valence,
                m.mean_attachment,
                m.mean_fear,
                &m.state_hash_hex[..12],
            );
        }
        Command::View {
            archive,
            compare,
            port,
            bind,
        } => {
            let t0 = Instant::now();
            let store = match unosim_translate::WorldStore::open(&archive, compare.as_deref()) {
                Ok(s) => Arc::new(s),
                Err(e) => {
                    eprintln!("error: failed to open {}: {e}", archive.display());
                    std::process::exit(1);
                }
            };
            let idx = store.primary();
            let y_first = idx.years.first().copied().unwrap_or(0);
            let y_last = idx.years.last().copied().unwrap_or(0);
            println!(
                "unosim-translate loaded {} in {:.2}s",
                archive.display(),
                t0.elapsed().as_secs_f64()
            );
            println!(
                "  Primary: {}x{} ({:.1} m/tile), {} years (Y{}..=Y{}), seed={}, lineage={}, peaks={}",
                idx.meta.grid_width,
                idx.meta.grid_height,
                idx.meta.tile_meters,
                idx.years.len(),
                y_first,
                y_last,
                idx.meta.world_seed,
                if idx.has_exact_lineage { "exact-sqlite" } else { "genome64-similarity" },
                if idx.has_localized_peaks { "localized-sqlite" } else { "world-deltas" },
            );
            if let Some(cmp) = store.compare() {
                let c_first = cmp.years.first().copied().unwrap_or(0);
                let c_last = cmp.years.last().copied().unwrap_or(0);
                println!(
                    "  Compare: {}x{}, {} years (Y{}..=Y{}), seed={}",
                    cmp.meta.grid_width,
                    cmp.meta.grid_height,
                    cmp.years.len(),
                    c_first,
                    c_last,
                    cmp.meta.world_seed,
                );
            }
            println!("  Serving read-only local web UI at http://{}:{}", bind, port);
            let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(e) => {
                    eprintln!("error: failed to build tokio runtime: {e}");
                    std::process::exit(1);
                }
            };
            if let Err(e) = rt.block_on(unosim_translate::serve(store, &bind, port)) {
                eprintln!("error: server exited: {e}");
                std::process::exit(1);
            }
        }
        Command::Soundness { size, agents } => {
            let sz = validate_size(size);
            let t0 = Instant::now();
            let rep = unosim_sim::run_soundness_suite(sz, agents as usize);
            println!("=== V5 Per-Mechanic Soundness Suite ({:.2}s) ===", t0.elapsed().as_secs_f64());
            for c in &rep.checks {
                println!(
                    "  [{}] {:<40} {}",
                    if c.passed { "PASS" } else { "FAIL" },
                    c.name,
                    c.detail
                );
            }
            println!("Overall: {}", if rep.all_passed { "PASS" } else { "FAIL" });
            if !rep.all_passed {
                std::process::exit(1);
            }
        }
        Command::Profile { days, agents, size, seed } => {
            let sz = validate_size(size);
            let mut cfg = ProfileConfig::research_default(seed, sz);
            cfg.ablations = ablations;
            cfg.disable_chronicle_db = true;
            let (mut sim, _) = unosim_sim::WorldSim::new(cfg, agents as usize);
            let mut due = Vec::with_capacity(agents as usize);
            let mut prof = unosim_sim::StepProfile::default();
            let total_ticks = days * TICKS_PER_DAY;
            let t0 = Instant::now();
            for _ in 0..total_ticks {
                sim.step_tick_profiled(true, &mut due, None, &mut prof);
            }
            let wall_s = t0.elapsed().as_secs_f64();
            let sum_ns = (prof.wheel_drain_ns
                + prof.ca_physics_ns
                + prof.phase1_agents_ns
                + prof.phase1_barrier_ns
                + prof.phase2_portals_ns
                + prof.phase2_assemblies_ns
                + prof.reschedule_ns)
                .max(1) as f64;
            let pct = |ns: u64| 100.0 * (ns as f64) / sum_ns;
            let ms = |ns: u64| (ns as f64) / 1_000_000.0;
            println!(
                "Profile {}x{} {}d ({} ticks, {} agents) in {:.2}s ({:.2} us/tick) [rayon_calls={}, seq_calls={}]:",
                sz, sz, days, total_ticks, agents, wall_s,
                (wall_s * 1e6) / (total_ticks.max(1) as f64),
                prof.rayon_color_calls, prof.seq_color_calls
            );
            println!("  wheel_drain:      {:8.1} ms ({:5.1}%)", ms(prof.wheel_drain_ns), pct(prof.wheel_drain_ns));
            println!("  ca_physics:       {:8.1} ms ({:5.1}%)", ms(prof.ca_physics_ns), pct(prof.ca_physics_ns));
            println!("  phase1_agents:    {:8.1} ms ({:5.1}%)", ms(prof.phase1_agents_ns), pct(prof.phase1_agents_ns));
            println!("  phase1_barrier:   {:8.1} ms ({:5.1}%)", ms(prof.phase1_barrier_ns), pct(prof.phase1_barrier_ns));
            println!("  phase2_portals:   {:8.1} ms ({:5.1}%)", ms(prof.phase2_portals_ns), pct(prof.phase2_portals_ns));
            println!("  phase2_assemblies:{:8.1} ms ({:5.1}%)", ms(prof.phase2_assemblies_ns), pct(prof.phase2_assemblies_ns));
            println!("  reschedule:       {:8.1} ms ({:5.1}%)", ms(prof.reschedule_ns), pct(prof.reschedule_ns));
        }
    }
}
