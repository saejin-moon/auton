//! Flora, species-neutral wild fauna cohorts, and pathogen dynamics.

use crate::element::{BondPhase, Element, MatterComp};
use serde::{Deserialize, Serialize};
use unosim_core::DetRng;
use unosim_core::math::clamp_finite;

/// Lightweight species-neutral ecological cohort for local fauna/aquatic organisms.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaunaCohort {
    pub species_id: u16,
    pub x: u16,
    pub y: u16,
    pub count: u32,
    pub carrying_cap: u32,
    /// Evading/flight response propensity (`0.0` bold/habituated -> `1.0` wary/evasive).
    pub flight_response: f32,
    /// Caloric content per harvested individual (kcal).
    pub caloric_yield: f32,
    /// Mean individual body mass (kg), converted into physical `MatterComp` upon harvest.
    pub body_mass_kg: f32,
}

impl FaunaCohort {
    /// Daily logistic growth step.
    pub fn step_daily(&mut self, rng: &mut DetRng) {
        if self.count == 0 || self.count >= self.carrying_cap {
            return;
        }
        let r = 0.04 * (1.0 - (self.count as f32) / (self.carrying_cap.max(1) as f32));
        if rng.gen_bool(clamp_finite(r, 0.0, 0.5)) {
            self.count += 1;
        }
    }

    /// Harvest one individual from the cohort, returning caloric yield and a physical organic `MatterComp`.
    pub fn harvest_one(&mut self) -> Option<(f32, MatterComp)> {
        if self.count > 1 {
            self.count -= 1;
            let mass_g = clamp_finite(self.body_mass_kg * 1000.0, 100.0, 50_000.0);
            // Organic protein/lipid/structural biomass parcel (C, H, O, N, Ca/P minerals)
            let comp = MatterComp::from_pairs(
                &[
                    (Element::C, mass_g * 0.36),
                    (Element::H, mass_g * 0.08),
                    (Element::O, mass_g * 0.42),
                    (Element::N, mass_g * 0.11),
                    (Element::Ca, mass_g * 0.02),
                    (Element::P, mass_g * 0.01),
                ],
                0.04,
                0.45,
                BondPhase::MolecularOrg,
            );
            Some((self.caloric_yield, comp))
        } else {
            None
        }
    }
}

/// Evaluate pathogen infection probability from environmental load vs. individual immune allele.
#[inline]
pub fn pathogen_exposure_risk(env_load: f32, immune_strength: f32, ablate_pathogens: bool) -> f32 {
    if ablate_pathogens || !env_load.is_finite() || env_load <= 0.01 {
        return 0.0;
    }
    clamp_finite(env_load * (1.15 - clamp_finite(immune_strength, 0.1, 0.95)), 0.0, 0.5)
}
