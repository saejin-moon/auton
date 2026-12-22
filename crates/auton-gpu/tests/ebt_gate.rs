//! Blind EBT gate tests for `auton-gpu` (Stage 1A).
//!
//! Covers pure contract invariants (always run) and hardware-optional
//! `GpuEngine` dispatch/validation tests (cleanly skip when `try_new()` returns `Ok(None)`).

use auton_core::Tick;
use auton_gpu::{
    AgentBodyFlags, AgentStepParams, BackendMode, CaBaseTile, CaChunkMeta, CaChunkPeak,
    CaStepParams, CaTileState, GpuEngine, GpuError, GpuHotAgent, AUTO_GPU_MIN_AGENTS,
    AUTO_GPU_MIN_GRID_WIDTH, CHUNK_DIM, CHUNK_TILES, GPU_HOT_AGENT_SIZE, NO_NEIGHBOR_SLOT,
    should_use_gpu,
};
use bytemuck::{bytes_of, from_bytes};
use std::mem::size_of;

/// Standard order-preserving `f32 -> u32` encoding matching WGSL `atomicMax` peaks.
fn encode_ord_f32(v: f32) -> u32 {
    let bits = v.to_bits();
    if (bits & 0x8000_0000) != 0 {
        !bits
    } else {
        bits ^ 0x8000_0000
    }
}

fn valid_ca_params(is_hour: bool, is_day: bool) -> CaStepParams {
    CaStepParams {
        tick: Tick(1),
        is_hour,
        is_day,
        ablate_pathogens: false,
        seasonal_temp_offset_c: 0.0,
    }
}

fn make_flat_chunk(elev_m: f32, temp_c: f32) -> (CaChunkMeta, Vec<CaBaseTile>, Vec<CaTileState>) {
    let meta = CaChunkMeta {
        nb_w: NO_NEIGHBOR_SLOT,
        nb_e: NO_NEIGHBOR_SLOT,
        nb_n: NO_NEIGHBOR_SLOT,
        nb_s: NO_NEIGHBOR_SLOT,
        crowd_seed: 0.0,
        still_active: 1,
        coord_x: 0,
        coord_y: 0,
    };
    let base = vec![
        CaBaseTile {
            elev_m,
            river_discharge: 0.0,
            temp_mean_c: temp_c,
            surface_moisture: 0.3,
            soil_npk: 0.5,
            biome_id: 1,
            rough_target: 0.2,
            _pad: 0.0,
        };
        CHUNK_TILES
    ];
    let state = vec![
        CaTileState {
            water_depth_m: 0.0,
            temperature_c: temp_c,
            flora_kcal: 100.0,
            pathogen_load: 0.05,
            detritus_mass: 10.0,
            moisture_delta: 0.0,
            surface_roughness: 0.2,
            compaction: 0.1,
            elev_delta_m: 0.0,
            roof_occlusion: 0.0,
            _p0: 0.0,
            _p1: 0.0,
        };
        CHUNK_TILES
    ];
    (meta, base, state)
}

fn make_healthy_agent(id_lo: u32, x: f32, y: f32, active_prim: u8, wake_phase: u8) -> GpuHotAgent {
    let mut a = GpuHotAgent {
        id_lo,
        id_hi: 1,
        x_f32: x,
        y_f32: y,
        energy_kcal: 2000.0,
        cap_kcal: 2500.0,
        basal_kcal: 100.0,
        hydration: 0.9,
        hyd_loss: 0.05,
        core_temp_c: 37.0,
        thermal_pref_c: 37.0,
        thermal_span_c: 5.0,
        homeothermy: 0.8,
        integrity: 1.0,
        fatigue: 0.1,
        flags_stride: 0,
    };
    a.set_flags(AgentBodyFlags::pack(
        true,
        false,
        false,
        false,
        active_prim,
        wake_phase,
    ));
    a
}

fn try_engine_or_skip(test_name: &str) -> Option<GpuEngine> {
    match GpuEngine::try_new() {
        Ok(Some(engine)) => Some(engine),
        Ok(None) => {
            eprintln!("[SKIP] {test_name}: no non-CPU wgpu adapter available");
            None
        }
        Err(e) => panic!("{test_name}: GpuEngine::try_new returned unexpected error: {e}"),
    }
}

fn all_ca_tiles_finite(tiles: &[CaTileState]) -> bool {
    tiles.iter().all(|t| {
        t.water_depth_m.is_finite()
            && t.temperature_c.is_finite()
            && t.flora_kcal.is_finite()
            && t.pathogen_load.is_finite()
            && t.detritus_mass.is_finite()
            && t.moisture_delta.is_finite()
            && t.surface_roughness.is_finite()
            && t.compaction.is_finite()
            && t.elev_delta_m.is_finite()
            && t.roof_occlusion.is_finite()
    })
}

// ---------------------------------------------------------------------------
// 1. BackendMode::parse
// ---------------------------------------------------------------------------

#[test]
fn backend_mode_parse_case_insensitive_and_default() {
    assert_eq!(BackendMode::default(), BackendMode::Auto);

    for s in ["auto", "AUTO", "Auto", "aUtO"] {
        assert_eq!(BackendMode::parse(s), Ok(BackendMode::Auto));
    }
    for s in ["cpu", "CPU", "Cpu", "cPu"] {
        assert_eq!(BackendMode::parse(s), Ok(BackendMode::Cpu));
    }
    for s in ["gpu", "GPU", "Gpu", "gPu"] {
        assert_eq!(BackendMode::parse(s), Ok(BackendMode::Gpu));
    }
}

#[test]
fn backend_mode_parse_rejects_invalid_strings() {
    for bad in ["", " ", "vulkan", "metal", "auto ", " auto", "gpu2", "none"] {
        let err = BackendMode::parse(bad).expect_err("expected InvalidBackendMode");
        assert_eq!(
            err,
            GpuError::InvalidBackendMode {
                value: bad.to_string(),
            }
        );
    }
}

// ---------------------------------------------------------------------------
// 2. should_use_gpu crossover boundaries
// ---------------------------------------------------------------------------

#[test]
fn should_use_gpu_crossover_boundaries() {
    assert_eq!(AUTO_GPU_MIN_GRID_WIDTH, 4096);
    assert_eq!(AUTO_GPU_MIN_AGENTS, 25_000);

    // Cpu is always false
    for (w, n) in [(0, 0), (4096, 0), (0, 25_000), (u16::MAX, usize::MAX)] {
        assert!(!should_use_gpu(BackendMode::Cpu, w, n));
    }
    // Gpu is always true
    for (w, n) in [(0, 0), (1, 0), (4095, 24_999), (u16::MAX, usize::MAX)] {
        assert!(should_use_gpu(BackendMode::Gpu, w, n));
    }
    // Auto exact boundaries
    assert!(!should_use_gpu(BackendMode::Auto, 0, 0));
    assert!(!should_use_gpu(BackendMode::Auto, 4095, 24_999));
    assert!(should_use_gpu(BackendMode::Auto, 4096, 0));
    assert!(should_use_gpu(BackendMode::Auto, 0, 25_000));
    assert!(should_use_gpu(BackendMode::Auto, 4096, 25_000));
    assert!(should_use_gpu(BackendMode::Auto, u16::MAX, 0));
    assert!(should_use_gpu(BackendMode::Auto, 0, 100_000));
}

// ---------------------------------------------------------------------------
// 3. Byte-layout and Pod/Zeroable invariants
// ---------------------------------------------------------------------------

#[test]
fn abi_byte_layouts_and_constants() {
    assert_eq!(CHUNK_DIM, 32);
    assert_eq!(CHUNK_TILES, 1024);
    assert_eq!(GPU_HOT_AGENT_SIZE, 64);
    assert_eq!(NO_NEIGHBOR_SLOT, u32::MAX);

    assert_eq!(size_of::<CaChunkMeta>(), 32);
    assert_eq!(size_of::<CaBaseTile>(), 32);
    assert_eq!(size_of::<CaTileState>(), 48);
    assert_eq!(size_of::<CaChunkPeak>(), 16);
    assert_eq!(size_of::<GpuHotAgent>(), 64);
    assert_eq!(size_of::<AgentBodyFlags>(), 4);

    // Round-trip Pod check
    let meta = CaChunkMeta::default();
    assert_eq!(*from_bytes::<CaChunkMeta>(bytes_of(&meta)), meta);
    let base = CaBaseTile::default();
    assert_eq!(*from_bytes::<CaBaseTile>(bytes_of(&base)), base);
    let state = CaTileState::default();
    assert_eq!(*from_bytes::<CaTileState>(bytes_of(&state)), state);
    let peak = CaChunkPeak::default();
    assert_eq!(*from_bytes::<CaChunkPeak>(bytes_of(&peak)), peak);
    let agent = GpuHotAgent::default();
    assert_eq!(*from_bytes::<GpuHotAgent>(bytes_of(&agent)), agent);
}

// ---------------------------------------------------------------------------
// 4. CaChunkPeak::decode_max_temp_c
// ---------------------------------------------------------------------------

#[test]
fn chunk_peak_decode_max_temp_c_handles_empty_valid_and_non_finite() {
    let empty = CaChunkPeak::default();
    assert_eq!(empty.decode_max_temp_c(), None);

    for temp in [-40.0_f32, -0.5, 0.0, 22.5, 100.0, 850.25] {
        let peak = CaChunkPeak {
            max_temp_bits: encode_ord_f32(temp),
            max_temp_pos: (5 << 16) | 7,
            peak_path_bits: 0,
            peak_path_pos: 0,
        };
        let decoded = peak.decode_max_temp_c().expect("valid temp should decode");
        assert!(
            (decoded - temp).abs() < 1e-5,
            "temp={temp} decoded={decoded}"
        );
    }

    for non_finite in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let peak = CaChunkPeak {
            max_temp_bits: encode_ord_f32(non_finite),
            ..Default::default()
        };
        assert_eq!(peak.decode_max_temp_c(), None);
    }
}

// ---------------------------------------------------------------------------
// 5. GpuHotAgent flags, finiteness, and sanitize_inplace
// ---------------------------------------------------------------------------

#[test]
fn agent_body_flags_pack_unpack_and_mask_reserved_bits() {
    let flags = AgentBodyFlags::pack(true, false, true, true, 9, 0xAB);
    assert!(flags.is_alive());
    assert!(!flags.has_held_item());
    assert!(flags.is_mounted());
    assert!(flags.has_peer_nearby());
    assert_eq!(flags.active_prim(), 9);
    assert_eq!(flags.wake_phase(), 0xAB);
    assert_eq!(flags.0 & 0xFFFF_0000, 0, "reserved upper bits must be zero");

    // active_prim > 15 must be masked to 4 bits without bleeding into wake_phase
    let masked = AgentBodyFlags::pack(false, true, false, false, 0xFF, 0x42);
    assert!(!masked.is_alive());
    assert!(masked.has_held_item());
    assert!(!masked.is_mounted());
    assert!(!masked.has_peer_nearby());
    assert_eq!(masked.active_prim(), 0x0F);
    assert_eq!(masked.wake_phase(), 0x42);
    assert_eq!(masked.0 & 0xFFFF_0000, 0);

    let mut agent = GpuHotAgent::default();
    agent.set_flags(flags);
    assert_eq!(agent.flags(), flags);
}

#[test]
fn gpu_hot_agent_all_fields_finite_and_sanitize_inplace() {
    let mut good = make_healthy_agent(7, 12.5, 24.0, 0, 3);
    assert!(good.all_fields_finite());

    // NaN / +/-Inf detected by all_fields_finite
    for (idx, bad) in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY]
        .into_iter()
        .enumerate()
    {
        let mut a = good;
        match idx {
            0 => a.energy_kcal = bad,
            1 => a.x_f32 = bad,
            _ => a.core_temp_c = bad,
        }
        assert!(!a.all_fields_finite());
    }

    // Zero grid dimensions rejected
    let mut bad_dim = good;
    assert!(matches!(
        bad_dim.sanitize_inplace(0, 16),
        Err(GpuError::InvalidGridDimensions { width: 0, height: 16 })
    ));
    assert!(matches!(
        bad_dim.sanitize_inplace(16, 0),
        Err(GpuError::InvalidGridDimensions { width: 16, height: 0 })
    ));

    // Sanitize NaN, +Inf, -Inf, -0.0, and out-of-bounds position
    let mut dirty = GpuHotAgent {
        x_f32: 999.0,
        y_f32: -5.0,
        energy_kcal: f32::NAN,
        cap_kcal: f32::INFINITY,
        basal_kcal: f32::NEG_INFINITY,
        hydration: -0.0,
        hyd_loss: f32::NAN,
        core_temp_c: f32::INFINITY,
        thermal_pref_c: f32::NAN,
        thermal_span_c: f32::NEG_INFINITY,
        homeothermy: f32::NAN,
        integrity: f32::INFINITY,
        fatigue: -0.0,
        ..good
    };
    assert!(!dirty.all_fields_finite());
    dirty.sanitize_inplace(64, 32).expect("sanitize should succeed");
    assert!(dirty.all_fields_finite());
    assert!((0.0..=63.0).contains(&dirty.x_f32));
    assert!((0.0..=31.0).contains(&dirty.y_f32));
    assert!(!dirty.hydration.is_sign_negative(), "-0.0 should be normalized");
    assert!(!dirty.fatigue.is_sign_negative(), "-0.0 should be normalized");

    // Valid agent remains in bounds after sanitize
    good.sanitize_inplace(64, 32).expect("valid sanitize succeeds");
    assert!(good.all_fields_finite());
}

// ---------------------------------------------------------------------------
// 6. Pure parameter validation tests
// ---------------------------------------------------------------------------

#[test]
fn step_params_validate_rejects_invalid_values() {
    assert!(valid_ca_params(true, false).validate().is_ok());
    assert!(valid_ca_params(false, true).validate().is_ok());
    assert!(CaStepParams {
        seasonal_temp_offset_c: f32::NAN,
        ..valid_ca_params(true, false)
    }
    .validate()
    .is_err());
    assert!(CaStepParams {
        seasonal_temp_offset_c: f32::INFINITY,
        ..valid_ca_params(true, false)
    }
    .validate()
    .is_err());

    let valid_agent = AgentStepParams {
        tick_lo: 1,
        width: 64,
        height: 64,
        dt_days: 0.04,
        max_stride_tiles: 2.0,
        seed_lo: 42,
        wake_period: 16,
    };
    assert!(valid_agent.validate().is_ok());
    assert!(AgentStepParams {
        width: 0,
        ..valid_agent
    }
    .validate()
    .is_err());
    assert!(AgentStepParams {
        height: 0,
        ..valid_agent
    }
    .validate()
    .is_err());
    assert!(AgentStepParams {
        wake_period: 0,
        ..valid_agent
    }
    .validate()
    .is_err());
    assert!(AgentStepParams {
        dt_days: -0.1,
        ..valid_agent
    }
    .validate()
    .is_err());
    assert!(AgentStepParams {
        dt_days: f32::NAN,
        ..valid_agent
    }
    .validate()
    .is_err());
    assert!(AgentStepParams {
        max_stride_tiles: -1.0,
        ..valid_agent
    }
    .validate()
    .is_err());
    assert!(AgentStepParams {
        max_stride_tiles: f32::INFINITY,
        ..valid_agent
    }
    .validate()
    .is_err());
}

// ---------------------------------------------------------------------------
// 7. Hardware-optional GpuEngine::step_active_ca tests
// ---------------------------------------------------------------------------

#[test]
fn gpu_step_active_ca_rejects_invalid_inputs_without_fallback() {
    let Some(mut engine) = try_engine_or_skip("gpu_step_active_ca_rejects_invalid_inputs") else {
        return;
    };

    let (meta, base, state) = make_flat_chunk(50.0, 20.0);
    let mut out = vec![CaTileState::default(); CHUNK_TILES];
    let params = valid_ca_params(true, true);

    // Mismatched slice lengths
    assert!(engine
        .step_active_ca(&params, &[meta], &base[..CHUNK_TILES - 1], &state, &mut out)
        .is_err());
    assert!(engine
        .step_active_ca(&params, &[meta], &base, &state[..10], &mut out)
        .is_err());
    assert!(engine
        .step_active_ca(&params, &[meta], &base, &state, &mut out[..10])
        .is_err());

    // Neighbor slot out of bounds (chunk_count == 1, nb_e == 1)
    let mut bad_meta = meta;
    bad_meta.nb_e = 1;
    assert!(matches!(
        engine.step_active_ca(&params, &[bad_meta], &base, &state, &mut out),
        Err(GpuError::InvalidNeighborSlot {
            chunk_slot: 0,
            neighbor_slot: 1,
            chunk_count: 1,
        })
    ));

    // Non-finite seasonal temperature offset
    let bad_params = CaStepParams {
        seasonal_temp_offset_c: f32::NAN,
        ..params
    };
    assert!(engine
        .step_active_ca(&bad_params, &[meta], &base, &state, &mut out)
        .is_err());

    // Non-finite tile input
    let mut bad_state = state.clone();
    bad_state[0].temperature_c = f32::NAN;
    assert!(engine
        .step_active_ca(&params, &[meta], &base, &bad_state, &mut out)
        .is_err());

    // Empty slice batch rejected (no silent CPU fallback)
    let mut empty_out = Vec::new();
    assert!(engine
        .step_active_ca(&params, &[], &[], &[], &mut empty_out)
        .is_err());
}

#[test]
fn gpu_step_active_ca_executes_valid_stencil_and_day_peaks() {
    let Some(mut engine) = try_engine_or_skip("gpu_step_active_ca_executes_valid_stencil") else {
        return;
    };

    let (meta, base, mut state) = make_flat_chunk(50.0, 20.0);
    // Hot spot inside chunk to verify stencil diffusion and peak detection.
    let hot_idx = 16 * CHUNK_DIM + 16;
    state[hot_idx].temperature_c = 120.0;

    let mut out = vec![CaTileState::default(); CHUNK_TILES];
    let params = valid_ca_params(true, true);
    let output = engine
        .step_active_ca(&params, &[meta], &base, &state, &mut out)
        .expect("valid CA step should succeed");

    assert!(all_ca_tiles_finite(&out), "all CA output tiles must be finite");
    assert!(output.has_day_peaks, "is_day=true should populate day peaks");
    assert!(output.max_temp_c.is_finite());
    assert!(output.peak_pathogen.is_finite());
    assert!(
        output.max_temp_c > 20.0,
        "peak temperature should reflect the hot tile, got {}",
        output.max_temp_c
    );
}

// ---------------------------------------------------------------------------
// 8. Hardware-optional GpuEngine::step_agent_bodies tests
// ---------------------------------------------------------------------------

#[test]
fn gpu_step_agent_bodies_rejects_invalid_params_and_inputs() {
    let Some(mut engine) = try_engine_or_skip("gpu_step_agent_bodies_rejects_invalid") else {
        return;
    };

    let valid = AgentStepParams {
        tick_lo: 1,
        width: 64,
        height: 64,
        dt_days: 0.05,
        max_stride_tiles: 2.0,
        seed_lo: 123,
        wake_period: 8,
    };
    let mut agents = vec![make_healthy_agent(0, 10.0, 10.0, 0, 0)];
    let mut wakes = Vec::new();

    // 0x0 / 0-width / 0-height dimensions
    assert!(engine
        .step_agent_bodies(&AgentStepParams { width: 0, height: 0, ..valid }, &mut agents, &mut wakes)
        .is_err());
    assert!(engine
        .step_agent_bodies(&AgentStepParams { width: 0, ..valid }, &mut agents, &mut wakes)
        .is_err());
    assert!(engine
        .step_agent_bodies(&AgentStepParams { height: 0, ..valid }, &mut agents, &mut wakes)
        .is_err());

    // wake_period == 0
    assert!(engine
        .step_agent_bodies(&AgentStepParams { wake_period: 0, ..valid }, &mut agents, &mut wakes)
        .is_err());

    // Non-finite scalar params
    assert!(engine
        .step_agent_bodies(&AgentStepParams { dt_days: f32::NAN, ..valid }, &mut agents, &mut wakes)
        .is_err());
    assert!(engine
        .step_agent_bodies(
            &AgentStepParams {
                max_stride_tiles: f32::INFINITY,
                ..valid
            },
            &mut agents,
            &mut wakes
        )
        .is_err());
    assert!(engine
        .step_agent_bodies(&AgentStepParams { dt_days: -1.0, ..valid }, &mut agents, &mut wakes)
        .is_err());

    // Non-finite agent input field
    let mut bad_agents = vec![make_healthy_agent(0, 10.0, 10.0, 0, 0)];
    bad_agents[0].energy_kcal = f32::NAN;
    assert!(engine
        .step_agent_bodies(&valid, &mut bad_agents, &mut wakes)
        .is_err());
}

#[test]
fn gpu_step_agent_bodies_executes_and_emits_crisis_and_periodic_wakes() {
    let Some(mut engine) = try_engine_or_skip("gpu_step_agent_bodies_executes") else {
        return;
    };

    let wake_period = 10u32;
    let tick_lo = 10u32;

    // 0: healthy, wake_phase=1 -> (10 + 1) % 10 != 0 -> should NOT wake
    let healthy_quiet = make_healthy_agent(0, 10.0, 10.0, 0, 1);
    // 1: healthy, wake_phase=0 -> (10 + 0) % 10 == 0 -> periodic wake
    let healthy_periodic = make_healthy_agent(1, 20.0, 20.0, 0, 0);
    // 2: crisis (low energy < 0.32 * cap) -> crisis wake
    let mut crisis = make_healthy_agent(2, 30.0, 30.0, 0, 3);
    crisis.energy_kcal = 100.0;
    // 3: dead on integrity <= 0.0 -> clears alive bit and wakes once
    let mut dying = make_healthy_agent(3, 40.0, 40.0, 0, 5);
    dying.integrity = 0.0;

    let mut agents = vec![healthy_quiet, healthy_periodic, crisis, dying];
    // Pre-populate wake_out to ensure it is cleared on entry.
    let mut wake_out = vec![9999, 8888];

    let params = AgentStepParams {
        tick_lo,
        width: 64,
        height: 64,
        dt_days: 0.01,
        max_stride_tiles: 1.5,
        seed_lo: 7,
        wake_period,
    };

    let wake_count = engine
        .step_agent_bodies(&params, &mut agents, &mut wake_out)
        .expect("valid agent step should succeed");

    assert_eq!(wake_count, wake_out.len(), "returned count must match wake_out.len()");
    assert!(agents.iter().all(GpuHotAgent::all_fields_finite));
    assert!(!wake_out.contains(&9999), "wake_out must be cleared on entry");
    assert!(wake_out.contains(&1), "periodic agent should wake");
    assert!(wake_out.contains(&2), "crisis agent should wake");
    assert!(wake_out.contains(&3), "dying agent should wake");
    assert!(!agents[3].flags().is_alive(), "agent with integrity <= 0 must die");
    assert!(!wake_out.contains(&0), "quiet healthy agent should not wake");
}
