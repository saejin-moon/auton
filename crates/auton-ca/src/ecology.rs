use crate::element::{BondPhase, Element, MatterComp};
use auton_core::DetRng;
use auton_core::math::clamp_finite;
use serde::{Deserialize, Serialize};

/// Lightweight species-neutral ecological cohort for local fauna/aquatic organisms.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaunaCohort {
    pub species_id: u16,
    pub x: u16,
    pub y: u16,
    pub count: u32,
    pub carrying_cap: u32,
    pub flight_response: f32,
    pub caloric_yield: f32,
    pub body_mass_kg: f32,
}

impl FaunaCohort {
    pub fn step_daily(&mut self, rng: &mut DetRng) {
        let cap = self.carrying_cap.max(1);
        let count = self.count.max(1);
        let r = 0.04 * (1.0 - (count as f32) / (cap as f32));
        if r > 0.0 {
            if rng.gen_bool(clamp_finite(r, 0.0, 1.0)) {
                self.count = count.saturating_add(1).min(cap);
            } else {
                self.count = count;
            }
        } else if r < 0.0 && count > 1 && rng.gen_bool(clamp_finite(-r, 0.0, 1.0)) {
            self.count = count - 1;
        } else {
            self.count = count;
        }
    }

    pub fn harvest_one(&mut self) -> Option<(f32, MatterComp)> {
        if self.count <= 1 {
            return None;
        }
        self.count -= 1;
        let mass_g = clamp_finite(self.body_mass_kg, 0.0, 10_000.0) * 1000.0;
        let comp = MatterComp::from_pairs(
            &[
                (Element::C, mass_g * 0.36),
                (Element::H, mass_g * 0.08),
                (Element::O, mass_g * 0.42),
                (Element::N, mass_g * 0.11),
                (Element::Ca, mass_g * 0.02),
                (Element::P, mass_g * 0.01),
            ],
            0.05,
            0.4,
            BondPhase::MolecularOrg,
        );
        let kcal = clamp_finite(self.caloric_yield, 0.0, 1e7);
        Some((kcal, comp))
    }
}

/// Evaluate pathogen infection probability from environmental load vs. immune strength.
pub fn pathogen_exposure_risk(
    env_load: f32,
    immune_strength: f32,
    ablate_pathogens: bool,
) -> f32 {
    if ablate_pathogens || !env_load.is_finite() || env_load <= 0.01 {
        return 0.0;
    }
    let immune = clamp_finite(immune_strength, 0.0, 100.0);
    let load = clamp_finite(env_load, 0.0, 1e6);
    let raw = load / (load + 1.0 + immune * 0.5);
    clamp_finite(raw, 0.0, 0.5)
}
