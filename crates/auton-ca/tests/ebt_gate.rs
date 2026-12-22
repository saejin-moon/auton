//! Blind example-based tests (Stage 1A) for `auton-ca`.
//!
//! Derived strictly from `specs/auton-ca/SPEC.md` and `crates/auton-ca/src/lib.rs`.

use auton_ca::assembly::{
    AIR_DENSITY_KG_M3, AssemblyEnv, AssemblyError, AssemblyJoint, AssemblyNode,
    FARADAY_C_MOL, GAS_CONSTANT_R, GRAVITY_M_S2, JointKind, MAX_ASSEMBLY_JOINTS,
    MAX_ASSEMBLY_NODES, StructuralAssembly, WATER_DENSITY_KG_M3,
};
use auton_ca::ecology::{FaunaCohort, pathogen_exposure_risk};
use auton_ca::element::{
    BondPhase, ELEMENT_COUNT, ELEMENT_TABLE, Element, ElementError, MatterComp,
    react_matter_pair, step_biochemistry, stratum_hardness,
};
use auton_ca::geometry::{PhysicalGeometry, PhysicalMark, apply_kinematic_force};
use auton_ca::grid::{
    BaseTileStrata, CHUNK_DIM, CHUNK_TILES, ChunkCoord, DirtySparseGrid, GridError, HotTilePlanes,
    MAX_CHUNK_MARKS, TilePos, base_biome_roughness,
};
use auton_ca::hpa::{AStarScratch, PassabilitySpec, PortalError, PortalGraph};
use auton_core::{AssemblyId, DetRng};

fn make_assembly_id(idx: u32, generation: u32) -> AssemblyId {
    AssemblyId::try_new(idx, generation).expect("valid AssemblyId")
}

fn make_iron_node(grams: f32) -> AssemblyNode {
    AssemblyNode {
        comp: MatterComp::from_pairs(&[(Element::Fe, grams)], 0.0, 0.8, BondPhase::Metallic),
        geom: PhysicalGeometry::default(),
        temp_k: 293.15,
        cavity_fluid: MatterComp::default(),
        strain_m: 0.0,
    }
}

fn make_flat_land_grid(chunks_x: u16, chunks_y: u16, elev_m: f32) -> DirtySparseGrid {
    let width = chunks_x * CHUNK_DIM as u16;
    let height = chunks_y * CHUNK_DIM as u16;
    let mut grid = DirtySparseGrid::try_new(width, height).expect("valid grid dimensions");
    grid.base.fill_all(|tile| {
        *tile = BaseTileStrata::pack(
            elev_m,
            0.0,
            0.5,
            20.0,
            0.3,
            0.5,
            1,
            2,
            0,
            [1, 2, 3, 4, 5, 6, 7, 8],
        );
    });
    grid
}

// ============================================================================
// 1. Byte Layout & Constants
// ============================================================================

#[test]
fn byte_layouts_and_constants_match_spec() {
    assert_eq!(core::mem::size_of::<MatterComp>(), 40);
    assert_eq!(core::mem::size_of::<PhysicalMark>(), 16);
    assert_eq!(core::mem::size_of::<BaseTileStrata>(), 20);
    assert_eq!(core::mem::size_of::<HotTilePlanes>(), 32_768);
    assert_eq!(core::mem::align_of::<HotTilePlanes>(), 32);

    assert_eq!(CHUNK_DIM, 32);
    assert_eq!(CHUNK_TILES, 1024);
    assert_eq!(MAX_CHUNK_MARKS, 64);

    assert_eq!(ELEMENT_COUNT, 24);
    assert_eq!(ELEMENT_TABLE.len(), 24);
    assert_eq!(Element::EMPTY, u8::MAX);

    assert_eq!(MAX_ASSEMBLY_NODES, 64);
    assert_eq!(MAX_ASSEMBLY_JOINTS, 128);
    assert!((GRAVITY_M_S2 - 9.80665).abs() < 1e-5);
    assert!((AIR_DENSITY_KG_M3 - 1.225).abs() < 1e-5);
    assert!((WATER_DENSITY_KG_M3 - 1000.0).abs() < 1e-5);
    assert!((GAS_CONSTANT_R - 8.31446).abs() < 1e-5);
    assert!((FARADAY_C_MOL - 96_485.33).abs() < 1e-2);
}

// ============================================================================
// 2. `element`
// ============================================================================

#[test]
fn element_try_add_rejects_invalid_id_non_finite_negative_and_overflow() {
    let mut comp = MatterComp::default();

    // Invalid element ID
    assert_eq!(
        comp.try_add_element(ELEMENT_COUNT as u8, 10.0),
        Err(ElementError::InvalidElementId {
            id: ELEMENT_COUNT as u8
        })
    );
    assert_eq!(
        comp.try_add_element(Element::EMPTY, 5.0),
        Err(ElementError::InvalidElementId { id: Element::EMPTY })
    );

    // NaN / Inf / negative rejected without poisoning grams
    assert!(comp.try_add_element(Element::Fe as u8, f32::NAN).is_err());
    assert!(comp.try_add_element(Element::Fe as u8, f32::INFINITY).is_err());
    assert!(comp.try_add_element(Element::Fe as u8, f32::NEG_INFINITY).is_err());
    assert!(comp.try_add_element(Element::Fe as u8, -1.0).is_err());
    assert_eq!(comp.total_grams(), 0.0);

    // Fill all 6 distinct slots
    let six = [
        Element::H,
        Element::C,
        Element::N,
        Element::O,
        Element::Fe,
        Element::Cu,
    ];
    for el in six {
        comp.try_add_element(el as u8, 10.0)
            .expect("slot should be available");
    }
    assert!((comp.total_grams() - 60.0).abs() < 1e-4);
    assert!((comp.mass_kg() - 0.06).abs() < 1e-6);

    // Adding to an existing element still succeeds
    comp.try_add_element(Element::Fe as u8, 5.0)
        .expect("existing slot accepts more mass");
    assert!((comp.element_grams(Element::Fe) - 15.0).abs() < 1e-4);

    // Adding a 7th distinct element overflows the 6-slot table
    assert_eq!(
        comp.try_add_element(Element::Sn as u8, 1.0),
        Err(ElementError::SlotTableFull)
    );
    assert!((comp.total_grams() - 65.0).abs() < 1e-4);
}

#[test]
fn element_take_fraction_and_stratum_hardness() {
    let mut comp = MatterComp::from_pairs(
        &[(Element::Cu, 88.0), (Element::Sn, 12.0)],
        0.0,
        0.9,
        BondPhase::Metallic,
    );
    assert!((comp.element_fraction(Element::Cu) - 0.88).abs() < 1e-4);
    assert!((comp.element_fraction(Element::Sn) - 0.12).abs() < 1e-4);

    let taken = comp.take_element(Element::Sn, 5.0);
    assert!((taken - 5.0).abs() < 1e-4);
    assert!((comp.element_grams(Element::Sn) - 7.0).abs() < 1e-4);

    let over_taken = comp.take_element(Element::Sn, 100.0);
    assert!((over_taken - 7.0).abs() < 1e-4);
    assert_eq!(comp.element_grams(Element::Sn), 0.0);

    assert!(stratum_hardness(2) > stratum_hardness(1));
    assert!(stratum_hardness(200).is_finite());
}

#[test]
fn element_react_matter_pair_conserves_mass_and_respects_ellingham() {
    // Exothermic carbon combustion
    let mut fuel = MatterComp::from_pairs(&[(Element::C, 50.0)], 0.0, 0.5, BondPhase::MolecularOrg);
    let mut air = MatterComp::from_pairs(&[(Element::O, 100.0)], 0.0, 0.0, BondPhase::Gas);
    let c_before = fuel.element_grams(Element::C) + air.element_grams(Element::C);
    let o_before = fuel.element_grams(Element::O) + air.element_grams(Element::O);

    let out = react_matter_pair(&mut fuel, &mut air, 1100.0, 0.0, 100.0, 1.0);
    let c_after = fuel.element_grams(Element::C)
        + air.element_grams(Element::C)
        + out.gas_evolved.element_grams(Element::C);
    let o_after = fuel.element_grams(Element::O)
        + air.element_grams(Element::O)
        + out.gas_evolved.element_grams(Element::O);

    assert!(out.net_heat_j.is_finite());
    assert!((c_before - c_after).abs() < 1e-3, "C not conserved: {c_before} vs {c_after}");
    assert!((o_before - o_after).abs() < 1e-3, "O not conserved: {o_before} vs {o_after}");

    // Al2O3 resists carbon thermal reduction at 1550 K
    let mut alumina = MatterComp::from_pairs(
        &[(Element::Al, 54.0), (Element::O, 48.0)],
        1.0,
        0.9,
        BondPhase::CovalentNetwork,
    );
    let mut carbon = MatterComp::from_pairs(&[(Element::C, 30.0)], 0.0, 0.5, BondPhase::CovalentNetwork);
    let ox_before = alumina.oxidation;
    let _ = react_matter_pair(&mut alumina, &mut carbon, 1550.0, 0.0, 0.0, 10.0);
    assert!((alumina.oxidation - ox_before).abs() < 1e-5);

    // Al2O3 reduces electrolytically at 4.5 V and 1250 K
    let mut alumina_e = MatterComp::from_pairs(
        &[(Element::Al, 54.0), (Element::O, 48.0)],
        1.0,
        0.9,
        BondPhase::IonicBrine,
    );
    let mut inert = MatterComp::default();
    let _ = react_matter_pair(&mut alumina_e, &mut inert, 1250.0, 4.5, 0.0, 10.0);
    assert!(alumina_e.oxidation < ox_before);
}

#[test]
fn element_step_biochemistry_fermentation_vs_putrefaction_and_nan_safety() {
    let base_org = MatterComp::from_pairs(
        &[
            (Element::C, 40.0),
            (Element::H, 8.0),
            (Element::O, 40.0),
            (Element::N, 12.0),
        ],
        0.1,
        0.5,
        BondPhase::MolecularOrg,
    );

    let mut fermented = base_org;
    let mut spoiled = base_org;
    let out_f = step_biochemistry(&mut fermented, 300.0, 0.6, true, 8.0);
    let out_s = step_biochemistry(&mut spoiled, 300.0, 0.6, false, 8.0);

    assert!(out_f.heat_j.is_finite());
    assert!(out_s.heat_j.is_finite());

    let props_f = fermented.derive_props(300.0);
    let props_s = spoiled.derive_props(300.0);
    assert!(
        props_s.toxicity > props_f.toxicity + 0.15,
        "expected spoiled toxicity {} > fermented {} + 0.15",
        props_s.toxicity,
        props_f.toxicity
    );
    assert!(props_s.edible_kcal_per_kg <= props_f.edible_kcal_per_kg);

    // NaN inputs must not poison state or panic
    let mut nan_test = base_org;
    let out_nan = step_biochemistry(&mut nan_test, f32::NAN, f32::NAN, false, f32::NAN);
    assert!(out_nan.heat_j.is_finite());
    assert!(nan_test.oxidation.is_finite());
    assert!(nan_test.total_grams().is_finite());
}

// ============================================================================
// 3. `geometry`
// ============================================================================

#[test]
fn geometry_apply_kinematic_force_edge_cases_and_mass_conservation() {
    let mut comp = MatterComp::from_pairs(
        &[(Element::Si, 50.0), (Element::O, 50.0)],
        0.0,
        0.9,
        BondPhase::CovalentNetwork,
    );
    let mut geom = PhysicalGeometry::from_matter(&comp, 293.15);
    assert!(geom.characteristic_length_m().is_finite());
    assert!(geom.planform_area_m2().is_finite());
    assert!(geom.rolling_resistance_coeff(0.5).is_finite());
    assert!(geom.aero_lift_coeff(0.1).is_finite());

    // Zero impulse: no deformation or fracture
    let zero_out = apply_kinematic_force(&mut comp, &mut geom, 7.0, 0.0, 1e-4, 0.5, 293.15);
    assert!(!zero_out.deformed);
    assert_eq!(zero_out.fractured_chip_mass_kg, 0.0);
    assert!(zero_out.chipped_matter.is_none());

    // NaN impulse / NaN hardness: no panic, finite outputs
    let nan_out = apply_kinematic_force(&mut comp, &mut geom, f32::NAN, f32::NAN, 1e-4, 0.5, 293.15);
    assert!(nan_out.heat_generated_j.is_finite());
    assert!(nan_out.spark_temp_k.is_finite());
    assert!(comp.total_grams().is_finite());

    // Hard glancing strike on brittle silica -> spark + conserved chip mass
    let init_g = comp.total_grams();
    let strike = apply_kinematic_force(&mut comp, &mut geom, 7.0, 20.0, 1e-5, 0.5, 293.15);
    let chip_g = strike.chipped_matter.map_or(0.0, |c| c.total_grams());
    assert!(
        (comp.total_grams() + chip_g - init_g).abs() < 1e-3,
        "mass not conserved on fracture"
    );
    assert!(strike.spark_temp_k > 650.0, "expected spark > 650 K, got {}", strike.spark_temp_k);
}

#[test]
fn geometry_physical_mark_weathering_and_nan_safety() {
    let mut mud = PhysicalMark::create(10, 10, 0xABCD, 0.6);
    let mut stone = PhysicalMark::create(10, 10, 0xABCD, 6.5);

    let mud_alive = mud.step_weathering(0.6, 30.0);
    let stone_alive = stone.step_weathering(0.6, 30.0);

    assert!(
        !mud_alive || mud.intensity() < 0.05,
        "mud mark should decay to < 0.05, got {}",
        mud.intensity()
    );
    assert!(
        stone_alive && stone.intensity() > 0.90,
        "stone mark should retain > 0.90, got {}",
        stone.intensity()
    );

    // NaN and negative dt_days must not resurrect a mark
    let before = stone.intensity_q;
    let _ = stone.step_weathering(0.5, f32::NAN);
    assert!(stone.intensity_q <= before);
    let _ = stone.step_weathering(0.5, -10.0);
    assert!(stone.intensity_q <= before);
}

// ============================================================================
// 4. `ecology`
// ============================================================================

#[test]
fn ecology_fauna_cohort_deterministic_and_harvest_floor() {
    let base = FaunaCohort {
        species_id: 1,
        x: 5,
        y: 7,
        count: 10,
        carrying_cap: 100,
        flight_response: 0.4,
        caloric_yield: 500.0,
        body_mass_kg: 12.0,
    };

    let mut a = base;
    let mut b = base;
    let mut rng_a = DetRng::new(0x1234_5678, 0, 1);
    let mut rng_b = DetRng::new(0x1234_5678, 0, 1);
    for _ in 0..10 {
        a.step_daily(&mut rng_a);
        b.step_daily(&mut rng_b);
    }
    assert_eq!(a.count, b.count);
    assert!(a.count >= 1 && a.count <= a.carrying_cap);

    // Harvest never drops cohort below count == 1
    let mut pair = FaunaCohort { count: 2, ..base };
    let harvested = pair.harvest_one().expect("count 2 should allow harvesting 1");
    assert!(harvested.0 > 0.0);
    assert!(harvested.1.total_grams() > 0.0);
    assert_eq!(pair.count, 1);
    assert!(pair.harvest_one().is_none());
    assert_eq!(pair.count, 1);
}

#[test]
fn ecology_pathogen_exposure_risk_bounds() {
    assert_eq!(pathogen_exposure_risk(0.0, 0.5, false), 0.0);
    assert_eq!(pathogen_exposure_risk(0.005, 0.5, false), 0.0);
    assert_eq!(pathogen_exposure_risk(f32::NAN, 0.5, false), 0.0);
    assert_eq!(pathogen_exposure_risk(f32::INFINITY, 0.5, false), 0.0);
    assert_eq!(pathogen_exposure_risk(1.0, 0.0, true), 0.0);

    let hi = pathogen_exposure_risk(10.0, 0.0, false);
    assert!((0.0..=0.5).contains(&hi), "risk out of [0.0, 0.5]: {hi}");
    let mid = pathogen_exposure_risk(0.5, 0.5, false);
    assert!((0.0..=0.5).contains(&mid), "risk out of [0.0, 0.5]: {mid}");
}

// ============================================================================
// 5. `assembly`
// ============================================================================

#[test]
fn assembly_try_add_node_try_bind_and_validate() {
    let mut asm = StructuralAssembly::new(make_assembly_id(0, 1), 0.0, 0.0, 10.0);
    let n0 = asm.try_add_node(make_iron_node(500.0)).expect("add n0");
    let n1 = asm.try_add_node(make_iron_node(500.0)).expect("add n1");
    assert_eq!((n0, n1), (0, 1));

    // Invalid binds
    assert!(matches!(
        asm.try_bind(0, 0, JointKind::Rigid, 1.0, 100.0),
        Err(AssemblyError::SelfLoopJoint { index: 0 })
    ));
    assert!(matches!(
        asm.try_bind(0, 99, JointKind::Rigid, 1.0, 100.0),
        Err(AssemblyError::InvalidNodeIndex { index: 99 })
    ));
    assert!(matches!(
        asm.try_bind(0, 1, JointKind::Rigid, f32::NAN, 100.0),
        Err(AssemblyError::NonFiniteParameter(_))
    ));
    assert!(matches!(
        asm.try_bind(0, 1, JointKind::Rigid, 1.0, f32::NAN),
        Err(AssemblyError::NonFiniteParameter(_))
    ));

    asm.try_bind(n0, n1, JointKind::Rigid, 1.0, 1000.0)
        .expect("valid bind");
    asm.validate().expect("valid assembly");

    // Mutate to invalid joint index -> validate rejects
    asm.joints.push(AssemblyJoint {
        a: 0,
        b: 20,
        kind: JointKind::Rigid,
        rest_length_m: 1.0,
        stiffness_n_m: 100.0,
        gap_closed: false,
        snapped: false,
    });
    assert!(asm.validate().is_err());
    asm.joints.pop();

    // Mutate to NaN coord -> validate rejects
    asm.x_m = f32::NAN;
    assert!(asm.validate().is_err());
    asm.x_m = 0.0;

    // Fill to MAX_ASSEMBLY_NODES then reject overflow
    while asm.nodes.len() < MAX_ASSEMBLY_NODES {
        asm.try_add_node(make_iron_node(10.0))
            .expect("within capacity");
    }
    assert_eq!(
        asm.try_add_node(make_iron_node(10.0)),
        Err(AssemblyError::NodeCapacityExceeded)
    );

    // Oversized joints vector rejected by validate()
    let mut many_joints = StructuralAssembly::new(make_assembly_id(1, 1), 0.0, 0.0, 0.0);
    many_joints.try_add_node(make_iron_node(10.0)).unwrap();
    many_joints.try_add_node(make_iron_node(10.0)).unwrap();
    for _ in 0..MAX_ASSEMBLY_JOINTS {
        many_joints
            .try_bind(0, 1, JointKind::Rigid, 1.0, 100.0)
            .unwrap();
    }
    assert_eq!(
        many_joints.try_bind(0, 1, JointKind::Rigid, 1.0, 100.0),
        Err(AssemblyError::JointCapacityExceeded)
    );
}

#[test]
fn assembly_step_si_stays_finite_with_clean_and_nan_env() {
    let mut asm = StructuralAssembly::new(make_assembly_id(0, 1), 0.0, 0.0, 10.0);
    asm.try_add_node(make_iron_node(2000.0)).unwrap();
    asm.rebuild_topology_cache();

    let report = asm.step_si(&AssemblyEnv::default(), 1.0);
    assert!(report.cavity_pressure_pa.is_finite());
    assert!(report.joule_heat_w.is_finite());
    assert!(report.buoyant_force_n.is_finite());
    assert!(report.drag_force_n.is_finite());
    assert!(report.lift_force_n.is_finite());
    assert!(asm.x_m.is_finite() && asm.y_m.is_finite() && asm.z_m.is_finite());

    let bad_env = AssemblyEnv {
        wind_speed_m_s: f32::NAN,
        water_flow_m_s: f32::INFINITY,
        external_thrust_n: f32::NAN,
        ..AssemblyEnv::default()
    };
    let bad_report = asm.step_si(&bad_env, 1.0);
    assert!(bad_report.drag_force_n.is_finite());
    assert!(asm.x_m.is_finite() && asm.y_m.is_finite() && asm.z_m.is_finite());
}

// ============================================================================
// 6. `grid`
// ============================================================================

#[test]
fn grid_try_new_rejects_zero_and_unaligned_dims_and_validate_works() {
    assert!(matches!(
        DirtySparseGrid::try_new(0, 32),
        Err(GridError::InvalidDimensions { .. })
    ));
    assert!(matches!(
        DirtySparseGrid::try_new(32, 0),
        Err(GridError::InvalidDimensions { .. })
    ));
    assert!(matches!(
        DirtySparseGrid::try_new(0, 0),
        Err(GridError::InvalidDimensions { .. })
    ));
    assert!(matches!(
        DirtySparseGrid::try_new(31, 32),
        Err(GridError::InvalidDimensions { .. })
    ));
    assert!(matches!(
        DirtySparseGrid::try_new(32, 33),
        Err(GridError::InvalidDimensions { .. })
    ));

    let mut grid = DirtySparseGrid::try_new(64, 64).expect("aligned 64x64 grid");
    grid.validate().expect("fresh grid must be valid");

    // Corrupt bitmask length -> validate catches it
    grid.active_physics_bitmask.push(0);
    assert!(grid.validate().is_err());
    grid.active_physics_bitmask.pop();

    // Corrupt marks with out-of-bounds tile -> validate catches it
    grid.marks.insert(
        ChunkCoord { cx: 0, cy: 0 },
        vec![PhysicalMark::create(999, 999, 1, 2.0)],
    );
    assert!(grid.validate().is_err());
}

#[test]
fn grid_try_get_excavate_mark_strata_and_roughness() {
    let mut grid = make_flat_land_grid(2, 2, 20.0);

    // Strata 5-bit round trip
    let tile = grid.base.try_get(3, 4).expect("in-bounds tile");
    assert_eq!(tile.strata_layers(), [1, 2, 3, 4, 5, 6, 7, 8]);

    // OOB try_get
    assert!(matches!(
        grid.base.try_get(64, 0),
        Err(GridError::TileOutOfBounds { x: 64, y: 0 })
    ));
    assert!(matches!(
        grid.base.try_get(0, 64),
        Err(GridError::TileOutOfBounds { x: 0, y: 64 })
    ));

    // Excavate in-bounds lowers effective elevation; OOB errors
    let elev_before = grid.effective_elevation_m(5, 5);
    let _mineral = grid
        .excavate_tile(TilePos { x: 5, y: 5 }, 2.0)
        .expect("in-bounds excavate");
    assert!(grid.effective_elevation_m(5, 5) < elev_before);
    assert!(matches!(
        grid.excavate_tile(TilePos { x: 64, y: 5 }, 1.0),
        Err(GridError::TileOutOfBounds { .. })
    ));

    // Add physical mark in-bounds vs OOB
    grid.add_physical_mark(PhysicalMark::create(10, 10, 42, 3.0))
        .expect("in-bounds mark");
    assert!(matches!(
        grid.add_physical_mark(PhysicalMark::create(64, 10, 42, 3.0)),
        Err(GridError::TileOutOfBounds { .. })
    ));

    // Base biome roughness finite and non-negative
    for biome_id in 0..=15 {
        let r = base_biome_roughness(biome_id);
        assert!(r.is_finite() && r >= 0.0, "bad roughness {r} for biome {biome_id}");
    }
}

// ============================================================================
// 7. `hpa`
// ============================================================================

#[test]
fn hpa_build_with_spec_uid_flush_dirty_preserves_spec_and_pathing() {
    let mut grid = make_flat_land_grid(4, 1, 20.0);
    let custom_spec = PassabilitySpec {
        min_elev_m: 0.0,
        max_elev_m: 50.0,
        max_water_depth_m: 0.5,
        max_wall_height_m: 1.0,
        max_border_step_m: 10.0,
    };

    let mut graph = PortalGraph::build_with_spec(&grid, custom_spec, 0xCAFE_BABE)
        .expect("build portal graph");
    assert_eq!(graph.runtime_uid, 0xCAFE_BABE);
    assert_eq!(graph.spec, custom_spec);

    let mut scratch = AStarScratch::default();
    let start = ChunkCoord { cx: 0, cy: 0 };
    let goal = ChunkCoord { cx: 3, cy: 0 };
    let first_step = graph
        .next_chunk_step_with_scratch(start, goal, &mut scratch)
        .expect("valid query")
        .expect("path should exist");
    assert_eq!(first_step, ChunkCoord { cx: 1, cy: 0 });

    // Raise chunk (2, 0) to 80 m (> custom_spec.max_elev_m == 50, < default 175)
    for lx in 0..CHUNK_DIM {
        for ly in 0..CHUNK_DIM {
            grid.base.update_tile(2 * CHUNK_DIM + lx, ly, |t| {
                t.set_elevation_m(80.0);
            });
        }
    }
    graph.mark_dirty(ChunkCoord { cx: 2, cy: 0 });
    graph.flush_dirty(&grid);

    // flush_dirty must preserve custom_spec, making (3, 0) unreachable
    assert_eq!(graph.spec, custom_spec);
    let after_wall = graph
        .next_chunk_step_with_scratch(start, goal, &mut scratch)
        .expect("valid query after wall");
    assert_eq!(after_wall, None);

    // Out-of-bounds query returns PortalError::ChunkOutOfBounds
    assert!(matches!(
        graph.next_chunk_step_with_scratch(start, ChunkCoord { cx: 9, cy: 0 }, &mut scratch),
        Err(PortalError::ChunkOutOfBounds { .. })
    ));
}
