//! Subcommand handlers for `info`, `worldgen`, `sweep`, `view`, `soundness`,
//! `synopsis`, `profile`, and `export`.

use crate::args::{
    AblationFlags, BackendArg, ExportArgs, GridSize, ProfileArg, ProfileArgs, SoundnessArgs,
    SweepArgs, SynopsisArgs, ViewArgs, WorldgenArgs,
};
use crate::error::CliError;
use crate::telemetry::{archive_total_kb, print_sweep_summary, print_yearly_telemetry};
use auton_core::{
    AblationConfig, MINUTES_PER_TICK, ProfileConfig, ScaleConfig, TICKS_PER_DAY, TICKS_PER_YEAR,
    save_snapshot,
};
use auton_sim::{
    StepProfile, SweepArchiveOpts, WorldSim, run_soundness_suite, run_sweep_to_archive_opts,
    run_sweep_with_observer_backend,
};
use auton_translate::{
    ExportConfig, ServerConfig, WorldStore, export_archive_to_parquet, serve,
    synthesize_world_story,
};
use auton_worldgen::{WorldgenConfig, generate_world};
use std::fs;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Instant;

fn ensure_gpu_if_requested(backend: BackendArg) -> Result<(), CliError> {
    if backend == BackendArg::Gpu {
        match auton_gpu::GpuEngine::try_new() {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(CliError::Simulation(
                "explicit --backend gpu requested, but no hardware GPU adapter is available".into(),
            )),
            Err(e) => Err(CliError::Simulation(format!(
                "explicit --backend gpu initialization failed: {e}"
            ))),
        }
    } else {
        Ok(())
    }
}

pub(crate) fn build_profile_config(
    profile: ProfileArg,
    seed: u64,
    size: GridSize,
    disable_chronicle_db: bool,
    ablations: AblationConfig,
) -> ProfileConfig {
    ProfileConfig {
        profile: profile.to_profile_kind(),
        world_seed: seed,
        grid_width: size.get(),
        grid_height: size.get(),
        disable_chronicle_db,
        scale: ScaleConfig::default(),
        ablations,
    }
}

pub(crate) fn run_info() {
    let scale = ScaleConfig::default();
    println!("auton canonical clock:");
    println!("  MINUTES_PER_TICK = {MINUTES_PER_TICK}");
    println!("  TICKS_PER_DAY    = {TICKS_PER_DAY}");
    println!("  TICKS_PER_YEAR   = {TICKS_PER_YEAR}");
    println!("auton spatial scale invariants:");
    println!("  tile_meters             = {}", scale.tile_meters);
    println!("  chunk_size              = {}", scale.chunk_size);
    println!("  max_move_tiles_per_tick = {}", scale.max_move_tiles_per_tick);
    println!("compiled struct sizes (bytes):");
    let entries: [(&str, usize); 13] = [
        ("MatterComp", core::mem::size_of::<auton_ca::element::MatterComp>()),
        ("BaseTileStrata", core::mem::size_of::<auton_ca::grid::BaseTileStrata>()),
        ("DynamicTileState", core::mem::size_of::<auton_ca::grid::DynamicTileState>()),
        ("PhysicalMark", core::mem::size_of::<auton_ca::geometry::PhysicalMark>()),
        ("FaunaCohort", core::mem::size_of::<auton_ca::ecology::FaunaCohort>()),
        ("AssemblyNode", core::mem::size_of::<auton_ca::assembly::AssemblyNode>()),
        ("AssemblyJoint", core::mem::size_of::<auton_ca::assembly::AssemblyJoint>()),
        ("EmWavePulse", core::mem::size_of::<auton_ca::assembly::EmWavePulse>()),
        ("ObservableSurface", core::mem::size_of::<auton_mind::arena::ObservableSurface>()),
        ("HotAgentState", core::mem::size_of::<auton_mind::arena::HotAgentState>()),
        ("Genome64", core::mem::size_of::<auton_mind::social::Genome64>()),
        ("GpuHotAgent", core::mem::size_of::<auton_gpu::GpuHotAgent>()),
        ("CaTileState", core::mem::size_of::<auton_gpu::CaTileState>()),
    ];
    for (name, bytes) in entries {
        println!("  {name:<20} = {bytes} bytes");
    }
}

pub(crate) fn run_worldgen(args: WorldgenArgs, ablations: AblationFlags) -> Result<(), CliError> {
    let size = GridSize::try_new(args.size)?;
    let cfg = WorldgenConfig {
        width: size.as_u16(),
        height: size.as_u16(),
        seed: args.seed,
        seal_passes: ablations.ablate_passes,
        ..WorldgenConfig::default()
    };
    let (_grid, summary) =
        generate_world(&cfg).map_err(|e| CliError::Simulation(e.to_string()))?;
    println!(
        "Worldgen {}x{}: elev=[{:.1}, {:.1}] max_Q={:.2} vegetated={} mineral_tiles={} mineral_types={} biomes={} ore_basins={} chunks={}",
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
        summary.chunk_count,
    );
    Ok(())
}

pub(crate) fn run_sweep(
    args: SweepArgs,
    ablations: AblationFlags,
    no_chronicle_db: bool,
) -> Result<(), CliError> {
    let size = GridSize::try_new(args.size)?;
    ensure_gpu_if_requested(args.backend)?;
    let cfg = build_profile_config(
        args.profile,
        args.seed,
        size,
        no_chronicle_db,
        ablations.to_ablation_config(),
    );
    let backend = args.backend.to_execution_backend();
    let initial_agents = args.agents as usize;
    let print_yearly = args.yearly || args.snapshot_dir.is_some();
    let start = Instant::now();

    let metrics = if let Some(ref archive_path) = args.archive {
        let opts = SweepArchiveOpts {
            checkpoint_every_ticks: args.checkpoint_every,
            resume: args.resume,
            iframe_interval: auton_sim::DEFAULT_IFRAME_INTERVAL,
            backend,
        };
        let m = run_sweep_to_archive_opts(
            cfg,
            args.years,
            initial_agents,
            true,
            archive_path,
            opts,
            |yr, s| {
                if print_yearly {
                    print_yearly_telemetry(yr, s, "");
                }
            },
        )
        .map_err(|e| CliError::Archive(e.to_string()))?;
        let kb = archive_total_kb(archive_path)?;
        println!("Archive saved: {} ({kb} KB)", archive_path.display());
        m
    } else if let Some(ref snap_dir) = args.snapshot_dir {
        fs::create_dir_all(snap_dir).map_err(|e| CliError::Io {
            context: format!("create snapshot directory {}", snap_dir.display()),
            message: e.to_string(),
        })?;
        let mut snap_err: Option<CliError> = None;
        let m = run_sweep_with_observer_backend(
            cfg,
            args.years,
            initial_agents,
            true,
            backend,
            None,
            |yr, sim, s| {
                if snap_err.is_some() {
                    return;
                }
                let path = snap_dir.join(format!("year_{yr:04}.zst"));
                let write_res = sim
                    .to_dynamic_keyframe()
                    .map_err(|e| CliError::Snapshot(format!("year {yr} keyframe error: {e}")))
                    .and_then(|kf| {
                        save_snapshot(&path, &kf, 3).map_err(|e| {
                            CliError::Snapshot(format!(
                                "failed to save snapshot {}: {e}",
                                path.display()
                            ))
                        })
                    });
                match write_res {
                    Ok(()) => {
                        if print_yearly {
                            let suffix = format!(" snap={}", path.display());
                            print_yearly_telemetry(yr, s, &suffix);
                        }
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        snap_err = Some(e);
                    }
                }
            },
        )
        .map_err(|e| CliError::Simulation(e.to_string()))?;
        if let Some(err) = snap_err {
            return Err(err);
        }
        m
    } else {
        run_sweep_with_observer_backend(
            cfg,
            args.years,
            initial_agents,
            true,
            backend,
            None,
            |yr, _sim, s| {
                if print_yearly {
                    print_yearly_telemetry(yr, s, "");
                }
            },
        )
        .map_err(|e| CliError::Simulation(e.to_string()))?
    };

    print_sweep_summary(size, args.years, start.elapsed().as_secs_f64(), &metrics);
    Ok(())
}

pub(crate) fn run_view(args: ViewArgs) -> Result<(), CliError> {
    let bind: IpAddr = args.bind.parse().map_err(|e| {
        CliError::Usage(format!(
            "invalid --bind address {:?}: {e}",
            args.bind
        ))
    })?;
    let start = Instant::now();
    let store = Arc::new(
        WorldStore::open(&args.archive, args.compare.as_deref())
            .map_err(|e| CliError::Archive(e.to_string()))?,
    );
    let primary = store
        .primary()
        .map_err(|e| CliError::Archive(e.to_string()))?;
    println!(
        "Loaded archive {} ({}x{}, {} year(s)) in {:.2}s",
        args.archive.display(),
        primary.meta.grid_width,
        primary.meta.grid_height,
        primary.years.len(),
        start.elapsed().as_secs_f64(),
    );
    if let Some(cmp) = store
        .compare()
        .map_err(|e| CliError::Archive(e.to_string()))?
    {
        println!(
            "Compare archive: {}x{}, {} year(s)",
            cmp.meta.grid_width,
            cmp.meta.grid_height,
            cmp.years.len(),
        );
    }
    println!("Listening at http://{bind}:{}", args.port);
    let server_cfg = ServerConfig {
        bind,
        port: args.port,
        allow_non_loopback: !bind.is_loopback(),
        ..ServerConfig::default()
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| CliError::Server(format!("failed to start tokio runtime: {e}")))?;
    rt.block_on(serve(store, server_cfg))
        .map_err(|e| CliError::Server(e.to_string()))
}

pub(crate) fn run_soundness(args: SoundnessArgs) -> Result<(), CliError> {
    let size = GridSize::try_new(args.size)?;
    println!(
        "Running soundness suite (size={}x{}, agents={})...",
        size.get(),
        size.get(),
        args.agents
    );
    let report = run_soundness_suite(size.get(), args.agents as usize)
        .map_err(|e| CliError::Simulation(e.to_string()))?;
    let mut failed = 0usize;
    for check in &report.checks {
        let tag = if check.passed { "[PASS]" } else { failed += 1; "[FAIL]" };
        println!("{tag} {}: {}", check.name, check.detail);
    }
    if report.all_passed {
        println!("Overall: PASS");
        Ok(())
    } else {
        println!("Overall: FAIL");
        Err(CliError::SoundnessFailed {
            failed_checks: failed.max(1),
        })
    }
}

pub(crate) fn run_synopsis(args: SynopsisArgs) -> Result<(), CliError> {
    let store = WorldStore::open(&args.archive, None)
        .map_err(|e| CliError::Archive(e.to_string()))?;
    let story = synthesize_world_story(&store).map_err(|e| CliError::Archive(e.to_string()))?;
    if args.json {
        let json = serde_json::to_string_pretty(&story)
            .map_err(|e| CliError::Serialization(e.to_string()))?;
        println!("{json}");
    } else {
        println!(
            "{} (seed={}, {}x{}, Y{}..Y{})",
            story.headline,
            story.world_seed,
            story.width,
            story.height,
            story.start_year,
            story.latest_year
        );
        for chapter in &story.chapters {
            println!("\nChapter {}: {}", chapter.numeral, chapter.title);
            println!("{}", chapter.lead);
            for sub in &chapter.subchapters {
                println!("  -- {}", sub.title);
                println!("     {}", sub.body);
                if !sub.metrics.is_empty() {
                    let metrics_str: Vec<String> = sub
                        .metrics
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect();
                    println!("     [{}]", metrics_str.join(", "));
                }
                for spot in &sub.spots {
                    println!(
                        "     @ {} (Y{}, {}, {})",
                        spot.label, spot.year, spot.x, spot.y
                    );
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn run_profile(
    args: ProfileArgs,
    ablations: AblationFlags,
    no_chronicle_db: bool,
) -> Result<(), CliError> {
    let size = GridSize::try_new(args.size)?;
    ensure_gpu_if_requested(args.backend)?;
    let cfg = build_profile_config(
        ProfileArg::Research,
        args.seed,
        size,
        no_chronicle_db,
        ablations.to_ablation_config(),
    );
    let backend = args.backend.to_execution_backend();
    let total_ticks = args
        .days
        .checked_mul(TICKS_PER_DAY)
        .ok_or_else(|| CliError::Usage("profile --days overflowed tick count".into()))?;
    let mut sim = WorldSim::new(cfg, args.agents as usize)
        .map_err(|e| CliError::Simulation(e.to_string()))?;
    let mut due_scratch = Vec::new();
    let mut prof = StepProfile::default();
    for _ in 0..total_ticks {
        sim.step_tick_with_backend(true, backend, &mut due_scratch, None, Some(&mut prof))
            .map_err(|e| CliError::Simulation(e.to_string()))?;
    }
    let total_ns = prof
        .wheel_drain_ns
        .saturating_add(prof.ca_physics_ns)
        .saturating_add(prof.phase1_agents_ns)
        .saturating_add(prof.phase1_barrier_ns)
        .saturating_add(prof.phase2_portals_ns)
        .saturating_add(prof.phase2_assemblies_ns)
        .saturating_add(prof.reschedule_ns);
    let pct = |ns: u64| -> f64 {
        if total_ns == 0 {
            0.0
        } else {
            (ns as f64 / total_ns as f64) * 100.0
        }
    };
    println!(
        "Profile {}x{} agents={} days={} ticks={} backend={} rayon_calls={} seq_calls={}",
        size.get(),
        size.get(),
        args.agents,
        args.days,
        prof.ticks,
        args.backend.label(),
        prof.rayon_color_calls,
        prof.seq_color_calls,
    );
    for (name, ns) in [
        ("wheel_drain", prof.wheel_drain_ns),
        ("ca_physics", prof.ca_physics_ns),
        ("phase1_agents", prof.phase1_agents_ns),
        ("phase1_barrier", prof.phase1_barrier_ns),
        ("phase2_portals", prof.phase2_portals_ns),
        ("phase2_assemblies", prof.phase2_assemblies_ns),
        ("reschedule", prof.reschedule_ns),
    ] {
        println!(
            "  {name:<18} {:>9.2} ms  ({:>5.1}%)",
            ns as f64 / 1_000_000.0,
            pct(ns)
        );
    }
    Ok(())
}

pub(crate) fn run_export(args: ExportArgs) -> Result<(), CliError> {
    let start = Instant::now();
    let cfg = ExportConfig {
        include_provenance: args.include_provenance,
        ..ExportConfig::default()
    };
    let stats = export_archive_to_parquet(&args.archive, &args.out, cfg)
        .map_err(|e| CliError::Export(e.to_string()))?;
    println!(
        "Exported Parquet to {} in {:.2}s ({} KB) | meta={} yearly={} agents={} communities={} assemblies={} social_edges={} provenance_edges={}",
        stats.out_dir.display(),
        start.elapsed().as_secs_f64(),
        stats.total_bytes / 1024,
        stats.meta_rows,
        stats.yearly_rows,
        stats.agent_rows,
        stats.community_rows,
        stats.assembly_rows,
        stats.social_edge_rows,
        stats.provenance_edge_rows,
    );
    Ok(())
}
