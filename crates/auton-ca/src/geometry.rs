use crate::element::{BondPhase, ELEMENT_COUNT, MatterComp};
use auton_core::math::{cbrtf, clamp_finite, expf, sinf};
use serde::{Deserialize, Serialize};

/// continuous shape descriptors without named tool/vehicle enums
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhysicalGeometry {
    pub volume_m3: f32,
    pub eccentricity: f32,
    pub curvature: f32,
    pub hollowness: f32,
    pub edge_radius_m: f32,
    pub porosity: f32,
    pub helicity: f32,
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
    pub fn from_matter(comp: &MatterComp, _temp_k: f32) -> Self {
        let (mass_kg, density) = comp.derive_mass_and_density();
        let vol = if mass_kg > 0.0 && density > 0.0 {
            clamp_finite(mass_kg / density, 1e-6, 100.0)
        } else {
            0.0003
        };
        Self {
            volume_m3: vol,
            eccentricity: 0.2,
            curvature: 0.1,
            hollowness: 0.0,
            edge_radius_m: clamp_finite(cbrtf(vol) * 0.4, 1e-4, 2.0),
            porosity: if comp.bond == BondPhase::MolecularOrg {
                0.35
            } else {
                0.1
            },
            helicity: 0.0,
            anisotropic_tensile: if comp.bond == BondPhase::MolecularOrg {
                0.6
            } else {
                0.0
            },
        }
    }

    pub fn characteristic_length_m(&self) -> f32 {
        let vol = clamp_finite(self.volume_m3, 1e-9, 1e6);
        clamp_finite(cbrtf(vol), 1e-3, 100.0)
    }

    pub fn planform_area_m2(&self) -> f32 {
        let l = self.characteristic_length_m();
        let ecc = clamp_finite(self.eccentricity, 0.0, 1.0);
        clamp_finite(l * l * (1.0 + ecc * 1.5), 1e-6, 1e4)
    }

    pub fn rolling_resistance_coeff(&self, terrain_roughness: f32) -> f32 {
        let rough = clamp_finite(terrain_roughness, 0.0, 5.0);
        let ecc = clamp_finite(self.eccentricity, 0.0, 1.0);
        let curv = clamp_finite(self.curvature, 0.0, 1.0);
        let roundness = (1.0 - ecc * 0.6) * (0.4 + 0.6 * curv);
        let base = 0.015 + 0.45 * (1.0 - clamp_finite(roundness, 0.0, 1.0));
        clamp_finite(base * (0.5 + rough), 0.005, 1.5)
    }

    pub fn aero_lift_coeff(&self, angle_of_attack_rad: f32) -> f32 {
        let aoa = clamp_finite(angle_of_attack_rad, -1.5, 1.5);
        let ecc = clamp_finite(self.eccentricity, 0.0, 1.0);
        let curv = clamp_finite(self.curvature, 0.0, 1.0);
        let raw = 2.0 * core::f32::consts::PI * sinf(aoa) * (0.2 + 0.8 * ecc) * (1.0 + 0.3 * curv);
        clamp_finite(raw, -2.5, 2.5)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct KinematicDeformOutcome {
    pub deformed: bool,
    pub fractured_chip_mass_kg: f32,
    pub chipped_matter: Option<MatterComp>,
    pub heat_generated_j: f32,
    pub spark_temp_k: f32,
}

/// kinematic contact mechanics; conserves mass on brittle fracture
pub fn apply_kinematic_force(
    target_comp: &mut MatterComp,
    target_geom: &mut PhysicalGeometry,
    tool_hardness: f32,
    impulse_n_s: f32,
    contact_area_m2: f32,
    tangent_ratio: f32,
    temp_k: f32,
) -> KinematicDeformOutcome {
    let th = clamp_finite(tool_hardness, 0.0, 10.0);
    let imp = clamp_finite(impulse_n_s, 0.0, 1e6);
    let area = clamp_finite(contact_area_m2, 1e-7, 10.0);
    let tang = clamp_finite(tangent_ratio, 0.0, 1.0);
    let t_k = clamp_finite(temp_k, 1.0, 20_000.0);

    let mut out = KinematicDeformOutcome {
        deformed: false,
        fractured_chip_mass_kg: 0.0,
        chipped_matter: None,
        heat_generated_j: 0.0,
        spark_temp_k: t_k,
    };

    let init_g = target_comp.total_grams();
    if imp <= 0.0 || init_g <= 0.0 {
        return out;
    }

    let props = target_comp.derive_props(t_k);
    let m_eff = props.mass_kg.max(1e-4);
    // work-bounded kinetic energy: j^2 / (2 * m_eff)
    let ke_j = clamp_finite((imp * imp) / (2.0 * m_eff), 0.0, 1e7);
    let friction_heat = clamp_finite(ke_j * (0.15 + 0.65 * tang), 0.0, ke_j);
    out.heat_generated_j = friction_heat;

    // hertzian contact duration: ~1 ms brittle to ~10 ms ductile
    let contact_dt = 0.001 + 0.009 * clamp_finite(props.ductility, 0.0, 1.0);
    let stress_pa = (imp / contact_dt) / area;

    // asperity spark flash temperature on hard glancing strikes
    let hardness_min = th.min(props.hardness);
    let flash_k = if hardness_min >= 4.0 && tang >= 0.25 {
        clamp_finite((friction_heat * 18.0) / (area.sqrt() * 100.0).max(1.0) * (hardness_min / 6.0), 0.0, 3000.0)
    } else {
        clamp_finite(friction_heat * 0.05, 0.0, 500.0)
    };
    out.spark_temp_k = clamp_finite(t_k + flash_k, t_k, 5000.0);

    let yield_pa = props.tensile_strength_pa.max(1e5);
    let brittle = props.ductility < 0.35;
    let can_deform = stress_pa > yield_pa * 0.1 || (th >= props.hardness * 0.7 && imp > 2.0);

    if can_deform {
        out.deformed = true;
        if brittle {
            let chip_frac = clamp_finite(
                0.05 + 0.20 * (imp / (imp + 20.0)) * (th / (props.hardness.max(0.5) + th)),
                0.01,
                0.35,
            );
            let mut chip = MatterComp {
                oxidation: target_comp.oxidation,
                order: target_comp.order,
                bond: target_comp.bond,
                ..MatterComp::default()
            };
            let mut chipped_g = 0.0f32;
            for i in 0..6 {
                let id = target_comp.ids[i];
                let g = target_comp.grams[i];
                if (id as usize) < ELEMENT_COUNT && g.is_finite() && g > 0.0 {
                    let req = g * chip_frac;
                    let mut probe = chip;
                    if probe.try_add_element(id, req).is_ok() {
                        let taken = target_comp.take_element_id(id, req);
                        if taken > 0.0 && chip.try_add_element(id, taken).is_ok() {
                            chipped_g += taken;
                        } else if taken > 0.0 {
                            let _ = target_comp.try_add_element(id, taken);
                        }
                    }
                }
            }
            if chipped_g > 0.0 {
                out.fractured_chip_mass_kg = chipped_g * 0.001;
                out.chipped_matter = Some(chip);
                target_geom.volume_m3 = clamp_finite(
                    target_geom.volume_m3 * (1.0 - chipped_g / init_g.max(1e-6)),
                    1e-7,
                    1e6,
                );
                target_geom.edge_radius_m = clamp_finite(
                    target_geom.edge_radius_m * (1.0 - 0.35 * chip_frac),
                    1e-5,
                    1.0,
                );
            }
        } else if target_geom.anisotropic_tensile > 0.4 && tang > 0.4 {
            target_geom.helicity = clamp_finite(target_geom.helicity + 0.1 * tang, 0.0, 1.0);
        } else {
            target_geom.hollowness = clamp_finite(target_geom.hollowness + 0.08 * (1.0 - tang), 0.0, 0.95);
            target_geom.eccentricity = clamp_finite(target_geom.eccentricity + 0.05 * tang, 0.0, 1.0);
        }
    }

    target_geom.volume_m3 = clamp_finite(target_geom.volume_m3, 0.0, 1e6);
    target_geom.eccentricity = clamp_finite(target_geom.eccentricity, 0.0, 1.0);
    target_geom.curvature = clamp_finite(target_geom.curvature, 0.0, 1.0);
    target_geom.hollowness = clamp_finite(target_geom.hollowness, 0.0, 1.0);
    target_geom.edge_radius_m = clamp_finite(target_geom.edge_radius_m, 0.0, 10.0);
    target_geom.porosity = clamp_finite(target_geom.porosity, 0.0, 1.0);
    target_geom.helicity = clamp_finite(target_geom.helicity, 0.0, 1.0);
    target_geom.anisotropic_tensile = clamp_finite(target_geom.anisotropic_tensile, 0.0, 1.0);

    out
}

/// 16-byte surface mark; decays inversely with substrate hardness^3 and moisture
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalMark {
    pub motif_bits: u64,
    pub x: u16,
    pub y: u16,
    pub intensity_q: u16,
    pub hardness_q: u16,
}

const _: () = assert!(core::mem::size_of::<PhysicalMark>() == 16);

impl PhysicalMark {
    pub fn create(x: u16, y: u16, motif_bits: u64, substrate_hardness: f32) -> Self {
        let h = clamp_finite(substrate_hardness, 0.1, 10.0);
        let hq = (clamp_finite(h / 10.0, 0.0, 1.0) * 65535.0).round() as u16;
        Self {
            motif_bits,
            x,
            y,
            intensity_q: u16::MAX,
            hardness_q: hq,
        }
    }

    pub fn intensity(self) -> f32 {
        (self.intensity_q as f32) / 65535.0
    }

    pub fn decay_rate_per_day(self) -> f32 {
        let h = ((self.hardness_q as f32) / 65535.0) * 10.0;
        let h3 = (h * h * h).max(1e-6);
        clamp_finite(0.12 / h3, 1e-5, 0.35)
    }

    pub fn step_weathering(&mut self, moisture: f32, dt_days: f32) -> bool {
        if !dt_days.is_finite() || dt_days <= 0.0 {
            return self.intensity_q > 655;
        }
        let moist = clamp_finite(moisture, 0.0, 1.0);
        let dt = clamp_finite(dt_days, 0.0, 10_000.0);
        let rate = self.decay_rate_per_day() * (1.0 + 2.5 * moist);
        let factor = expf(-rate * dt);
        let prev_q = self.intensity_q;
        let next_f = (prev_q as f32) * factor;
        let mut next_q = clamp_finite(next_f.round(), 0.0, prev_q as f32) as u16;
        // prevent hard-stone rounding stall above deletion threshold
        if rate > 0.0 && dt > 0.0 && next_q == prev_q && prev_q > 0 {
            next_q -= 1;
        }
        self.intensity_q = next_q;
        self.intensity_q > 655
    }
}
