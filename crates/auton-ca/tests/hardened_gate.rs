//! targeted mutation-gap regression tests for auton-ca

use auton_ca::assembly::{
    AssemblyEnv, AssemblyNode, JointKind, StructuralAssembly,
};
use auton_ca::element::{BondPhase, Element, MatterComp, step_biochemistry};
use auton_ca::geometry::{PhysicalGeometry, apply_kinematic_force};
use auton_ca::grid::{ActiveChunk, BaseTileStrata, CHUNK_TILES, ChunkCoord, DirtySparseGrid};
use auton_ca::hpa::{PassabilitySpec, PortalError, PortalGraph};
use auton_core::{AssemblyId, TICKS_PER_HOUR, Tick};

fn make_assembly_id(idx: u32) -> AssemblyId {
    AssemblyId::try_new(idx, 1).expect("valid assembly id")
}

/// m4: anaerobic step_biochemistry reduces oxidation
#[test]
fn m4_anaerobic_biochemistry_reduces_oxidation() {
    let initial_ox = 0.6_f32;
    let mut comp = MatterComp::from_pairs(
        &[(Element::C, 40.0), (Element::H, 10.0), (Element::O, 30.0)],
        initial_ox,
        0.5,
        BondPhase::MolecularOrg,
    );

    let _out = step_biochemistry(&mut comp, 300.0, 0.7, true, 5.0);

    assert!(comp.oxidation.is_finite());
    assert!(
        comp.oxidation < initial_ox,
        "expected anaerobic fermentation to reduce oxidation below {initial_ox}, got {}",
        comp.oxidation
    );
}

/// m5: brittle materials chip under hard impact; ductile metals bend
#[test]
fn m5_kinematic_force_brittle_chips_vs_ductile_bends() {
    // brittle covalent silica (si + o)
    let mut brittle_comp = MatterComp::from_pairs(
        &[(Element::Si, 46.7), (Element::O, 53.3)],
        0.5,
        0.8,
        BondPhase::CovalentNetwork,
    );
    let mut brittle_geom = PhysicalGeometry::from_matter(&brittle_comp, 293.15);

    let brittle_out = apply_kinematic_force(
        &mut brittle_comp,
        &mut brittle_geom,
        9.0,
        40.0,
        1e-4,
        0.3,
        293.15,
    );
    assert!(
        brittle_out.fractured_chip_mass_kg > 0.0,
        "expected brittle target to fracture chips, got {brittle_out:?}"
    );
    assert!(brittle_out.chipped_matter.is_some());

    // ductile pure copper
    let mut ductile_comp = MatterComp::from_pairs(
        &[(Element::Cu, 100.0)],
        0.0,
        0.8,
        BondPhase::Metallic,
    );
    let mut ductile_geom = PhysicalGeometry::from_matter(&ductile_comp, 293.15);

    let ductile_out = apply_kinematic_force(
        &mut ductile_comp,
        &mut ductile_geom,
        9.0,
        40.0,
        1e-4,
        0.3,
        293.15,
    );
    assert_eq!(
        ductile_out.fractured_chip_mass_kg, 0.0,
        "expected ductile metal to deform without brittle chipping, got {ductile_out:?}"
    );
    assert!(ductile_out.chipped_matter.is_none());
}

/// m10: carnot efficiency bounds steam torque
#[test]
fn m10_step_si_carnot_efficiency_scales_with_boiler_temp() {
    let make_steam_assembly = |boiler_temp_k: f32| {
        let mut asm = StructuralAssembly::new(make_assembly_id(1), 0.0, 0.0, 10.0);
        let fluid = MatterComp::from_pairs(
            &[(Element::H, 100.0), (Element::O, 800.0)],
            0.0,
            0.0,
            BondPhase::Gas,
        );
        let shell_geom = PhysicalGeometry {
            volume_m3: 0.05,
            hollowness: 0.8,
            ..PhysicalGeometry::default()
        };
        let boiler = AssemblyNode {
            comp: MatterComp::from_pairs(&[(Element::Fe, 2000.0)], 0.0, 0.8, BondPhase::Metallic),
            geom: shell_geom,
            temp_k: boiler_temp_k,
            cavity_fluid: fluid,
            strain_m: 0.0,
        };
        let piston = AssemblyNode {
            comp: MatterComp::from_pairs(&[(Element::Fe, 1000.0)], 0.0, 0.8, BondPhase::Metallic),
            geom: PhysicalGeometry {
                volume_m3: 0.02,
                eccentricity: 0.5,
                hollowness: 0.5,
                ..PhysicalGeometry::default()
            },
            temp_k: 293.15,
            cavity_fluid: MatterComp::default(),
            strain_m: 0.0,
        };
        let a = asm.try_add_node(boiler).expect("add boiler");
        let b = asm.try_add_node(piston).expect("add piston");
        asm.try_bind(a, b, JointKind::SealedCavity, 0.2, 50_000.0)
            .expect("bind sealed cavity");
        asm.try_bind(a, b, JointKind::AxleHinge, 0.2, 50_000.0)
            .expect("bind axle");
        asm.rebuild_topology_cache();
        asm
    };

    let env = AssemblyEnv {
        ambient_temp_k: 293.15,
        solar_flux_w_m2: 0.0,
        ..AssemblyEnv::default()
    };

    let mut cold_asm = make_steam_assembly(400.0);
    let mut hot_asm = make_steam_assembly(800.0);

    let cold_rep = cold_asm.step_si(&env, 0.5);
    let hot_rep = hot_asm.step_si(&env, 0.5);

    assert!(
        hot_rep.thermal_torque_n_m > cold_rep.thermal_torque_n_m,
        "expected hotter boiler torque ({}) > cooler boiler torque ({}) [cold_p={}, hot_p={}, vol={}, area={}]",
        hot_rep.thermal_torque_n_m,
        cold_rep.thermal_torque_n_m,
        cold_rep.cavity_pressure_pa,
        hot_rep.cavity_pressure_pa,
        hot_asm.cache.sealed_cavity_vol_m3,
        hot_asm.cache.piston_area_m2,
    );
    assert!(
        cold_rep.thermal_torque_n_m > 0.0,
        "expected positive steam torque above ambient, got {}",
        cold_rep.thermal_torque_n_m
    );
    // torque scales super-linearly with pressure from carnot factor (sign flip clamps both to 0.85 -> 1.0x)
    let torque_ratio = hot_rep.thermal_torque_n_m / cold_rep.thermal_torque_n_m;
    let pressure_ratio = hot_rep.cavity_pressure_pa / cold_rep.cavity_pressure_pa;
    assert!(
        torque_ratio > pressure_ratio * 1.5,
        "expected torque_ratio ({torque_ratio}) > 1.5 * pressure_ratio ({pressure_ratio}) from Carnot scaling"
    );
}

/// m11: flexible tether snaps above 5000 n
#[test]
fn m11_step_si_flexible_tether_snaps_above_5000_n() {
    let mut asm = StructuralAssembly::new(make_assembly_id(2), 0.0, 0.0, 10.0);
    let node_a = AssemblyNode {
        comp: MatterComp::from_pairs(&[(Element::Fe, 500.0)], 0.0, 0.8, BondPhase::Metallic),
        ..AssemblyNode::default()
    };
    let node_b = AssemblyNode {
        comp: MatterComp::from_pairs(&[(Element::Fe, 500.0)], 0.0, 0.8, BondPhase::Metallic),
        ..AssemblyNode::default()
    };
    let a = asm.try_add_node(node_a).expect("add node a");
    let b = asm.try_add_node(node_b).expect("add node b");
    // 20,000 n/m * 0.5 m = 10,000 n (> 5,000 n snap threshold)
    asm.try_bind(a, b, JointKind::FlexibleTether, 1.0, 20_000.0)
        .expect("bind tether");
    asm.rebuild_topology_cache();

    let env = AssemblyEnv {
        tether_stretch_m: 0.5,
        ..AssemblyEnv::default()
    };

    let rep = asm.step_si(&env, 0.1);
    assert!(
        rep.max_tether_tension_n > 5_000.0,
        "expected tension > 5000 N, got {}",
        rep.max_tether_tension_n
    );
    assert!(
        rep.tethers_snapped >= 1 && asm.joints[0].snapped,
        "expected flexible tether to snap under overload (snapped={}, count={})",
        asm.joints[0].snapped,
        rep.tethers_snapped
    );
}

/// m12: subnormal f16 river discharge decodes to finite positive values
#[test]
fn m12_base_tile_strata_river_f16_subnormal_decoding() {
    let min_sub = BaseTileStrata {
        river_f16: 0x0001,
        ..BaseTileStrata::default()
    };
    let d_min = min_sub.river_discharge();
    assert!(d_min.is_finite() && d_min > 0.0, "got {d_min}");
    assert!((d_min - (1.0 / 16_777_216.0)).abs() < 1e-12);

    let max_sub = BaseTileStrata {
        river_f16: 0x03FF,
        ..BaseTileStrata::default()
    };
    let d_max = max_sub.river_discharge();
    assert!(d_max.is_finite() && d_max > d_min, "got {d_max}");
    assert!((d_max - (1023.0 / 16_777_216.0)).abs() < 1e-10);
}

/// m14: hourly physics sterilizes pathogen load above 65 c
#[test]
fn m14_step_active_physics_sterilizes_hot_pathogens() {
    let make_grid = |temp_c: f32| {
        let mut grid = DirtySparseGrid::try_new(32, 32).expect("valid 32x32 grid");
        let base_tile = BaseTileStrata::pack(
            10.0,
            0.0,
            0.0,
            temp_c,
            0.5,
            0.5,
            1,
            1,
            1,
            [1; 8],
        );
        grid.base.fill_all(|t| *t = base_tile);
        let chunk = grid.wake_chunk(ChunkCoord { cx: 0, cy: 0 });
        let li = ActiveChunk::idx(16, 16);
        chunk.hot.temperature_c.fill(temp_c);
        chunk.hot.pathogen_load[li] = 0.5;
        grid
    };

    let mut hot_grid = make_grid(80.0);
    let mut cool_grid = make_grid(20.0);

    let hour_tick = Tick::new(TICKS_PER_HOUR);
    hot_grid.step_active_physics(hour_tick, false);
    cool_grid.step_active_physics(hour_tick, false);

    let li = ActiveChunk::idx(16, 16);
    let hot_p = hot_grid.active_chunks[0]
        .as_ref()
        .expect("hot chunk active")
        .hot
        .pathogen_load[li];
    let cool_p = cool_grid.active_chunks[0]
        .as_ref()
        .expect("cool chunk active")
        .hot
        .pathogen_load[li];

    assert!(
        hot_p < cool_p * 0.6,
        "expected hot tile (80 C) pathogen load ({hot_p}) to sterilize sharply below cool tile (20 C) ({cool_p})"
    );
}

/// m15: east-west cliff above max_border_step_m blocks border portal
#[test]
fn m15_hpa_east_cliff_blocks_border_portal() {
    let mut grid = DirtySparseGrid::try_new(64, 32).expect("valid 64x32 grid");
    let low_tile = BaseTileStrata::pack(10.0, 0.0, 0.0, 15.0, 0.3, 0.5, 1, 1, 1, [1; 8]);
    let high_tile = BaseTileStrata::pack(60.0, 0.0, 0.0, 15.0, 0.3, 0.5, 1, 1, 1, [1; 8]);
    grid.base.set_chunk(0, 0, [low_tile; CHUNK_TILES]);
    grid.base.set_chunk(1, 0, [high_tile; CHUNK_TILES]);

    let spec = PassabilitySpec {
        min_elev_m: 0.0,
        max_elev_m: 100.0,
        max_water_depth_m: 2.0,
        max_wall_height_m: 2.0,
        max_border_step_m: 10.0,
    };
    let graph = PortalGraph::build_with_spec(&grid, spec, 42).expect("valid graph");
    let west = ChunkCoord { cx: 0, cy: 0 };
    let east = ChunkCoord { cx: 1, cy: 0 };

    assert!(
        !graph.has_direct_portal(west, east),
        "expected no direct east portal across 50 m cliff (limit 10 m)"
    );
    assert_eq!(
        graph.next_chunk_step(west, east).expect("valid query"),
        None,
        "expected unreachable east chunk across 50 m cliff"
    );
}

/// m16: inverted elevation bounds rejected
#[test]
fn m16_hpa_rejects_inverted_elevation_bounds() {
    let grid = DirtySparseGrid::try_new(32, 32).expect("valid 32x32 grid");
    let bad_spec = PassabilitySpec {
        min_elev_m: 100.0,
        max_elev_m: 50.0,
        ..PassabilitySpec::default()
    };

    let res = PortalGraph::build_with_spec(&grid, bad_spec, 1);
    assert!(matches!(res, Err(PortalError::InvalidPassabilitySpec)));
}
