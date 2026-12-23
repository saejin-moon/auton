use auton_core::math::clamp_finite;
use serde::{Deserialize, Serialize};
use std::fmt;

pub const ELEMENT_COUNT: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementError {
    InvalidElementId { id: u8 },
    NonFiniteAmount,
    SlotTableFull,
}

impl fmt::Display for ElementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidElementId { id } => {
                write!(f, "invalid element id {id} (expected < {ELEMENT_COUNT})")
            }
            Self::NonFiniteAmount => {
                f.write_str("element amount must be finite and non-negative")
            }
            Self::SlotTableFull => {
                f.write_str("matter composition 6-slot table is full")
            }
        }
    }
}

impl std::error::Error for ElementError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Element {
    H = 0,
    C = 1,
    N = 2,
    O = 3,
    Na = 4,
    Mg = 5,
    Al = 6,
    Si = 7,
    P = 8,
    S = 9,
    Cl = 10,
    K = 11,
    Ca = 12,
    Ti = 13,
    Fe = 14,
    Co = 15,
    Ni = 16,
    Cu = 17,
    Zn = 18,
    Sn = 19,
    Pb = 20,
    Ag = 21,
    Au = 22,
    Li = 23,
}

impl Element {
    pub const EMPTY: u8 = u8::MAX;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElementProps {
    pub atomic_mass: f32,
    pub e0_redox_v: f32,
    pub density_kg_m3: f32,
    pub t_melt_k: f32,
    pub t_boil_k: f32,
    pub specific_heat_j_kgk: f32,
    pub resistivity_ohm_m: f32,
    pub relative_permeability: f32,
    pub oxide_gibbs_kj_mol_o2: f32,
    pub base_hardness: f32,
    pub metallicity: f32,
    pub bio_toxicity: f32,
}

/// si constants for the 24 modeled elements
pub static ELEMENT_TABLE: [ElementProps; ELEMENT_COUNT] = [
    ElementProps { atomic_mass: 1.008, e0_redox_v: 0.00, density_kg_m3: 70.0, t_melt_k: 14.0, t_boil_k: 20.0, specific_heat_j_kgk: 14300.0, resistivity_ohm_m: 1e12, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 457.0, base_hardness: 0.1, metallicity: 0.0, bio_toxicity: 0.0 },
    ElementProps { atomic_mass: 12.011, e0_redox_v: 0.21, density_kg_m3: 2100.0, t_melt_k: 3800.0, t_boil_k: 4300.0, specific_heat_j_kgk: 710.0, resistivity_ohm_m: 3.5e-5, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 394.0, base_hardness: 2.0, metallicity: 0.15, bio_toxicity: 0.0 },
    ElementProps { atomic_mass: 14.007, e0_redox_v: 0.96, density_kg_m3: 808.0, t_melt_k: 63.0, t_boil_k: 77.0, specific_heat_j_kgk: 1040.0, resistivity_ohm_m: 1e12, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 86.0, base_hardness: 0.1, metallicity: 0.0, bio_toxicity: 0.05 },
    ElementProps { atomic_mass: 15.999, e0_redox_v: 1.23, density_kg_m3: 1141.0, t_melt_k: 54.0, t_boil_k: 90.0, specific_heat_j_kgk: 918.0, resistivity_ohm_m: 1e12, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 0.0, base_hardness: 0.1, metallicity: 0.0, bio_toxicity: 0.0 },
    ElementProps { atomic_mass: 22.990, e0_redox_v: -2.71, density_kg_m3: 968.0, t_melt_k: 371.0, t_boil_k: 1156.0, specific_heat_j_kgk: 1230.0, resistivity_ohm_m: 4.77e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 752.0, base_hardness: 0.5, metallicity: 1.0, bio_toxicity: 0.02 },
    ElementProps { atomic_mass: 24.305, e0_redox_v: -2.37, density_kg_m3: 1738.0, t_melt_k: 923.0, t_boil_k: 1363.0, specific_heat_j_kgk: 1020.0, resistivity_ohm_m: 4.39e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 1138.0, base_hardness: 2.5, metallicity: 1.0, bio_toxicity: 0.0 },
    ElementProps { atomic_mass: 26.982, e0_redox_v: -1.66, density_kg_m3: 2700.0, t_melt_k: 933.0, t_boil_k: 2743.0, specific_heat_j_kgk: 897.0, resistivity_ohm_m: 2.65e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 1055.0, base_hardness: 2.75, metallicity: 1.0, bio_toxicity: 0.05 },
    ElementProps { atomic_mass: 28.085, e0_redox_v: -0.86, density_kg_m3: 2329.0, t_melt_k: 1687.0, t_boil_k: 3538.0, specific_heat_j_kgk: 705.0, resistivity_ohm_m: 1e3, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 856.0, base_hardness: 6.5, metallicity: 0.25, bio_toxicity: 0.0 },
    ElementProps { atomic_mass: 30.974, e0_redox_v: -0.50, density_kg_m3: 1823.0, t_melt_k: 317.0, t_boil_k: 553.0, specific_heat_j_kgk: 769.0, resistivity_ohm_m: 1e9, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 540.0, base_hardness: 0.5, metallicity: 0.0, bio_toxicity: 0.25 },
    ElementProps { atomic_mass: 32.06, e0_redox_v: 0.14, density_kg_m3: 2070.0, t_melt_k: 388.0, t_boil_k: 718.0, specific_heat_j_kgk: 710.0, resistivity_ohm_m: 1e15, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 300.0, base_hardness: 2.0, metallicity: 0.0, bio_toxicity: 0.18 },
    ElementProps { atomic_mass: 35.45, e0_redox_v: 1.36, density_kg_m3: 1562.0, t_melt_k: 172.0, t_boil_k: 239.0, specific_heat_j_kgk: 479.0, resistivity_ohm_m: 1e12, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 120.0, base_hardness: 0.1, metallicity: 0.0, bio_toxicity: 0.35 },
    ElementProps { atomic_mass: 39.098, e0_redox_v: -2.93, density_kg_m3: 862.0, t_melt_k: 336.0, t_boil_k: 1032.0, specific_heat_j_kgk: 757.0, resistivity_ohm_m: 7.2e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 644.0, base_hardness: 0.4, metallicity: 1.0, bio_toxicity: 0.02 },
    ElementProps { atomic_mass: 40.078, e0_redox_v: -2.87, density_kg_m3: 1550.0, t_melt_k: 1115.0, t_boil_k: 1757.0, specific_heat_j_kgk: 647.0, resistivity_ohm_m: 3.36e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 1208.0, base_hardness: 1.75, metallicity: 1.0, bio_toxicity: 0.0 },
    ElementProps { atomic_mass: 47.867, e0_redox_v: -1.63, density_kg_m3: 4506.0, t_melt_k: 1941.0, t_boil_k: 3560.0, specific_heat_j_kgk: 523.0, resistivity_ohm_m: 4.2e-7, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 889.0, base_hardness: 6.0, metallicity: 1.0, bio_toxicity: 0.0 },
    ElementProps { atomic_mass: 55.845, e0_redox_v: -0.44, density_kg_m3: 7874.0, t_melt_k: 1811.0, t_boil_k: 3134.0, specific_heat_j_kgk: 449.0, resistivity_ohm_m: 9.71e-8, relative_permeability: 200.0, oxide_gibbs_kj_mol_o2: 502.0, base_hardness: 4.5, metallicity: 1.0, bio_toxicity: 0.02 },
    ElementProps { atomic_mass: 58.933, e0_redox_v: -0.28, density_kg_m3: 8900.0, t_melt_k: 1768.0, t_boil_k: 3200.0, specific_heat_j_kgk: 421.0, resistivity_ohm_m: 6.24e-8, relative_permeability: 70.0, oxide_gibbs_kj_mol_o2: 428.0, base_hardness: 5.0, metallicity: 1.0, bio_toxicity: 0.15 },
    ElementProps { atomic_mass: 58.693, e0_redox_v: -0.25, density_kg_m3: 8908.0, t_melt_k: 1728.0, t_boil_k: 3003.0, specific_heat_j_kgk: 444.0, resistivity_ohm_m: 6.93e-8, relative_permeability: 90.0, oxide_gibbs_kj_mol_o2: 423.0, base_hardness: 4.0, metallicity: 1.0, bio_toxicity: 0.15 },
    ElementProps { atomic_mass: 63.546, e0_redox_v: 0.34, density_kg_m3: 8960.0, t_melt_k: 1358.0, t_boil_k: 2835.0, specific_heat_j_kgk: 385.0, resistivity_ohm_m: 1.68e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 292.0, base_hardness: 3.0, metallicity: 1.0, bio_toxicity: 0.12 },
    ElementProps { atomic_mass: 65.38, e0_redox_v: -0.76, density_kg_m3: 7140.0, t_melt_k: 693.0, t_boil_k: 1180.0, specific_heat_j_kgk: 388.0, resistivity_ohm_m: 5.9e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 636.0, base_hardness: 2.5, metallicity: 1.0, bio_toxicity: 0.08 },
    ElementProps { atomic_mass: 118.71, e0_redox_v: -0.14, density_kg_m3: 7265.0, t_melt_k: 505.0, t_boil_k: 2875.0, specific_heat_j_kgk: 228.0, resistivity_ohm_m: 1.15e-7, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 519.0, base_hardness: 1.7, metallicity: 1.0, bio_toxicity: 0.05 },
    ElementProps { atomic_mass: 207.2, e0_redox_v: -0.13, density_kg_m3: 11340.0, t_melt_k: 601.0, t_boil_k: 2022.0, specific_heat_j_kgk: 129.0, resistivity_ohm_m: 2.08e-7, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 376.0, base_hardness: 1.5, metallicity: 1.0, bio_toxicity: 0.85 },
    ElementProps { atomic_mass: 107.87, e0_redox_v: 0.80, density_kg_m3: 10490.0, t_melt_k: 1235.0, t_boil_k: 2435.0, specific_heat_j_kgk: 235.0, resistivity_ohm_m: 1.59e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 22.0, base_hardness: 2.7, metallicity: 1.0, bio_toxicity: 0.05 },
    ElementProps { atomic_mass: 196.97, e0_redox_v: 1.50, density_kg_m3: 19300.0, t_melt_k: 1337.0, t_boil_k: 3243.0, specific_heat_j_kgk: 129.0, resistivity_ohm_m: 2.44e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 0.0, base_hardness: 2.5, metallicity: 1.0, bio_toxicity: 0.0 },
    ElementProps { atomic_mass: 6.94, e0_redox_v: -3.04, density_kg_m3: 534.0, t_melt_k: 454.0, t_boil_k: 1603.0, specific_heat_j_kgk: 3582.0, resistivity_ohm_m: 9.28e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 1122.0, base_hardness: 0.6, metallicity: 1.0, bio_toxicity: 0.30 },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum BondPhase {
    Metallic = 0,
    IonicBrine = 1,
    #[default]
    CovalentNetwork = 2,
    MolecularOrg = 3,
    Gas = 4,
}

/// 40-byte sparse elemental composition
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MatterComp {
    pub grams: [f32; 6],
    pub oxidation: f32,
    pub order: f32,
    pub ids: [u8; 6],
    pub bond: BondPhase,
}

const _: () = assert!(core::mem::size_of::<MatterComp>() == 40);

impl Default for MatterComp {
    fn default() -> Self {
        Self {
            grams: [0.0; 6],
            oxidation: 0.0,
            order: 0.5,
            ids: [Element::EMPTY; 6],
            bond: BondPhase::CovalentNetwork,
        }
    }
}

impl MatterComp {
    pub fn from_pairs(
        pairs: &[(Element, f32)],
        oxidation: f32,
        order: f32,
        bond: BondPhase,
    ) -> Self {
        let mut comp = Self {
            grams: [0.0; 6],
            oxidation: clamp_finite(oxidation, 0.0, 1.0),
            order: clamp_finite(order, 0.0, 1.0),
            ids: [Element::EMPTY; 6],
            bond,
        };
        for &(el, g) in pairs {
            let _ = comp.try_add_element(el as u8, g);
        }
        comp
    }

    pub fn try_add_element(&mut self, el_id: u8, delta_g: f32) -> Result<(), ElementError> {
        if (el_id as usize) >= ELEMENT_COUNT {
            return Err(ElementError::InvalidElementId { id: el_id });
        }
        if !delta_g.is_finite() || delta_g < 0.0 {
            return Err(ElementError::NonFiniteAmount);
        }
        if delta_g == 0.0 {
            return Ok(());
        }
        for i in 0..6 {
            if self.ids[i] == el_id {
                let cur = if self.grams[i].is_finite() && self.grams[i] >= 0.0 {
                    self.grams[i]
                } else {
                    0.0
                };
                let next = cur + delta_g;
                if !next.is_finite() {
                    return Err(ElementError::NonFiniteAmount);
                }
                self.grams[i] = next + 0.0;
                return Ok(());
            }
        }
        for i in 0..6 {
            if self.ids[i] == Element::EMPTY || !self.grams[i].is_finite() || self.grams[i] <= 0.0
            {
                self.ids[i] = el_id;
                self.grams[i] = delta_g + 0.0;
                return Ok(());
            }
        }
        Err(ElementError::SlotTableFull)
    }

    pub fn take_element_id(&mut self, el_id: u8, req_g: f32) -> f32 {
        if (el_id as usize) >= ELEMENT_COUNT || !req_g.is_finite() || req_g <= 0.0 {
            return 0.0;
        }
        for i in 0..6 {
            if self.ids[i] == el_id {
                let cur = if self.grams[i].is_finite() && self.grams[i] > 0.0 {
                    self.grams[i]
                } else {
                    self.grams[i] = 0.0;
                    self.ids[i] = Element::EMPTY;
                    return 0.0;
                };
                let taken = req_g.min(cur);
                let rem = cur - taken;
                if rem <= 1e-6 || !rem.is_finite() {
                    self.grams[i] = 0.0;
                    self.ids[i] = Element::EMPTY;
                } else {
                    self.grams[i] = rem + 0.0;
                }
                return taken + 0.0;
            }
        }
        0.0
    }

    pub fn take_element(&mut self, el: Element, req_g: f32) -> f32 {
        self.take_element_id(el as u8, req_g)
    }

    pub fn total_grams(&self) -> f32 {
        let mut sum = 0.0f32;
        for i in 0..6 {
            let id = self.ids[i] as usize;
            let g = self.grams[i];
            if id < ELEMENT_COUNT && g.is_finite() && g > 0.0 {
                sum += g;
            }
        }
        if sum.is_finite() && sum >= 0.0 {
            sum + 0.0
        } else {
            0.0
        }
    }

    pub fn mass_kg(&self) -> f32 {
        self.total_grams() * 0.001
    }

    pub fn element_grams(&self, el: Element) -> f32 {
        let target = el as u8;
        let mut sum = 0.0f32;
        for i in 0..6 {
            if self.ids[i] == target {
                let g = self.grams[i];
                if g.is_finite() && g > 0.0 {
                    sum += g;
                }
            }
        }
        if sum.is_finite() && sum >= 0.0 {
            sum + 0.0
        } else {
            0.0
        }
    }

    pub fn element_fraction(&self, el: Element) -> f32 {
        let total = self.total_grams();
        if total <= 0.0 {
            return 0.0;
        }
        clamp_finite(self.element_grams(el) / total, 0.0, 1.0)
    }

    pub fn derive_mass_and_density(&self) -> (f32, f32) {
        let total_g = self.total_grams();
        if total_g <= 0.0 {
            return (0.0, 1000.0);
        }
        let mut vol_sum = 0.0f32;
        for i in 0..6 {
            let id = self.ids[i] as usize;
            let g = self.grams[i];
            if id < ELEMENT_COUNT && g.is_finite() && g > 0.0 {
                let rho = ELEMENT_TABLE[id].density_kg_m3.max(1.0);
                vol_sum += g / rho;
            }
        }
        let density = if vol_sum > 0.0 && vol_sum.is_finite() {
            clamp_finite(total_g / vol_sum, 0.1, 30_000.0)
        } else {
            1000.0
        };
        (total_g * 0.001, density)
    }

    pub fn derive_hardness(&self) -> f32 {
        let total_g = self.total_grams();
        if total_g <= 0.0 {
            return 0.0;
        }
        let ox = clamp_finite(self.oxidation, 0.0, 1.0);
        let order = clamp_finite(self.order, 0.0, 1.0);
        let mut base_h = 0.0f32;
        let mut metal_w = 0.0f32;
        let mut dom_frac = 0.0f32;
        let mut c_frac = 0.0f32;
        let mut fe_frac = 0.0f32;
        for i in 0..6 {
            let id = self.ids[i] as usize;
            let g = self.grams[i];
            if id < ELEMENT_COUNT && g.is_finite() && g > 0.0 {
                let w = g / total_g;
                let ep = &ELEMENT_TABLE[id];
                base_h += w * ep.base_hardness;
                metal_w += w * ep.metallicity;
                if w > dom_frac {
                    dom_frac = w;
                }
                if id == Element::C as usize {
                    c_frac += w;
                } else if id == Element::Fe as usize {
                    fe_frac += w;
                }
            }
        }
        // solid-solution strengthening peaks at 50/50
        let alloy_boost = 4.0 * dom_frac * (1.0 - dom_frac) * 2.2 * metal_w;
        // interstitial carbon hardening in iron-rich alloys
        let steel_boost = if fe_frac > 0.5 && c_frac > 0.0005 {
            let c_eff = clamp_finite(c_frac * 50.0, 0.0, 1.0);
            c_eff * 2.5 * (0.5 + 0.5 * order)
        } else {
            0.0
        };
        let phase_scale = match self.bond {
            BondPhase::Metallic => 1.0,
            BondPhase::CovalentNetwork => 1.15 - 0.15 * ox,
            BondPhase::IonicBrine => 0.45,
            BondPhase::MolecularOrg => 0.35,
            BondPhase::Gas => 0.0,
        };
        let order_factor = 0.8 + 0.4 * order;
        clamp_finite((base_h + alloy_boost + steel_boost) * phase_scale * order_factor, 0.0, 10.0)
    }

    pub fn derive_props(&self, temp_k: f32) -> DerivedMatterProps {
        let t_k = clamp_finite(temp_k, 1.0, 20_000.0);
        let total_g = self.total_grams();
        if total_g <= 0.0 {
            return DerivedMatterProps::default();
        }
        let ox = clamp_finite(self.oxidation, 0.0, 1.0);
        let order = clamp_finite(self.order, 0.0, 1.0);
        let (mass_kg, density_kg_m3) = self.derive_mass_and_density();

        let mut t_melt = 0.0f32;
        let mut t_boil = 0.0f32;
        let mut cp = 0.0f32;
        let mut rho_elec = 0.0f32;
        let mut mu_r = 0.0f32;
        let mut redox_v = 0.0f32;
        let mut gibbs = 0.0f32;
        let mut metal_w = 0.0f32;
        let mut metal_mass = 0.0f32;
        let mut metal_gibbs = 0.0f32;
        let mut bio_tox = 0.0f32;
        let mut c_g = 0.0f32;
        let mut h_g = 0.0f32;
        let mut o_g = 0.0f32;
        let mut n_g = 0.0f32;

        for i in 0..6 {
            let id = self.ids[i] as usize;
            let g = self.grams[i];
            if id < ELEMENT_COUNT && g.is_finite() && g > 0.0 {
                let w = g / total_g;
                let ep = &ELEMENT_TABLE[id];
                t_melt += w * ep.t_melt_k;
                t_boil += w * ep.t_boil_k;
                cp += w * ep.specific_heat_j_kgk;
                rho_elec += w * ep.resistivity_ohm_m;
                mu_r += w * ep.relative_permeability;
                redox_v += w * ep.e0_redox_v;
                gibbs += w * ep.oxide_gibbs_kj_mol_o2;
                metal_w += w * ep.metallicity;
                if ep.metallicity > 0.5 {
                    metal_mass += g;
                    metal_gibbs += g * ep.oxide_gibbs_kj_mol_o2;
                }
                bio_tox += w * ep.bio_toxicity;
                match id {
                    x if x == Element::C as usize => c_g += g,
                    x if x == Element::H as usize => h_g += g,
                    x if x == Element::O as usize => o_g += g,
                    x if x == Element::N as usize => n_g += g,
                    _ => {}
                }
            }
        }

        let eff_gibbs = if metal_mass > 0.0 {
            metal_gibbs / metal_mass
        } else {
            gibbs
        };

        let hardness = self.derive_hardness();
        let ductility = match self.bond {
            BondPhase::Metallic => clamp_finite(0.85 * metal_w * (1.0 - 0.6 * ox) * (1.1 - 0.3 * order), 0.0, 1.0),
            BondPhase::MolecularOrg => clamp_finite(0.65 * (1.0 - 0.3 * ox), 0.0, 1.0),
            BondPhase::IonicBrine => 0.1,
            BondPhase::CovalentNetwork => clamp_finite(0.08 * (1.0 - 0.5 * ox), 0.0, 0.3),
            BondPhase::Gas => 0.0,
        };
        let tensile_strength_pa = clamp_finite(
            hardness * 1.2e8 * (0.4 + 0.6 * order) * (1.0 - 0.4 * ox),
            0.0,
            5e9,
        );

        // resistivity penalized by oxidation and non-metallic bonds
        let bond_rho_mult = match self.bond {
            BondPhase::Metallic => 1.0 + ox * 1e4,
            BondPhase::IonicBrine => 1e4,
            BondPhase::CovalentNetwork => 1e8,
            BondPhase::MolecularOrg => 1e10,
            BondPhase::Gas => 1e12,
        };
        let resistivity_ohm_m = clamp_finite(
            (rho_elec * bond_rho_mult).max(1.5e-8),
            1.5e-8,
            1e16,
        );

        // wiedemann-franz: k = l * t / rho (l = 2.44e-8)
        let wf_k = 2.44e-8 * t_k / resistivity_ohm_m.max(1.5e-8);
        let thermal_conductivity_w_mk = clamp_finite(wf_k.max(0.02 + 0.5 * metal_w), 0.01, 500.0);

        // curie-limited ferromagnetism (fe curie temp ~1043 k)
        let relative_permeability = if t_k < 1043.0 && self.bond == BondPhase::Metallic {
            clamp_finite(1.0 + (mu_r - 1.0) * (1.0 - ox) * (1.0 - (t_k / 1043.0).powi(2)), 1.0, 1000.0)
        } else {
            1.0
        };

        // combustion enthalpy: c -> 32.8 mj/kg, h -> 120 mj/kg
        let c_frac = c_g / total_g;
        let h_frac = h_g / total_g;
        let o_frac = o_g / total_g;
        let n_frac = n_g / total_g;
        let raw_comb = (c_frac * 32.8e6 + h_frac * 120.0e6) * (1.0 - ox);
        let combustible_enthalpy_j_kg = clamp_finite(raw_comb, 0.0, 1.5e8);
        let ignition_temp_k = if combustible_enthalpy_j_kg > 1e5 {
            clamp_finite(520.0 + 300.0 * (1.0 - h_frac), 350.0, 1500.0)
        } else {
            9999.0
        };

        let org_frac = if self.bond == BondPhase::MolecularOrg {
            clamp_finite(c_frac + h_frac + o_frac + n_frac, 0.0, 1.0)
        } else {
            0.0
        };
        let hydration_fraction = clamp_finite((h_frac * 4.0).min(o_frac), 0.0, 1.0);
        let putrefaction_tox = if self.bond == BondPhase::MolecularOrg {
            clamp_finite(ox * 0.65, 0.0, 0.9)
        } else {
            0.0
        };
        let toxicity = clamp_finite(bio_tox + putrefaction_tox, 0.0, 1.0);
        let raw_kcal = org_frac * (c_frac * 9000.0 + h_frac * 4000.0 + n_frac * 2000.0);
        let edible_kcal_per_kg = clamp_finite(raw_kcal * (1.0 - 0.7 * ox) * (1.0 - 0.5 * bio_tox), 0.0, 10_000.0);
        let fermentability = clamp_finite(org_frac * (1.0 - ox), 0.0, 1.0);
        let spoilage_rate_per_day = if org_frac > 0.05 {
            clamp_finite(0.05 + 0.2 * hydration_fraction + 0.002 * (t_k - 273.15).max(0.0), 0.0, 1.0)
        } else {
            0.0
        };

        DerivedMatterProps {
            mass_kg,
            density_kg_m3,
            t_melt_k: clamp_finite(t_melt, 1.0, 10_000.0),
            t_boil_k: clamp_finite(t_boil.max(t_melt), 1.0, 12_000.0),
            specific_heat_j_kgk: clamp_finite(cp, 50.0, 20_000.0),
            hardness,
            ductility,
            tensile_strength_pa,
            resistivity_ohm_m,
            thermal_conductivity_w_mk,
            relative_permeability,
            redox_potential_v: clamp_finite(redox_v, -5.0, 5.0),
            oxide_gibbs_kj_mol_o2: clamp_finite(eff_gibbs, 0.0, 2000.0),
            combustible_enthalpy_j_kg,
            ignition_temp_k,
            edible_kcal_per_kg,
            hydration_fraction,
            fermentability,
            spoilage_rate_per_day,
            toxicity,
        }
    }
}

/// hardness lut by worldgen stratum mineral id (0..=23)
pub const fn stratum_hardness(mineral_id: u8) -> f32 {
    match mineral_id {
        0 => 1.5,
        1 => 1.2,
        2 | 17 => 7.0,
        3 | 19 => 3.5,
        4 | 18 => 2.0,
        5 | 13 => 2.2,
        6..=8 | 14..=16 => 4.2,
        9 | 10 | 21..=23 => 4.5,
        12 | 20 => 3.0,
        _ => 6.0,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DerivedMatterProps {
    pub mass_kg: f32,
    pub density_kg_m3: f32,
    pub t_melt_k: f32,
    pub t_boil_k: f32,
    pub specific_heat_j_kgk: f32,
    pub hardness: f32,
    pub ductility: f32,
    pub tensile_strength_pa: f32,
    pub resistivity_ohm_m: f32,
    pub thermal_conductivity_w_mk: f32,
    pub relative_permeability: f32,
    pub redox_potential_v: f32,
    pub oxide_gibbs_kj_mol_o2: f32,
    pub combustible_enthalpy_j_kg: f32,
    pub ignition_temp_k: f32,
    pub edible_kcal_per_kg: f32,
    pub hydration_fraction: f32,
    pub fermentability: f32,
    pub spoilage_rate_per_day: f32,
    pub toxicity: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReactionOutcome {
    pub net_heat_j: f32,
    pub gas_evolved: MatterComp,
    pub state_shift: f32,
}

fn move_element_exact(src: &mut MatterComp, dst: &mut MatterComp, el: Element, req_g: f32) -> f32 {
    let avail = src.element_grams(el);
    let req = req_g.min(avail);
    if !req.is_finite() || req <= 0.0 {
        return 0.0;
    }
    // probe first so src is untouched if dst would overflow slots
    let mut probe = *dst;
    if probe.try_add_element(el as u8, req).is_err() {
        return 0.0;
    }
    let taken = src.take_element(el, req);
    if taken > 0.0 && dst.try_add_element(el as u8, taken).is_ok() {
        taken
    } else {
        // rollback if rejected
        if taken > 0.0 {
            let _ = src.try_add_element(el as u8, taken);
        }
        0.0
    }
}

/// mass-conserving reduction, roasting, alloying, and combustion step
pub fn react_matter_pair(
    a: &mut MatterComp,
    b: &mut MatterComp,
    temp_k: f32,
    applied_voltage_v: f32,
    oxygen_available_g: f32,
    dt_s: f32,
) -> ReactionOutcome {
    let t_k = clamp_finite(temp_k, 1.0, 20_000.0);
    let voltage = clamp_finite(applied_voltage_v, 0.0, 100.0);
    let mut ox_avail = clamp_finite(oxygen_available_g, 0.0, 1e6);
    let dt = clamp_finite(dt_s, 0.0, 3600.0);

    let mut out = ReactionOutcome {
        net_heat_j: 0.0,
        gas_evolved: MatterComp {
            bond: BondPhase::Gas,
            ..MatterComp::default()
        },
        state_shift: 0.0,
    };
    if dt <= 0.0 {
        return out;
    }

    a.oxidation = clamp_finite(a.oxidation, 0.0, 1.0);
    b.oxidation = clamp_finite(b.oxidation, 0.0, 1.0);
    a.order = clamp_finite(a.order, 0.0, 1.0);
    b.order = clamp_finite(b.order, 0.0, 1.0);

    // exothermic combustion (c -> co2, h -> h2o) when o is present as gas
    if t_k >= 550.0 && ox_avail > 0.0 {
        let fuel_c = a.element_grams(Element::C);
        let fuel_h = a.element_grams(Element::H);
        let o_in_b = if b.bond == BondPhase::Gas {
            b.element_grams(Element::O)
        } else {
            0.0
        };
        let o_cap = ox_avail.min(o_in_b);
        if fuel_c > 0.0 && o_cap > 0.0 {
            // c + o2 -> co2 (mass ratio o/c = 32/12 = 2.667)
            let rate = clamp_finite(0.15 * dt, 0.0, 1.0);
            let c_react = (fuel_c * rate).min(o_cap / 2.667);
            let o_react = c_react * 2.667;
            if c_react > 1e-4 && o_react > 1e-4 {
                let mut probe = out.gas_evolved;
                if probe.try_add_element(Element::C as u8, c_react).is_ok()
                    && probe.try_add_element(Element::O as u8, o_react).is_ok()
                {
                    let mc = move_element_exact(a, &mut out.gas_evolved, Element::C, c_react);
                    let mo = move_element_exact(b, &mut out.gas_evolved, Element::O, o_react);
                    ox_avail = (ox_avail - mo).max(0.0);
                    if mc > 0.0 && mo > 0.0 {
                        out.net_heat_j += mc * 32_800.0; // 32.8 kj/g
                        out.state_shift += clamp_finite(mc * 0.01, 0.0, 1.0);
                    }
                }
            }
        }
        if fuel_h > 0.0 && b.bond == BondPhase::Gas && ox_avail > 0.0 {
            let o_rem = ox_avail.min(b.element_grams(Element::O));
            if o_rem > 0.0 {
                // 2h2 + o2 -> 2h2o (mass ratio o/h = 8)
                let rate = clamp_finite(0.2 * dt, 0.0, 1.0);
                let h_react = (fuel_h * rate).min(o_rem / 8.0);
                let o_react = h_react * 8.0;
                if h_react > 1e-4 && o_react > 1e-4 {
                    let mut probe = out.gas_evolved;
                    if probe.try_add_element(Element::H as u8, h_react).is_ok()
                        && probe.try_add_element(Element::O as u8, o_react).is_ok()
                    {
                        let mh = move_element_exact(a, &mut out.gas_evolved, Element::H, h_react);
                        let mo = move_element_exact(b, &mut out.gas_evolved, Element::O, o_react);
                        ox_avail = (ox_avail - mo).max(0.0);
                        if mh > 0.0 && mo > 0.0 {
                            out.net_heat_j += mh * 120_000.0; // 120.0 kj/g
                            out.state_shift += clamp_finite(mh * 0.01, 0.0, 1.0);
                        }
                    }
                }
            }
        }
    }

    // aerobic sulfide roasting: 2 ms + 3 o2 -> 2 mo + 2 so2
    if t_k >= 750.0 && ox_avail > 0.0 && a.element_grams(Element::S) > 0.0 {
        let s_g = a.element_grams(Element::S);
        let o_src = if b.bond == BondPhase::Gas {
            ox_avail.min(b.element_grams(Element::O))
        } else {
            0.0
        };
        let s_req = (s_g * 0.25 * clamp_finite(dt, 0.0, 1.0)).min(o_src);
        let o_req = s_req;
        if s_req > 1e-4 && o_req > 1e-4 {
            let mut probe = out.gas_evolved;
            if probe.try_add_element(Element::S as u8, s_req).is_ok()
                && probe.try_add_element(Element::O as u8, o_req).is_ok()
            {
                let ms = move_element_exact(a, &mut out.gas_evolved, Element::S, s_req);
                let mo = move_element_exact(b, &mut out.gas_evolved, Element::O, o_req);
                if ms > 0.0 && mo > 0.0 {
                    a.oxidation = clamp_finite(a.oxidation + 0.2, 0.0, 1.0);
                    out.net_heat_j += (ms + mo) * 4_500.0;
                    out.state_shift += 0.2;
                }
            }
        }
    }

    // ellingham thermal reduction (carbon line vs metal oxide line)
    let pa = a.derive_props(t_k);
    let pb = b.derive_props(t_k);
    let has_carbon_b = b.element_grams(Element::C) > 0.0;
    let has_carbon_a = a.element_grams(Element::C) > 0.0;
    let carbon_line_kj = 394.0 + 0.17 * t_k;

    let try_thermal_reduce = |oxide: &mut MatterComp,
                              reductant: &mut MatterComp,
                              oxide_gibbs: f32,
                              out: &mut ReactionOutcome| {
        // skip unroasted sulfides (0 g o) and oxides above carbon line (e.g. al2o3 at 1550 k)
        let o_g = oxide.element_grams(Element::O);
        let s_g = oxide.element_grams(Element::S);
        if oxide.oxidation <= 0.01 || o_g <= 0.0 || (s_g > 0.0 && o_g <= 1e-4) {
            return;
        }
        if t_k < 950.0 || carbon_line_kj <= oxide_gibbs {
            return;
        }
        let c_g = reductant.element_grams(Element::C);
        if c_g <= 0.0 {
            return;
        }
        let rate = clamp_finite(0.08 * dt, 0.0, 0.5);
        let red_frac = rate * oxide.oxidation;
        let o_take = (o_g * red_frac).min(c_g * 2.667);
        let c_take = o_take / 2.667;
        if o_take > 1e-4 && c_take > 1e-4 {
            let mo = move_element_exact(oxide, &mut out.gas_evolved, Element::O, o_take);
            let mc = move_element_exact(reductant, &mut out.gas_evolved, Element::C, c_take);
            if mo > 0.0 && mc > 0.0 {
                oxide.oxidation = clamp_finite(oxide.oxidation - (mo / o_g), 0.0, 1.0);
                if oxide.oxidation < 0.25 && oxide.element_grams(Element::S) <= 0.0 {
                    oxide.bond = BondPhase::Metallic;
                }
                out.net_heat_j -= (oxide_gibbs - 394.0).max(0.0) * mo * 10.0;
                out.state_shift += clamp_finite(mo / o_g, 0.0, 1.0);
            }
        }
    };

    if has_carbon_b {
        try_thermal_reduce(a, b, pa.oxide_gibbs_kj_mol_o2, &mut out);
    } else if has_carbon_a {
        try_thermal_reduce(b, a, pb.oxide_gibbs_kj_mol_o2, &mut out);
    }

    // electrolytic reduction: v_decomp ≈ dg / 386
    let try_electro_reduce = |target: &mut MatterComp, props: &DerivedMatterProps, out: &mut ReactionOutcome| {
        if target.oxidation <= 0.01 || voltage <= 0.0 {
            return;
        }
        let v_decomp = (props.oxide_gibbs_kj_mol_o2 / 386.0).max(0.5);
        if voltage >= v_decomp && (t_k >= 900.0 || target.bond == BondPhase::IonicBrine) {
            let prev_ox = target.oxidation;
            let over_v = clamp_finite(voltage - v_decomp, 0.0, 20.0);
            let delta_ox = clamp_finite(0.03 * over_v * dt, 0.0, prev_ox);
            target.oxidation = clamp_finite(prev_ox - delta_ox, 0.0, 1.0);
            let o_g = target.element_grams(Element::O);
            if o_g > 0.0 && prev_ox > 0.0 {
                let _ = move_element_exact(
                    target,
                    &mut out.gas_evolved,
                    Element::O,
                    o_g * (delta_ox / prev_ox),
                );
            }
            if target.oxidation < 0.2 {
                target.bond = BondPhase::Metallic;
            }
            out.state_shift += delta_ox;
        }
    };
    try_electro_reduce(a, &pa, &mut out);
    try_electro_reduce(b, &pb, &mut out);

    // molten alloy mixing above melt temp
    if a.bond == BondPhase::Metallic
        && b.bond == BondPhase::Metallic
        && t_k >= pa.t_melt_k.max(pb.t_melt_k)
    {
        let mix_rate = clamp_finite(0.05 * dt, 0.0, 0.25);
        let mut moved = false;
        for i in 0..6 {
            let id = b.ids[i];
            let g = b.grams[i];
            if (id as usize) < ELEMENT_COUNT && g.is_finite() && g > 0.0 {
                let req = g * mix_rate;
                let mut probe = *a;
                if probe.try_add_element(id, req).is_ok() {
                    let taken = b.take_element_id(id, req);
                    if taken > 0.0 {
                        let _ = a.try_add_element(id, taken);
                        moved = true;
                    }
                }
            }
        }
        if moved {
            out.state_shift += mix_rate;
        }
    }

    out.net_heat_j = clamp_finite(out.net_heat_j, -1e9, 1e9);
    out.state_shift = clamp_finite(out.state_shift, 0.0, 10.0);
    out
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BiochemOutcome {
    pub heat_j: f32,
    pub gas_evolved: MatterComp,
    pub fermented_shift: f32,
    pub spoilage_shift: f32,
}

/// step anaerobic fermentation vs aerobic putrefaction/spoilage
pub fn step_biochemistry(
    comp: &mut MatterComp,
    temp_k: f32,
    moisture: f32,
    anaerobic: bool,
    dt_days: f32,
) -> BiochemOutcome {
    let mut out = BiochemOutcome {
        heat_j: 0.0,
        gas_evolved: MatterComp {
            bond: BondPhase::Gas,
            ..MatterComp::default()
        },
        fermented_shift: 0.0,
        spoilage_shift: 0.0,
    };
    if !temp_k.is_finite()
        || !moisture.is_finite()
        || !dt_days.is_finite()
        || !(276.0..=335.0).contains(&temp_k)
        || moisture < 0.1
        || dt_days <= 0.0
    {
        return out;
    }
    let dt = clamp_finite(dt_days, 0.0, 365.0);
    let moist = clamp_finite(moisture, 0.1, 1.0);
    let total_g = comp.total_grams();
    if total_g <= 0.0 || comp.bond != BondPhase::MolecularOrg {
        return out;
    }

    // optimal bio rate near 300 k
    let temp_factor = clamp_finite(1.0 - ((temp_k - 300.0).abs() / 35.0), 0.1, 1.0);
    let rate = clamp_finite(0.09 * dt * moist * temp_factor, 0.0, 0.9);

    if anaerobic {
        // fermentation preserves calories and lowers oxidation
        comp.order = clamp_finite(comp.order - 0.1 * rate, 0.0, 1.0);
        comp.oxidation = clamp_finite(comp.oxidation * (1.0 - 0.25 * rate), 0.0, 1.0);
        out.fermented_shift = rate;
        out.heat_j = clamp_finite(total_g * rate * 12.0, 0.0, 1e6);
    } else {
        // aerobic putrefaction oxidizes organics and raises toxicity
        comp.oxidation = clamp_finite(comp.oxidation + rate * 0.95, 0.0, 1.0);
        comp.order = clamp_finite(comp.order - 0.25 * rate, 0.0, 1.0);
        out.spoilage_shift = rate;
        out.heat_j = clamp_finite(total_g * rate * 25.0, 0.0, 1e6);
    }

    out
}
