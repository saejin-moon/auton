//! V5 Continuous Physical Geometry (`eccentricity`, `curvature`, `hollowness`,
//! `edge_radius_m`, `porosity`, `helicity`, `anisotropic_tensile`), pure kinematic
//! force deformation (zero machining/craft mode enums), and weathered `PhysicalMark`s.

use crate::element::MatterComp;
use serde::{Deserialize, Serialize};
use unosim_core::math::{cbrtf, clamp_finite, sqrtf};

/// Universal continuous shape descriptors (zero pre-named tool/vehicle enums).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhysicalGeometry {
    /// Enclosed bulk volume (m^3).
    pub volume_m3: f32,
    /// `0.0` = compact/circular disk/sphere -> `1.0` = thin elongated rod/wire/plank.
    pub eccentricity: f32,
    /// `0.0` = planar/straight -> `1.0` = strongly curved/cambered/dish/lens.
    pub curvature: f32,
    /// `0.0` = solid -> `1.0` = thin-walled cavity/vessel/tube.
    pub hollowness: f32,
    /// Minimum boundary radius (m): `0.0005` = razor sharp -> `0.15` = blunt.
    pub edge_radius_m: f32,
    /// Void/mesh permeability (`0.0` = impermeable glass/metal -> `1.0` = open weave/basket).
    pub porosity: f32,
    /// Axial twist / coil / cordage helicity (`0.0` = untwisted -> `1.0` = tightly spun/coiled).
    pub helicity: f32,
    /// Directional fiber strength anisotropy (`0.0` = isotropic -> `1.0` = aligned fiber/rope).
    pub anisotropic_tensile: f32,
}

impl Default for PhysicalGeometry {
    fn default() -> Self {
        Self {
            volume_m3: 0.0003,
            eccentricity: 0.2,
            curvature: 0.1,
            hollowness: 0.0,
            edge_radius_m: 0.05,
            porosity: 0.15,
            helicity: 0.0,
            anisotropic_tensile: 0.0,
        }
    }
}

impl PhysicalGeometry {
    /// Construct a physically calibrated solid geometry from `MatterComp` mass and density.
    pub fn from_matter(comp: &MatterComp, temp_k: f32) -> Self {
        let p = comp.derive_props(temp_k);
        let vol = clamp_finite(p.mass_kg / p.density_kg_m3.max(100.0), 1e-6, 10.0);
        Self {
            volume_m3: vol,
            ..Default::default()
        }
    }

    /// Approximate cross-sectional span (m) derived from volume and elongation.
    #[inline]
    pub fn characteristic_length_m(&self) -> f32 {
        let base = cbrtf(self.volume_m3.max(1e-6));
        base * (1.0 + 3.5 * clamp_finite(self.eccentricity, 0.0, 1.0))
    }

    /// Approximate effective surface/planform area (m^2) for lift, drag, or solar capture.
    #[inline]
    pub fn planform_area_m2(&self) -> f32 {
        let l = self.characteristic_length_m();
        let w = sqrtf(self.volume_m3.max(1e-6) / l.max(1e-3));
        (l * w * (1.0 + 2.0 * clamp_finite(self.hollowness, 0.0, 1.0))).max(1e-4)
    }

    /// Rolling friction coefficient derived strictly from low eccentricity (roundness) & surface smoothness.
    #[inline]
    pub fn rolling_resistance_coeff(&self, terrain_roughness: f32) -> f32 {
        let ecc = clamp_finite(self.eccentricity, 0.0, 1.0);
        let shape_drag = 0.015 + 0.55 * ecc * ecc;
        clamp_finite(shape_drag + 0.35 * clamp_finite(terrain_roughness, 0.0, 1.0), 0.01, 1.2)
    }

    /// Aerodynamic lift coefficient C_L derived purely from curvature (camber) and thin elongation.
    #[inline]
    pub fn aero_lift_coeff(&self, angle_of_attack_rad: f32) -> f32 {
        let alpha = clamp_finite(angle_of_attack_rad, -0.30, 0.30);
        let thinness = clamp_finite(1.0 - self.edge_radius_m * 6.0, 0.0, 1.0);
        let impermeability = clamp_finite(1.0 - self.porosity, 0.0, 1.0);
        let cl = (2.0 * std::f32::consts::PI * alpha + 3.6 * clamp_finite(self.curvature, 0.0, 1.0))
            * thinness
            * impermeability;
        clamp_finite(cl, -1.5, 2.2)
    }
}

/// Result of a pure kinematic contact force (`ApplyForce`) between a tool/body and a target body.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct KinematicDeformOutcome {
    pub deformed: bool,
    pub fractured_chip_mass_kg: f32,
    /// Detached chip parcel when brittle fracture removes mass (strict mass conservation).
    pub chipped_matter: Option<MatterComp>,
    /// Work-bounded thermal energy dissipated into target body (J).
    pub heat_generated_j: f32,
    /// Peak localized flash/spark temperature (K) at contact asperities (flint/pyrite/high-friction).
    pub spark_temp_k: f32,
}

/// Pure kinematic contact mechanics (`ApplyForce(target, dir, impulse, contact_area)`):
/// zero machining modes (`Chip`/`Bore`/`Flatten`). Outcomes follow strictly from stress,
/// relative hardness, ductility, contact area, and tangential vs. normal force ratio.
/// Strictly conserves mass when brittle fracture detaches chips.
pub fn apply_kinematic_force(
    target_comp: &mut MatterComp,
    target_geom: &mut PhysicalGeometry,
    tool_hardness: f32,
    impulse_n_s: f32,
    contact_area_m2: f32,
    tangent_ratio: f32,
    temp_k: f32,
) -> KinematicDeformOutcome {
    let mut out = KinematicDeformOutcome::default();
    if !impulse_n_s.is_finite() || !contact_area_m2.is_finite() || impulse_n_s <= 0.0 || contact_area_m2 <= 0.0 {
        return out;
    }
    let temp_k = clamp_finite(temp_k, 1.0, 20_000.0);
    let props = target_comp.derive_props(temp_k);
    if props.mass_kg <= 1e-6 {
        return out;
    }
    // Hertzian contact duration: ~1 ms on rigid/brittle stone vs ~10 ms on soft/ductile clay
    let dt_contact_s = 0.001 + 0.009 * props.ductility;
    let stress_pa = impulse_n_s / (contact_area_m2.max(1e-6) * dt_contact_s);
    let tang = clamp_finite(tangent_ratio, 0.0, 1.0);
    // Anisotropic fibers resist axial snapping strongly yet bend/twist under tangential shear
    let aniso = clamp_finite(target_geom.anisotropic_tensile, 0.0, 1.0);
    let shear_flex = clamp_finite((1.0 - tang * sqrtf(aniso)).powi(3), 0.03, 1.0);
    let yield_pa = (props.tensile_strength_pa * shear_flex).max(2e5);
    let hardness_advantage = clamp_finite(tool_hardness / props.hardness.max(0.2), 0.2, 4.0);
    let effective_ratio = (stress_pa / yield_pa) * hardness_advantage;

    // Work-bounded mechanical dissipation: KE_in = J^2 / (2 * m_eff), fraction dissipated as friction/plastic heat
    let m_eff = (props.mass_kg + 1.5).max(0.25);
    let work_in_j = 0.5 * impulse_n_s * impulse_n_s / m_eff;
    out.heat_generated_j = (work_in_j * (0.25 + 0.65 * tang)).min(work_in_j);

    // Localized asperity flash/spark temperature on hard glancing strikes (quartz/flint/pyrite/metal)
    // or intense dry wood friction
    if tool_hardness >= 4.5 && props.hardness >= 4.5 && tang >= 0.35 && impulse_n_s >= 15.0 {
        out.spark_temp_k = clamp_finite(temp_k + 320.0 + 18.0 * impulse_n_s * tang, temp_k, 1400.0);
    } else if tang >= 0.65 && props.combustible_enthalpy_j_kg > 1e6 && work_in_j >= 120.0 {
        // High-tangential wood/fiber friction spindle heating
        out.spark_temp_k = clamp_finite(temp_k + 120.0 + 0.9 * out.heat_generated_j, temp_k, 850.0);
    } else {
        out.spark_temp_k = temp_k;
    }

    if effective_ratio < 0.35 {
        return out;
    }

    let mag = clamp_finite((effective_ratio - 0.35) * 0.25, 0.02, 0.35);
    out.deformed = true;

    if tang > 0.55 {
        // Predominantly tangential shear: twists fibrous matter (cordage/coils) OR abrades roundness
        if target_geom.anisotropic_tensile > 0.35 || props.ductility > 0.65 {
            target_geom.helicity = clamp_finite(target_geom.helicity + mag, 0.0, 1.0);
            target_geom.anisotropic_tensile = clamp_finite(target_geom.anisotropic_tensile + mag * 0.5, 0.0, 1.0);
            target_geom.eccentricity = clamp_finite(target_geom.eccentricity + mag * 0.3, 0.0, 1.0);
        } else {
            // Abrasive grinding reduces eccentricity (rounding) and polishes curvature
            target_geom.eccentricity = clamp_finite(target_geom.eccentricity - mag * 0.7, 0.0, 1.0);
            target_geom.edge_radius_m = clamp_finite(target_geom.edge_radius_m * (1.0 - mag * 0.6), 0.0005, 0.15);
        }
    } else if props.ductility < 0.28 {
        // Normal impact on brittle solid: conchoidal fracture sharpens edges and conserves chipped mass
        target_geom.edge_radius_m = clamp_finite(target_geom.edge_radius_m * (1.0 - mag * 1.4), 0.0005, 0.15);
        let chip_frac = clamp_finite(mag * 0.08, 0.0, 0.15);
        let mut chip = MatterComp {
            oxidation: target_comp.oxidation,
            order: target_comp.order,
            bond: target_comp.bond,
            ..Default::default()
        };
        let mut removed_g = 0.0_f32;
        for s in 0..6 {
            let id = target_comp.ids[s];
            if id != crate::element::Element::EMPTY && target_comp.grams[s] > 1e-4 {
                let take_g = target_comp.grams[s] * chip_frac;
                let taken = target_comp.take_element_id(id, take_g);
                if taken > 0.0 {
                    let _ = chip.add_element(id, taken);
                    removed_g += taken;
                }
            }
        }
        if removed_g > 0.0 {
            out.fractured_chip_mass_kg = removed_g * 0.001;
            out.chipped_matter = Some(chip);
            target_geom.volume_m3 = (target_geom.volume_m3 * (1.0 - chip_frac)).max(1e-6);
        }
    } else if contact_area_m2 < 0.0015 {
        // Concentrated normal pressure on ductile/plastic solid bores/hollows cavities
        target_geom.hollowness = clamp_finite(target_geom.hollowness + mag, 0.0, 0.95);
        target_geom.curvature = clamp_finite(target_geom.curvature + mag * 0.4, 0.0, 1.0);
        // Hollowing expands enclosed volume relative to wall solid volume
        target_geom.volume_m3 = (target_geom.volume_m3 * (1.0 + mag * 0.8)).min(10.0);
    } else {
        // Broad normal pressure flattens & curves ductile metal/clay sheets
        target_geom.eccentricity = clamp_finite(target_geom.eccentricity + mag * 0.6, 0.0, 1.0);
        target_geom.curvature = clamp_finite(target_geom.curvature + mag * 0.5, 0.0, 1.0);
        target_geom.edge_radius_m = clamp_finite(target_geom.edge_radius_m * (1.0 - mag * 0.5), 0.0005, 0.15);
    }

    out
}

/// Neutral physical surface pattern (carved scratch, pigment, or compacted cairn motif)
/// decaying inversely with substrate hardness and ambient rainfall/moisture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhysicalMark {
    pub x: u16,
    pub y: u16,
    /// Arbitrary perceptible surface bit-pattern (zero embedded language/proposition meaning).
    pub motif_bits: u64,
    /// Current contrast visibility (`0.0..1.0`; pruned when `<= 0.01`).
    pub intensity: f32,
    /// Base daily weathering rate derived from substrate hardness (`hard stone << soft mud`).
    pub decay_rate_per_day: f32,
}

impl PhysicalMark {
    pub fn create(x: u16, y: u16, motif_bits: u64, substrate_hardness: f32) -> Self {
        let h = clamp_finite(substrate_hardness, 0.2, 9.5);
        let decay = clamp_finite(0.12 / (h * h * h), 0.00001, 0.35);
        Self {
            x,
            y,
            motif_bits,
            intensity: 1.0,
            decay_rate_per_day: decay,
        }
    }

    #[inline]
    pub fn step_weathering(&mut self, moisture: f32, dt_days: f32) -> bool {
        let rain_mult = 1.0 + 2.5 * clamp_finite(moisture, 0.0, 1.0);
        self.intensity = clamp_finite(self.intensity - self.decay_rate_per_day * rain_mult * dt_days, 0.0, 1.0);
        self.intensity > 0.01
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::{BondPhase, Element};

    #[test]
    fn kinematic_force_shapes_brittle_edges_ductile_cavities_and_fibrous_cordage_without_modes() {
        let mut flint = MatterComp::from_pairs(
            &[(Element::Si, 470.0), (Element::O, 530.0)],
            1.0,
            0.9,
            BondPhase::CovalentNetwork,
        );
        let init_flint_g = flint.total_grams();
        let mut flint_geom = PhysicalGeometry::from_matter(&flint, 295.0);
        let out_f = apply_kinematic_force(&mut flint, &mut flint_geom, 7.5, 45.0, 0.0004, 0.1, 295.0);
        assert!(out_f.deformed);
        assert!(flint_geom.edge_radius_m < 0.05, "brittle impact should sharpen edge");
        assert!(out_f.fractured_chip_mass_kg > 0.0);
        let chip_g = out_f.chipped_matter.expect("detached chip").total_grams();
        assert!(
            (flint.total_grams() + chip_g - init_flint_g).abs() < 1e-3,
            "brittle fracture must strictly conserve mass"
        );

        // Glancing strike between hard flint/stone generates spark peak temp > ignition
        let spark = apply_kinematic_force(&mut flint, &mut flint_geom, 7.0, 35.0, 0.0005, 0.5, 295.0);
        assert!(spark.spark_temp_k > 650.0, "hard glancing strike should generate ignition-capable sparks");

        let mut clay = MatterComp::from_pairs(
            &[(Element::Si, 280.0), (Element::Al, 160.0), (Element::O, 500.0), (Element::H, 60.0)],
            0.9,
            0.1,
            BondPhase::CovalentNetwork,
        );
        let mut clay_geom = PhysicalGeometry::from_matter(&clay, 295.0);
        let out_c = apply_kinematic_force(&mut clay, &mut clay_geom, 3.0, 30.0, 0.0008, 0.1, 295.0);
        assert!(out_c.deformed);
        assert!(clay_geom.hollowness > 0.05, "concentrated pressure on soft clay should hollow cavity");

        let mut fiber = MatterComp::from_pairs(
            &[(Element::C, 440.0), (Element::H, 60.0), (Element::O, 500.0)],
            0.05,
            0.7,
            BondPhase::MolecularOrg,
        );
        let mut fiber_geom = PhysicalGeometry {
            anisotropic_tensile: 0.7,
            ..PhysicalGeometry::from_matter(&fiber, 295.0)
        };
        let out_t = apply_kinematic_force(&mut fiber, &mut fiber_geom, 2.0, 22.0, 0.002, 0.85, 295.0);
        assert!(out_t.deformed);
        assert!(fiber_geom.helicity > 0.05, "tangential twisting on fiber should build cordage helicity");

        // Negative anisotropy / NaN inputs must stay finite
        let mut bad_geom = PhysicalGeometry { anisotropic_tensile: -0.5, ..Default::default() };
        let bad_out = apply_kinematic_force(&mut fiber, &mut bad_geom, 2.0, f32::NAN, 0.003, 0.5, 295.0);
        assert!(!bad_out.deformed && bad_out.heat_generated_j.is_finite());
    }

    #[test]
    fn hard_stone_mark_outlasts_soft_mud_mark() {
        let mut mud = PhysicalMark::create(10, 10, 0xABCD, 0.6);
        let mut stone = PhysicalMark::create(10, 10, 0xABCD, 6.5);
        for _ in 0..30 {
            mud.step_weathering(0.6, 1.0);
            stone.step_weathering(0.6, 1.0);
        }
        assert!(mud.intensity < 0.05, "mud mark should wash away within a month");
        assert!(stone.intensity > 0.90, "hard stone mark should endure months/years");
    }
}
