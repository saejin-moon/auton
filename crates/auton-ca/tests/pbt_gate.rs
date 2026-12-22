//! Stage 1B Blind Property-Based Test Gate for `auton-ca`.
//!
//! Encodes specification invariants from `specs/auton-ca/SPEC.md` and the
//! locked public facade in `crates/auton-ca/src/lib.rs`.
//!
//! RNG Isolation Rule: every comparative branch creates a fresh `DetRng` from
//! the same seed rather than sharing a mutable RNG handle.

use auton_ca::assembly::{
    AssemblyEnv, AssemblyError, AssemblyId, AssemblyNode, JointKind, MAX_ASSEMBLY_JOINTS,
    MAX_ASSEMBLY_NODES, StructuralAssembly,
};
use auton_ca::ecology::{FaunaCohort, pathogen_exposure_risk};
use auton_ca::element::{
    BondPhase, ELEMENT_COUNT, Element, ElementError, MatterComp, react_matter_pair,
    step_biochemistry, stratum_hardness,
};
use auton_ca::geometry::{PhysicalGeometry, PhysicalMark, apply_kinematic_force};
use auton_ca::grid::{BaseTileStrata, CHUNK_DIM, ChunkCoord, DirtySparseGrid, TilePos};
use auton_ca::hpa::{AStarScratch, PassabilitySpec, PortalError, PortalGraph};
use auton_core::{DetRng, Tick};
use proptest::prelude::*;

// ---------------------------------------------------------------------------
// Strategies
// ---------------------------------------------------------------------------

fn arb_bond_phase() -> impl Strategy<Value = BondPhase> {
    prop_oneof![
        Just(BondPhase::Metallic),
        Just(BondPhase::IonicBrine),
        Just(BondPhase::CovalentNetwork),
        Just(BondPhase::MolecularOrg),
        Just(BondPhase::Gas),
    ]
}

fn arb_element_id() -> impl Strategy<Value = u8> {
    0u8..(ELEMENT_COUNT as u8)
}

fn arb_invalid_element_id() -> impl Strategy<Value = u8> {
    (ELEMENT_COUNT as u8)..=u8::MAX
}

fn arb_finite_grams() -> impl Strategy<Value = f32> {
    0.0f32..5_000.0f32
}

fn arb_positive_grams() -> impl Strategy<Value = f32> {
    0.001f32..1_000.0f32
}

fn arb_adversarial_f32() -> impl Strategy<Value = f32> {
    prop_oneof![
        -1.0e6f32..1.0e6f32,
        -1.0f32..1.0f32,
        Just(0.0f32),
        Just(-0.0f32),
        Just(f32::MIN_POSITIVE),
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
    ]
}

fn arb_valid_matter_comp() -> impl Strategy<Value = MatterComp> {
    (
        prop::collection::vec((arb_element_id(), arb_positive_grams()), 0..=6),
        0.0f32..1.0f32,
        0.0f32..1.0f32,
        arb_bond_phase(),
    )
        .prop_map(|(pairs, oxidation, order, bond)| {
            let mut comp = MatterComp {
                oxidation,
                order,
                bond,
                ..MatterComp::default()
            };
            for (id, g) in pairs {
                let _ = comp.try_add_element(id, g);
            }
            comp
        })
}

fn arb_valid_geometry() -> impl Strategy<Value = PhysicalGeometry> {
    (
        1.0e-6f32..2.0f32,
        0.0f32..1.0f32,
        0.0f32..1.0f32,
        0.0f32..0.95f32,
        1.0e-5f32..0.5f32,
        0.0f32..0.95f32,
        0.0f32..1.0f32,
        0.0f32..1.0f32,
    )
        .prop_map(
            |(
                volume_m3,
                eccentricity,
                curvature,
                hollowness,
                edge_radius_m,
                porosity,
                helicity,
                anisotropic_tensile,
            )| PhysicalGeometry {
                volume_m3,
                eccentricity,
                curvature,
                hollowness,
                edge_radius_m,
                porosity,
                helicity,
                anisotropic_tensile,
            },
        )
}

fn arb_joint_kind() -> impl Strategy<Value = JointKind> {
    prop_oneof![
        Just(JointKind::Rigid),
        Just(JointKind::AxleHinge),
        Just(JointKind::FlexibleTether),
        Just(JointKind::SealedCavity),
        Just(JointKind::ConductiveTouch),
        Just(JointKind::CompliantGap),
    ]
}

fn make_assembly_id(idx: u32, generation: u32) -> AssemblyId {
    AssemblyId::try_new(idx, generation.max(1)).expect("valid non-zero generation AssemblyId")
}

fn assert_matter_comp_sane(comp: &MatterComp, ctx: &str) {
    for i in 0..6 {
        let g = comp.grams[i];
        assert!(g.is_finite() && g >= 0.0, "{ctx}: slot {i} invalid grams={g}");
    }
    assert!(
        comp.oxidation.is_finite(),
        "{ctx}: non-finite oxidation={}",
        comp.oxidation
    );
    assert!(comp.order.is_finite(), "{ctx}: non-finite order={}", comp.order);
    let total = comp.total_grams();
    assert!(
        total.is_finite() && total >= 0.0,
        "{ctx}: invalid total_grams={total}"
    );
    let kg = comp.mass_kg();
    assert!(kg.is_finite() && kg >= 0.0, "{ctx}: invalid mass_kg={kg}");
}

fn assert_geometry_sane(g: &PhysicalGeometry, ctx: &str) {
    assert!(
        g.volume_m3.is_finite() && g.volume_m3 >= 0.0,
        "{ctx}: invalid volume_m3={}",
        g.volume_m3
    );
    assert!(
        g.eccentricity.is_finite() && g.eccentricity >= 0.0,
        "{ctx}: invalid eccentricity={}",
        g.eccentricity
    );
    assert!(
        g.curvature.is_finite() && g.curvature >= 0.0,
        "{ctx}: invalid curvature={}",
        g.curvature
    );
    assert!(
        g.hollowness.is_finite() && g.hollowness >= 0.0,
        "{ctx}: invalid hollowness={}",
        g.hollowness
    );
    assert!(
        g.edge_radius_m.is_finite() && g.edge_radius_m >= 0.0,
        "{ctx}: invalid edge_radius_m={}",
        g.edge_radius_m
    );
    assert!(
        g.porosity.is_finite() && g.porosity >= 0.0,
        "{ctx}: invalid porosity={}",
        g.porosity
    );
    assert!(
        g.helicity.is_finite() && g.helicity >= 0.0,
        "{ctx}: invalid helicity={}",
        g.helicity
    );
    assert!(
        g.anisotropic_tensile.is_finite() && g.anisotropic_tensile >= 0.0,
        "{ctx}: invalid anisotropic_tensile={}",
        g.anisotropic_tensile
    );
}

fn element_from_id(id: u8) -> Element {
    match id {
        0 => Element::H,
        1 => Element::C,
        2 => Element::N,
        3 => Element::O,
        4 => Element::Na,
        5 => Element::Mg,
        6 => Element::Al,
        7 => Element::Si,
        8 => Element::P,
        9 => Element::S,
        10 => Element::Cl,
        11 => Element::K,
        12 => Element::Ca,
        13 => Element::Ti,
        14 => Element::Fe,
        15 => Element::Co,
        16 => Element::Ni,
        17 => Element::Cu,
        18 => Element::Zn,
        19 => Element::Sn,
        20 => Element::Pb,
        21 => Element::Ag,
        22 => Element::Au,
        23 => Element::Li,
        _ => unreachable!("id out of ELEMENT_COUNT"),
    }
}

// ---------------------------------------------------------------------------
// 1. element invariants
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn element_masses_non_negative_finite(comp in arb_valid_matter_comp()) {
        assert_matter_comp_sane(&comp, "arb_valid_matter_comp");
        let total = comp.total_grams();
        let mut sum_slots = 0.0f32;
        for id in 0u8..(ELEMENT_COUNT as u8) {
            let el = element_from_id(id);
            let eg = comp.element_grams(el);
            let frac = comp.element_fraction(el);
            prop_assert!(eg.is_finite() && eg >= 0.0);
            prop_assert!(frac.is_finite() && (0.0..=1.0 + 1e-5).contains(&frac));
            sum_slots += eg;
        }
        prop_assert!((sum_slots - total).abs() <= 1e-2 * total.max(1.0));
        prop_assert!((comp.mass_kg() - total * 1e-3).abs() <= 1e-3 * total.max(1.0));
    }

    #[test]
    fn element_try_add_conservation_and_bounds(
        initial in arb_valid_matter_comp(),
        el_id in arb_element_id(),
        delta_g in arb_finite_grams(),
    ) {
        let mut comp = initial;
        let before_total = comp.total_grams();
        let before_el = comp.element_grams(element_from_id(el_id));
        match comp.try_add_element(el_id, delta_g) {
            Ok(()) => {
                let after_total = comp.total_grams();
                let after_el = comp.element_grams(element_from_id(el_id));
                prop_assert!(after_total.is_finite() && after_total >= 0.0);
                prop_assert!(after_el.is_finite() && after_el >= before_el - 1e-3);
                let tol = 1e-2 * (before_total + delta_g).max(1.0);
                prop_assert!((after_total - (before_total + delta_g)).abs() <= tol);
                prop_assert!((after_el - (before_el + delta_g)).abs() <= tol);
            }
            Err(ElementError::SlotTableFull) | Err(ElementError::NonFiniteAmount) => {
                // Rejected addition must leave existing composition intact.
                prop_assert_eq!(comp, initial);
            }
            Err(ElementError::InvalidElementId { .. }) => {
                prop_assert!(false, "valid element id {} rejected as invalid", el_id);
            }
        }
    }

    #[test]
    fn element_try_add_rejects_invalid_id_without_mutation(
        initial in arb_valid_matter_comp(),
        bad_id in arb_invalid_element_id(),
        delta_g in arb_positive_grams(),
    ) {
        let mut comp = initial;
        let res = comp.try_add_element(bad_id, delta_g);
        prop_assert_eq!(res, Err(ElementError::InvalidElementId { id: bad_id }));
        prop_assert_eq!(comp, initial);
    }

    #[test]
    fn element_try_add_rejects_non_finite_without_mutation(
        initial in arb_valid_matter_comp(),
        el_id in arb_element_id(),
        bad_amt in prop_oneof![Just(f32::NAN), Just(f32::INFINITY), Just(f32::NEG_INFINITY)],
    ) {
        let mut comp = initial;
        let res = comp.try_add_element(el_id, bad_amt);
        prop_assert!(res.is_err());
        prop_assert_eq!(comp, initial);
    }

    #[test]
    fn element_full_slot_rejects_seventh_element(
        amounts in prop::array::uniform7(1.0f32..50.0f32),
    ) {
        let mut comp = MatterComp::default();
        for (i, amt) in amounts.iter().enumerate().take(6) {
            prop_assert!(comp.try_add_element(i as u8, *amt).is_ok());
        }
        let snapshot = comp;
        let res = comp.try_add_element(6, amounts[6]);
        prop_assert_eq!(res, Err(ElementError::SlotTableFull));
        prop_assert_eq!(comp, snapshot);
    }

    #[test]
    fn element_derive_props_finite_under_adversarial_temp(
        comp in arb_valid_matter_comp(),
        temp_k in arb_adversarial_f32(),
    ) {
        let p = comp.derive_props(temp_k);
        prop_assert!(p.mass_kg.is_finite() && p.mass_kg >= 0.0);
        prop_assert!(p.density_kg_m3.is_finite() && p.density_kg_m3 >= 0.0);
        prop_assert!(p.t_melt_k.is_finite());
        prop_assert!(p.t_boil_k.is_finite());
        prop_assert!(p.specific_heat_j_kgk.is_finite() && p.specific_heat_j_kgk >= 0.0);
        prop_assert!(p.hardness.is_finite() && p.hardness >= 0.0);
        prop_assert!(p.ductility.is_finite());
        prop_assert!(p.tensile_strength_pa.is_finite() && p.tensile_strength_pa >= 0.0);
        prop_assert!(p.resistivity_ohm_m.is_finite() && p.resistivity_ohm_m >= 0.0);
        prop_assert!(p.thermal_conductivity_w_mk.is_finite() && p.thermal_conductivity_w_mk >= 0.0);
        prop_assert!(p.relative_permeability.is_finite() && p.relative_permeability >= 0.0);
        prop_assert!(p.redox_potential_v.is_finite());
        prop_assert!(p.oxide_gibbs_kj_mol_o2.is_finite());
        prop_assert!(p.combustible_enthalpy_j_kg.is_finite() && p.combustible_enthalpy_j_kg >= 0.0);
        prop_assert!(p.ignition_temp_k.is_finite());
        prop_assert!(p.edible_kcal_per_kg.is_finite() && p.edible_kcal_per_kg >= 0.0);
        prop_assert!(p.hydration_fraction.is_finite() && p.hydration_fraction >= 0.0);
        prop_assert!(p.fermentability.is_finite() && p.fermentability >= 0.0);
        prop_assert!(p.spoilage_rate_per_day.is_finite() && p.spoilage_rate_per_day >= 0.0);
        prop_assert!(p.toxicity.is_finite() && p.toxicity >= 0.0);
    }

    #[test]
    fn element_react_matter_pair_no_nan_or_inf(
        mut a in arb_valid_matter_comp(),
        mut b in arb_valid_matter_comp(),
        temp_k in arb_adversarial_f32(),
        voltage_v in arb_adversarial_f32(),
        oxygen_g in arb_adversarial_f32(),
        dt_s in arb_adversarial_f32(),
    ) {
        let out = react_matter_pair(&mut a, &mut b, temp_k, voltage_v, oxygen_g, dt_s);
        prop_assert!(out.net_heat_j.is_finite(), "net_heat_j={}", out.net_heat_j);
        prop_assert!(out.state_shift.is_finite(), "state_shift={}", out.state_shift);
        assert_matter_comp_sane(&a, "react a");
        assert_matter_comp_sane(&b, "react b");
        assert_matter_comp_sane(&out.gas_evolved, "react gas");
    }

    #[test]
    fn element_react_matter_pair_conserves_metal_mass(
        fe_g in 1.0f32..500.0f32,
        o_g in 1.0f32..200.0f32,
        c_g in 1.0f32..200.0f32,
        temp_k in 293.0f32..2_000.0f32,
        dt_s in 0.1f32..10.0f32,
    ) {
        let mut a = MatterComp::from_pairs(
            &[(Element::Fe, fe_g), (Element::O, o_g)],
            0.8,
            0.5,
            BondPhase::CovalentNetwork,
        );
        let mut b = MatterComp::from_pairs(
            &[(Element::C, c_g)],
            0.0,
            0.5,
            BondPhase::CovalentNetwork,
        );
        let init_fe = a.element_grams(Element::Fe) + b.element_grams(Element::Fe);
        let out = react_matter_pair(&mut a, &mut b, temp_k, 0.0, 50.0, dt_s);
        let end_fe = a.element_grams(Element::Fe)
            + b.element_grams(Element::Fe)
            + out.gas_evolved.element_grams(Element::Fe);
        prop_assert!(
            (init_fe - end_fe).abs() <= 1e-2,
            "Fe mass drift: init={init_fe}, end={end_fe}"
        );
    }

    #[test]
    fn element_step_biochemistry_no_nan_or_inf(
        mut comp in arb_valid_matter_comp(),
        temp_k in arb_adversarial_f32(),
        moisture in arb_adversarial_f32(),
        anaerobic in any::<bool>(),
        dt_days in arb_adversarial_f32(),
    ) {
        let out = step_biochemistry(&mut comp, temp_k, moisture, anaerobic, dt_days);
        prop_assert!(out.heat_j.is_finite());
        prop_assert!(out.fermented_shift.is_finite());
        prop_assert!(out.spoilage_shift.is_finite());
        assert_matter_comp_sane(&comp, "biochem comp");
        assert_matter_comp_sane(&out.gas_evolved, "biochem gas");
    }

    #[test]
    fn element_stratum_hardness_bounded_finite(mineral_id in any::<u8>()) {
        let h = stratum_hardness(mineral_id);
        prop_assert!(h.is_finite() && h > 0.0 && h <= 10.0);
    }
}

// ---------------------------------------------------------------------------
// 2. geometry invariants
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn geometry_kinematic_force_finite_non_negative_under_adversarial_forces(
        mut comp in arb_valid_matter_comp(),
        mut geom in arb_valid_geometry(),
        tool_hardness in arb_adversarial_f32(),
        impulse_n_s in arb_adversarial_f32(),
        contact_area_m2 in arb_adversarial_f32(),
        tangent_ratio in arb_adversarial_f32(),
        temp_k in arb_adversarial_f32(),
    ) {
        let out = apply_kinematic_force(
            &mut comp,
            &mut geom,
            tool_hardness,
            impulse_n_s,
            contact_area_m2,
            tangent_ratio,
            temp_k,
        );
        assert_matter_comp_sane(&comp, "kinematic target_comp");
        assert_geometry_sane(&geom, "kinematic target_geom");
        prop_assert!(
            out.fractured_chip_mass_kg.is_finite() && out.fractured_chip_mass_kg >= 0.0,
            "fractured_chip_mass_kg={}",
            out.fractured_chip_mass_kg
        );
        prop_assert!(
            out.heat_generated_j.is_finite() && out.heat_generated_j >= 0.0,
            "heat_generated_j={}",
            out.heat_generated_j
        );
        prop_assert!(
            out.spark_temp_k.is_finite() && out.spark_temp_k >= 0.0,
            "spark_temp_k={}",
            out.spark_temp_k
        );
        if let Some(chip) = out.chipped_matter {
            assert_matter_comp_sane(&chip, "kinematic chip");
        }
    }

    #[test]
    fn geometry_kinematic_force_conserves_brittle_fracture_mass(
        si_g in 50.0f32..500.0f32,
        o_g in 50.0f32..500.0f32,
        mut geom in arb_valid_geometry(),
        tool_hardness in 4.0f32..10.0f32,
        impulse_n_s in 1.0f32..80.0f32,
        contact_area_m2 in 1.0e-5f32..0.05f32,
        tangent_ratio in 0.0f32..1.0f32,
    ) {
        let mut comp = MatterComp::from_pairs(
            &[(Element::Si, si_g), (Element::O, o_g)],
            0.9,
            0.9,
            BondPhase::CovalentNetwork,
        );
        let init_g = comp.total_grams();
        let out = apply_kinematic_force(
            &mut comp,
            &mut geom,
            tool_hardness,
            impulse_n_s,
            contact_area_m2,
            tangent_ratio,
            293.15,
        );
        let chip_g = out
            .chipped_matter
            .map(|c| c.total_grams())
            .unwrap_or(0.0);
        let end_g = comp.total_grams() + chip_g;
        prop_assert!(
            (init_g - end_g).abs() <= 1e-2,
            "fracture mass drift: init={init_g}, end={end_g}, chip={chip_g}"
        );
    }

    #[test]
    fn geometry_mark_weathering_monotonic_and_adversarial_safe(
        x in any::<u16>(),
        y in any::<u16>(),
        motif in any::<u64>(),
        hardness in arb_adversarial_f32(),
        moisture in arb_adversarial_f32(),
        dt_days in arb_adversarial_f32(),
    ) {
        let mut mark = PhysicalMark::create(x, y, motif, hardness);
        let rate = mark.decay_rate_per_day();
        prop_assert!(rate.is_finite() && (1e-5..=0.35).contains(&rate));
        let before = mark.intensity();
        prop_assert!(before.is_finite() && (0.0..=1.0).contains(&before));
        let _alive = mark.step_weathering(moisture, dt_days);
        let after = mark.intensity();
        prop_assert!(after.is_finite() && (0.0..=1.0).contains(&after));
        // Marks must never resurrect under weathering (including NaN or negative dt_days).
        prop_assert!(after <= before + 1e-5, "mark resurrected: before={before}, after={after}");
    }
}

// ---------------------------------------------------------------------------
// 3. ecology invariants
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn ecology_pathogen_risk_bounded_and_monotonic(
        load_a in 0.0f32..10.0f32,
        delta in 0.0f32..10.0f32,
        immune in 0.0f32..10.0f32,
    ) {
        let load_b = load_a + delta;
        let r_a = pathogen_exposure_risk(load_a, immune, false);
        let r_b = pathogen_exposure_risk(load_b, immune, false);
        prop_assert!(r_a.is_finite() && (0.0..=1.0).contains(&r_a));
        prop_assert!(r_b.is_finite() && (0.0..=1.0).contains(&r_b));
        prop_assert!(r_a <= 0.5 + 1e-6 && r_b <= 0.5 + 1e-6);
        prop_assert!(
            r_b + 1e-6 >= r_a,
            "pathogen_exposure_risk not monotonic: load_a={load_a} -> {r_a}, load_b={load_b} -> {r_b}"
        );
        // Ablation always yields 0.0.
        prop_assert_eq!(pathogen_exposure_risk(load_b, immune, true), 0.0);
    }

    #[test]
    fn ecology_pathogen_risk_adversarial_inputs(
        load in arb_adversarial_f32(),
        immune in arb_adversarial_f32(),
        ablate in any::<bool>(),
    ) {
        let r = pathogen_exposure_risk(load, immune, ablate);
        prop_assert!(r.is_finite() && (0.0..=1.0).contains(&r));
        if ablate || !load.is_finite() || load <= 0.01 {
            prop_assert_eq!(r, 0.0);
        }
    }

    #[test]
    fn ecology_fauna_step_daily_deterministic_with_isolated_rng(
        seed in any::<u64>(),
        count in 1u32..500u32,
        cap in 1u32..1_000u32,
        mass_kg in 0.5f32..500.0f32,
    ) {
        let base = FaunaCohort {
            species_id: 1,
            x: 10,
            y: 12,
            count,
            carrying_cap: cap,
            flight_response: 0.4,
            caloric_yield: 1_500.0,
            body_mass_kg: mass_kg,
        };
        let mut a = base;
        let mut b = base;
        let mut rng_a = DetRng::new(seed, 0, 0);
        let mut rng_b = DetRng::new(seed, 0, 0);
        a.step_daily(&mut rng_a);
        b.step_daily(&mut rng_b);
        prop_assert_eq!(a, b);
        prop_assert!(a.count >= 1);
    }

    #[test]
    fn ecology_fauna_harvest_never_drops_below_one(
        count in 0u32..10u32,
        mass_kg in 1.0f32..200.0f32,
    ) {
        let mut cohort = FaunaCohort {
            species_id: 2,
            x: 0,
            y: 0,
            count,
            carrying_cap: 50,
            flight_response: 0.2,
            caloric_yield: 900.0,
            body_mass_kg: mass_kg,
        };
        if count <= 1 {
            prop_assert!(cohort.harvest_one().is_none());
            prop_assert_eq!(cohort.count, count);
        } else {
            let res = cohort.harvest_one();
            prop_assert!(res.is_some());
            prop_assert_eq!(cohort.count, count - 1);
            if let Some((kcal, comp)) = res {
                prop_assert!(kcal.is_finite() && kcal >= 0.0);
                assert_matter_comp_sane(&comp, "harvest_one");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 4. assembly invariants
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn assembly_validate_holds_after_valid_nodes_and_joints(
        node_count in 2usize..=16usize,
        joints in prop::collection::vec(
            (0u8..16u8, 0u8..16u8, arb_joint_kind(), 0.01f32..5.0f32, 1.0f32..50_000.0f32),
            0..=32,
        ),
    ) {
        let mut asm = StructuralAssembly::new(make_assembly_id(0, 1), 0.0, 0.0, 10.0);
        for _ in 0..node_count {
            let node = AssemblyNode {
                comp: MatterComp::from_pairs(
                    &[(Element::Fe, 250.0)],
                    0.0,
                    0.8,
                    BondPhase::Metallic,
                ),
                geom: PhysicalGeometry::default(),
                temp_k: 293.15,
                cavity_fluid: MatterComp::default(),
                strain_m: 0.0,
            };
            prop_assert!(asm.try_add_node(node).is_ok());
        }
        for (raw_a, raw_b, kind, rest_len, stiff) in joints {
            let a = raw_a % (node_count as u8);
            let b = raw_b % (node_count as u8);
            if a == b {
                let snapshot = asm.clone();
                let res = asm.try_bind(a, b, kind, rest_len, stiff);
                prop_assert_eq!(res, Err(AssemblyError::SelfLoopJoint { index: a }));
                prop_assert_eq!(&asm, &snapshot);
            } else {
                let res = asm.try_bind(a, b, kind, rest_len, stiff);
                prop_assert!(res.is_ok(), "unexpected bind failure: {:?}", res);
                prop_assert!(asm.validate().is_ok());
            }
        }
        prop_assert!(asm.validate().is_ok());
    }

    #[test]
    fn assembly_invalid_indices_never_corrupt_state(
        node_count in 1usize..=8usize,
        bad_a in 8u8..=u8::MAX,
        bad_b in 0u8..=u8::MAX,
        kind in arb_joint_kind(),
    ) {
        let mut asm = StructuralAssembly::new(make_assembly_id(1, 1), 1.0, 2.0, 3.0);
        for _ in 0..node_count {
            prop_assert!(asm.try_add_node(AssemblyNode::default()).is_ok());
        }
        let snapshot = asm.clone();
        let res = asm.try_bind(bad_a, bad_b, kind, 0.5, 100.0);
        prop_assert_eq!(res, Err(AssemblyError::InvalidNodeIndex { index: bad_a }));
        prop_assert_eq!(&asm, &snapshot);

        let res_rev = asm.try_bind(0, bad_a, kind, 0.5, 100.0);
        prop_assert_eq!(res_rev, Err(AssemblyError::InvalidNodeIndex { index: bad_a }));
        prop_assert_eq!(&asm, &snapshot);
        prop_assert!(asm.validate().is_ok());
    }

    #[test]
    fn assembly_capacity_enforced_without_corruption(
        extra_joints in 0usize..=4usize,
    ) {
        let mut asm = StructuralAssembly::new(make_assembly_id(2, 1), 0.0, 0.0, 0.0);
        for _ in 0..MAX_ASSEMBLY_NODES {
            prop_assert!(asm.try_add_node(AssemblyNode::default()).is_ok());
        }
        let snapshot = asm.clone();
        prop_assert_eq!(
            asm.try_add_node(AssemblyNode::default()),
            Err(AssemblyError::NodeCapacityExceeded)
        );
        prop_assert_eq!(&asm, &snapshot);
        prop_assert!(asm.validate().is_ok());

        for j in 0..MAX_ASSEMBLY_JOINTS {
            let a = (j % MAX_ASSEMBLY_NODES) as u8;
            let b = ((j + 1 + j / MAX_ASSEMBLY_NODES) % MAX_ASSEMBLY_NODES) as u8;
            if a != b {
                prop_assert!(asm.try_bind(a, b, JointKind::Rigid, 1.0, 100.0).is_ok());
            }
        }
        if asm.joints.len() == MAX_ASSEMBLY_JOINTS {
            let snap_j = asm.clone();
            for _ in 0..extra_joints {
                prop_assert_eq!(
                    asm.try_bind(0, 1, JointKind::Rigid, 1.0, 100.0),
                    Err(AssemblyError::JointCapacityExceeded)
                );
                prop_assert_eq!(&asm, &snap_j);
            }
        }
        prop_assert!(asm.validate().is_ok());
    }

    #[test]
    fn assembly_step_si_finite_under_adversarial_env(
        wind in arb_adversarial_f32(),
        flow in arb_adversarial_f32(),
        thrust in arb_adversarial_f32(),
        elev in arb_adversarial_f32(),
        dt_s in 0.01f32..60.0f32,
    ) {
        let mut asm = StructuralAssembly::new(make_assembly_id(3, 1), 0.0, 0.0, 10.0);
        let node = AssemblyNode {
            comp: MatterComp::from_pairs(
                &[(Element::Fe, 1_000.0), (Element::Cu, 200.0)],
                0.0,
                0.8,
                BondPhase::Metallic,
            ),
            geom: PhysicalGeometry::default(),
            temp_k: 300.0,
            cavity_fluid: MatterComp::default(),
            strain_m: 0.0,
        };
        prop_assert!(asm.try_add_node(node).is_ok());
        prop_assert!(asm.try_add_node(node).is_ok());
        prop_assert!(asm.try_bind(0, 1, JointKind::Rigid, 0.5, 1_000.0).is_ok());
        asm.rebuild_topology_cache();

        let env = AssemblyEnv {
            wind_speed_m_s: wind,
            water_flow_m_s: flow,
            external_thrust_n: thrust,
            terrain_elev_m: elev,
            ..AssemblyEnv::default()
        };
        let report = asm.step_si(&env, dt_s);
        prop_assert!(asm.x_m.is_finite() && asm.y_m.is_finite() && asm.z_m.is_finite());
        prop_assert!(asm.vx_m_s.is_finite() && asm.vy_m_s.is_finite() && asm.vz_m_s.is_finite());
        prop_assert!(asm.angular_vel_rad_s.is_finite());
        prop_assert!(asm.circuit_current_a.is_finite());
        prop_assert!(report.joule_heat_w.is_finite() && report.joule_heat_w >= 0.0);
        prop_assert!(report.buoyant_force_n.is_finite());
        prop_assert!(report.lift_force_n.is_finite());
        prop_assert!(report.drag_force_n.is_finite());
        prop_assert!(asm.validate().is_ok());
    }
}

// ---------------------------------------------------------------------------
// 5. grid invariants
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn grid_base_tile_strata_round_trip_bounds(
        elev in arb_adversarial_f32(),
        river in arb_adversarial_f32(),
        precip in arb_adversarial_f32(),
        temp_c in arb_adversarial_f32(),
        moist in arb_adversarial_f32(),
        soil in arb_adversarial_f32(),
        litho in any::<u8>(),
        biome in any::<u8>(),
        basin in any::<u8>(),
        raw_layers in prop::array::uniform8(0u8..32u8),
    ) {
        let tile = BaseTileStrata::pack(
            elev, river, precip, temp_c, moist, soil, litho, biome, basin, raw_layers,
        );
        prop_assert_eq!(tile.strata_layers(), raw_layers);
        for depth in 0..8 {
            prop_assert_eq!(tile.strata_layer(depth), raw_layers[depth]);
        }
        prop_assert!(tile.elevation_m().is_finite());
        prop_assert!(tile.river_discharge().is_finite() && tile.river_discharge() >= 0.0);
        prop_assert!(tile.precipitation().is_finite());
        prop_assert!(tile.temperature_mean_c().is_finite());
        prop_assert!(tile.surface_moisture().is_finite());
        prop_assert!(tile.soil_npk().is_finite());
    }

    #[test]
    fn grid_try_new_iff_aligned_nonzero_dims(
        w in 0u16..=160u16,
        h in 0u16..=160u16,
    ) {
        let dim = CHUNK_DIM as u16;
        let expected_ok = w > 0 && h > 0 && (w % dim == 0) && (h % dim == 0);
        let res = DirtySparseGrid::try_new(w, h);
        prop_assert_eq!(res.is_ok(), expected_ok, "w={}, h={}", w, h);
        if let Ok(grid) = res {
            prop_assert!(grid.validate().is_ok());
            prop_assert_eq!(grid.chunks_x, w / dim);
            prop_assert_eq!(grid.chunks_y, h / dim);
        }
    }

    #[test]
    fn grid_step_active_physics_strictly_finite(
        water_d in 0.0f32..5.0f32,
        temp_c in -40.0f32..120.0f32,
        pathogen in 0.0f32..2.0f32,
        ablate in any::<bool>(),
        hour_step in any::<bool>(),
    ) {
        let mut grid = DirtySparseGrid::try_new(64, 64).expect("valid 64x64 grid");
        grid.base.fill_all(|t| {
            *t = BaseTileStrata::pack(20.0, 0.0, 0.5, 18.0, 0.4, 0.5, 1, 2, 0, [1; 8]);
        });
        {
            let chunk = grid.wake_chunk(ChunkCoord { cx: 0, cy: 0 });
            chunk.hot.water_depth_m[0] = water_d;
            chunk.hot.temperature_c[0] = temp_c;
            chunk.hot.pathogen_load[0] = pathogen;
        }
        // Choose an hour or day boundary tick via public Tick API.
        let tick = if hour_step {
            Tick::new(60)
        } else {
            Tick::new(1440)
        };
        grid.step_active_physics(tick, ablate);
        prop_assert!(grid.validate().is_ok());
        for c in grid.active_chunks.iter().flatten() {
            for i in 0..(CHUNK_DIM * CHUNK_DIM) {
                prop_assert!(c.hot.water_depth_m[i].is_finite());
                prop_assert!(c.hot.temperature_c[i].is_finite());
                prop_assert!(c.hot.flora_kcal[i].is_finite());
                prop_assert!(c.hot.pathogen_load[i].is_finite());
                prop_assert!(c.hot.detritus_mass[i].is_finite());
                prop_assert!(c.hot.moisture_delta[i].is_finite());
                prop_assert!(c.hot.surface_roughness[i].is_finite());
                prop_assert!(c.hot.compaction[i].is_finite());
                if ablate {
                    prop_assert_eq!(c.hot.pathogen_load[i], 0.0);
                }
            }
        }
        // Ensure out-of-bounds mark addition is rejected and never corrupts validate().
        let bad_mark = PhysicalMark::create(999, 999, 42, 3.0);
        prop_assert!(grid.add_physical_mark(bad_mark).is_err());
        prop_assert!(grid.validate().is_ok());
    }

    #[test]
    fn grid_validate_rejects_corrupted_bitmask_and_marks(
        x in 64u16..200u16,
        y in 0u16..64u16,
    ) {
        let mut grid = DirtySparseGrid::try_new(64, 64).expect("valid 64x64 grid");
        grid.active_physics_bitmask.clear();
        prop_assert!(grid.validate().is_err());

        let mut grid2 = DirtySparseGrid::try_new(64, 64).expect("valid 64x64 grid");
        let bad_coord = ChunkCoord::from_tile(TilePos { x, y });
        grid2.marks.insert(bad_coord, vec![PhysicalMark::create(x, y, 7, 2.0)]);
        prop_assert!(grid2.validate().is_err());
    }
}

// ---------------------------------------------------------------------------
// 6. hpa invariants
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn hpa_build_with_spec_deterministic(
        uid in any::<u64>(),
        max_elev in 50.0f32..300.0f32,
        wall_pattern in prop::collection::vec(any::<bool>(), 16..=16),
    ) {
        let mut grid = DirtySparseGrid::try_new(128, 128).expect("valid 128x128 grid");
        grid.base.fill_all(|t| {
            *t = BaseTileStrata::pack(10.0, 0.0, 0.3, 20.0, 0.3, 0.5, 1, 2, 0, [1; 8]);
        });
        for (idx, blocked) in wall_pattern.iter().enumerate() {
            if *blocked {
                let cx = (idx % 4) as u16;
                let cy = (idx / 4) as u16;
                let base_x = (cx as usize) * CHUNK_DIM;
                let base_y = (cy as usize) * CHUNK_DIM;
                for dy in 0..CHUNK_DIM {
                    for dx in 0..CHUNK_DIM {
                        grid.base.update_tile(base_x + dx, base_y + dy, |t| {
                            t.set_elevation_m(500.0);
                        });
                    }
                }
            }
        }
        let spec = PassabilitySpec {
            min_elev_m: 0.0,
            max_elev_m: max_elev,
            max_water_depth_m: 1.5,
            max_wall_height_m: 1.5,
            max_border_step_m: 24.0,
        };
        let g1 = PortalGraph::build_with_spec(&grid, spec, uid).expect("build g1");
        let g2 = PortalGraph::build_with_spec(&grid, spec, uid).expect("build g2");
        prop_assert_eq!(g1.runtime_uid, uid);
        prop_assert_eq!(g1.runtime_uid, g2.runtime_uid);
        prop_assert_eq!(g1.spec, spec);
        prop_assert_eq!(g1.adj, g2.adj);
        prop_assert_eq!(g1.internal_conn, g2.internal_conn);
        prop_assert_eq!(g1.l1_adj, g2.l1_adj);
    }

    #[test]
    fn hpa_next_chunk_step_valid_neighbor_or_same_or_none(
        sx in 0u16..4u16,
        sy in 0u16..4u16,
        gx in 0u16..4u16,
        gy in 0u16..4u16,
        uid in any::<u64>(),
    ) {
        let mut grid = DirtySparseGrid::try_new(128, 128).expect("valid 128x128 grid");
        grid.base.fill_all(|t| {
            *t = BaseTileStrata::pack(10.0, 0.0, 0.3, 20.0, 0.3, 0.5, 1, 2, 0, [1; 8]);
        });
        let spec = PassabilitySpec::default();
        let graph = PortalGraph::build_with_spec(&grid, spec, uid).expect("build graph");
        let start = ChunkCoord { cx: sx, cy: sy };
        let goal = ChunkCoord { cx: gx, cy: gy };

        let step = graph.next_chunk_step(start, goal).expect("in-bounds query");
        let mut scratch = AStarScratch::default();
        let step_scratch = graph
            .next_chunk_step_with_scratch(start, goal, &mut scratch)
            .expect("in-bounds scratch query");
        prop_assert_eq!(step, step_scratch);

        if let Some(next) = step {
            prop_assert!(next.cx < graph.chunks_x && next.cy < graph.chunks_y);
            let manhattan =
                start.cx.abs_diff(next.cx) as u32 + start.cy.abs_diff(next.cy) as u32;
            prop_assert!(
                manhattan == 0 || (manhattan == 1 && graph.has_direct_portal(start, next)),
                "invalid step {start:?} -> {next:?} (manhattan={manhattan})"
            );
        }
    }

    #[test]
    fn hpa_out_of_bounds_query_returns_err(
        bad_cx in 4u16..=20u16,
        bad_cy in 0u16..=20u16,
    ) {
        let grid = DirtySparseGrid::try_new(128, 128).expect("valid 128x128 grid");
        let graph = PortalGraph::build_with_spec(&grid, PassabilitySpec::default(), 99)
            .expect("build graph");
        let bad = ChunkCoord { cx: bad_cx, cy: bad_cy };
        let valid = ChunkCoord { cx: 0, cy: 0 };
        prop_assert_eq!(
            graph.next_chunk_step(bad, valid),
            Err(PortalError::ChunkOutOfBounds { coord: bad })
        );
        prop_assert_eq!(
            graph.next_chunk_step(valid, bad),
            Err(PortalError::ChunkOutOfBounds { coord: bad })
        );
    }

    #[test]
    fn hpa_flush_dirty_preserves_spec(
        max_elev in 40.0f32..250.0f32,
        max_water in 0.5f32..5.0f32,
        uid in any::<u64>(),
    ) {
        let mut grid = DirtySparseGrid::try_new(128, 128).expect("valid 128x128 grid");
        grid.base.fill_all(|t| {
            *t = BaseTileStrata::pack(15.0, 0.0, 0.3, 20.0, 0.3, 0.5, 1, 2, 0, [1; 8]);
        });
        let spec = PassabilitySpec {
            min_elev_m: -5.0,
            max_elev_m: max_elev,
            max_water_depth_m: max_water,
            max_wall_height_m: 2.0,
            max_border_step_m: 30.0,
        };
        let mut graph = PortalGraph::build_with_spec(&grid, spec, uid).expect("build graph");
        graph.mark_dirty(ChunkCoord { cx: 1, cy: 1 });
        graph.flush_dirty(&grid);
        prop_assert_eq!(graph.spec, spec);
        prop_assert_eq!(graph.runtime_uid, uid);
    }
}
