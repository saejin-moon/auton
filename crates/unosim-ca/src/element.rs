//! V5 Sparse Periodic-Element Stoichiometry (`40 B` exact SoA `MatterComp`),
//! continuous thermodynamic/redox/biochemical material properties, and
//! mass-conserving physical reactions (zero named recipes or tech enums).

use serde::{Deserialize, Serialize};
use unosim_core::math::{clamp_finite, powf};

/// Number of fundamental crustal/biological periodic elements modeled.
pub const ELEMENT_COUNT: usize = 24;

/// Fundamental periodic element indices (universal chemistry, zero tech names).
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

/// Physical properties for one element in SI units.
#[derive(Debug, Clone, Copy)]
pub struct ElementProps {
    pub atomic_mass: f32,
    /// Standard electrode reduction potential E° (Volts vs SHE).
    pub e0_redox_v: f32,
    /// Solid/liquid reference density (kg/m^3).
    pub density_kg_m3: f32,
    /// Pure melting point (K).
    pub t_melt_k: f32,
    /// Pure boiling point (K).
    pub t_boil_k: f32,
    /// Specific heat capacity (J / (kg·K)).
    pub specific_heat_j_kgk: f32,
    /// Electrical resistivity at 293 K (Ohm·m).
    pub resistivity_ohm_m: f32,
    /// Relative magnetic permeability (dimensionless, >= 1.0).
    pub relative_permeability: f32,
    /// Magnitude of oxide Gibbs formation free energy |ΔG°_f| per mol O2 (kJ/mol).
    /// Higher = harder to reduce thermally (e.g. Al2O3 > SiO2 > FeO > Cu2O).
    pub oxide_gibbs_kj_mol_o2: f32,
    /// Mohs-scaled intrinsic hardness (pure reduced phase).
    pub base_hardness: f32,
    /// Intrinsic metal/non-metal classification (`1.0` = metallic, `0.0` = non-metal).
    pub metallicity: f32,
    /// Intrinsic biological toxicity factor for soluble/free ions (`0.0..1.0`).
    pub bio_toxicity: f32,
}

/// Physical constants for the 24 modeled elements (SI units).
pub const ELEMENT_TABLE: [ElementProps; ELEMENT_COUNT] = [
    // 0: H
    ElementProps { atomic_mass: 1.008, e0_redox_v: 0.00, density_kg_m3: 70.0, t_melt_k: 14.0, t_boil_k: 20.0, specific_heat_j_kgk: 14300.0, resistivity_ohm_m: 1e12, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 457.0, base_hardness: 0.1, metallicity: 0.0, bio_toxicity: 0.0 },
    // 1: C
    ElementProps { atomic_mass: 12.011, e0_redox_v: 0.21, density_kg_m3: 2100.0, t_melt_k: 3800.0, t_boil_k: 4300.0, specific_heat_j_kgk: 710.0, resistivity_ohm_m: 3.5e-5, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 394.0, base_hardness: 2.0, metallicity: 0.15, bio_toxicity: 0.0 },
    // 2: N
    ElementProps { atomic_mass: 14.007, e0_redox_v: 0.96, density_kg_m3: 808.0, t_melt_k: 63.0, t_boil_k: 77.0, specific_heat_j_kgk: 1040.0, resistivity_ohm_m: 1e12, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 86.0, base_hardness: 0.1, metallicity: 0.0, bio_toxicity: 0.05 },
    // 3: O
    ElementProps { atomic_mass: 15.999, e0_redox_v: 1.23, density_kg_m3: 1141.0, t_melt_k: 54.0, t_boil_k: 90.0, specific_heat_j_kgk: 918.0, resistivity_ohm_m: 1e12, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 0.0, base_hardness: 0.1, metallicity: 0.0, bio_toxicity: 0.0 },
    // 4: Na
    ElementProps { atomic_mass: 22.990, e0_redox_v: -2.71, density_kg_m3: 968.0, t_melt_k: 371.0, t_boil_k: 1156.0, specific_heat_j_kgk: 1230.0, resistivity_ohm_m: 4.77e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 752.0, base_hardness: 0.5, metallicity: 1.0, bio_toxicity: 0.02 },
    // 5: Mg
    ElementProps { atomic_mass: 24.305, e0_redox_v: -2.37, density_kg_m3: 1738.0, t_melt_k: 923.0, t_boil_k: 1363.0, specific_heat_j_kgk: 1020.0, resistivity_ohm_m: 4.39e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 1138.0, base_hardness: 2.5, metallicity: 1.0, bio_toxicity: 0.0 },
    // 6: Al
    ElementProps { atomic_mass: 26.982, e0_redox_v: -1.66, density_kg_m3: 2700.0, t_melt_k: 933.0, t_boil_k: 2743.0, specific_heat_j_kgk: 897.0, resistivity_ohm_m: 2.65e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 1055.0, base_hardness: 2.75, metallicity: 1.0, bio_toxicity: 0.05 },
    // 7: Si
    ElementProps { atomic_mass: 28.085, e0_redox_v: -0.86, density_kg_m3: 2329.0, t_melt_k: 1687.0, t_boil_k: 3538.0, specific_heat_j_kgk: 705.0, resistivity_ohm_m: 1e3, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 856.0, base_hardness: 6.5, metallicity: 0.25, bio_toxicity: 0.0 },
    // 8: P
    ElementProps { atomic_mass: 30.974, e0_redox_v: -0.50, density_kg_m3: 1823.0, t_melt_k: 317.0, t_boil_k: 553.0, specific_heat_j_kgk: 769.0, resistivity_ohm_m: 1e9, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 540.0, base_hardness: 0.5, metallicity: 0.0, bio_toxicity: 0.25 },
    // 9: S
    ElementProps { atomic_mass: 32.06, e0_redox_v: 0.14, density_kg_m3: 2070.0, t_melt_k: 388.0, t_boil_k: 718.0, specific_heat_j_kgk: 710.0, resistivity_ohm_m: 1e15, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 300.0, base_hardness: 2.0, metallicity: 0.0, bio_toxicity: 0.18 },
    // 10: Cl
    ElementProps { atomic_mass: 35.45, e0_redox_v: 1.36, density_kg_m3: 1562.0, t_melt_k: 172.0, t_boil_k: 239.0, specific_heat_j_kgk: 479.0, resistivity_ohm_m: 1e12, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 120.0, base_hardness: 0.1, metallicity: 0.0, bio_toxicity: 0.35 },
    // 11: K
    ElementProps { atomic_mass: 39.098, e0_redox_v: -2.93, density_kg_m3: 862.0, t_melt_k: 336.0, t_boil_k: 1032.0, specific_heat_j_kgk: 757.0, resistivity_ohm_m: 7.2e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 644.0, base_hardness: 0.4, metallicity: 1.0, bio_toxicity: 0.02 },
    // 12: Ca
    ElementProps { atomic_mass: 40.078, e0_redox_v: -2.87, density_kg_m3: 1550.0, t_melt_k: 1115.0, t_boil_k: 1757.0, specific_heat_j_kgk: 647.0, resistivity_ohm_m: 3.36e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 1208.0, base_hardness: 1.75, metallicity: 1.0, bio_toxicity: 0.0 },
    // 13: Ti
    ElementProps { atomic_mass: 47.867, e0_redox_v: -1.63, density_kg_m3: 4506.0, t_melt_k: 1941.0, t_boil_k: 3560.0, specific_heat_j_kgk: 523.0, resistivity_ohm_m: 4.2e-7, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 889.0, base_hardness: 6.0, metallicity: 1.0, bio_toxicity: 0.0 },
    // 14: Fe
    ElementProps { atomic_mass: 55.845, e0_redox_v: -0.44, density_kg_m3: 7874.0, t_melt_k: 1811.0, t_boil_k: 3134.0, specific_heat_j_kgk: 449.0, resistivity_ohm_m: 9.71e-8, relative_permeability: 200.0, oxide_gibbs_kj_mol_o2: 502.0, base_hardness: 4.5, metallicity: 1.0, bio_toxicity: 0.02 },
    // 15: Co
    ElementProps { atomic_mass: 58.933, e0_redox_v: -0.28, density_kg_m3: 8900.0, t_melt_k: 1768.0, t_boil_k: 3200.0, specific_heat_j_kgk: 421.0, resistivity_ohm_m: 6.24e-8, relative_permeability: 70.0, oxide_gibbs_kj_mol_o2: 428.0, base_hardness: 5.0, metallicity: 1.0, bio_toxicity: 0.15 },
    // 16: Ni
    ElementProps { atomic_mass: 58.693, e0_redox_v: -0.25, density_kg_m3: 8908.0, t_melt_k: 1728.0, t_boil_k: 3003.0, specific_heat_j_kgk: 444.0, resistivity_ohm_m: 6.93e-8, relative_permeability: 90.0, oxide_gibbs_kj_mol_o2: 423.0, base_hardness: 4.0, metallicity: 1.0, bio_toxicity: 0.15 },
    // 17: Cu
    ElementProps { atomic_mass: 63.546, e0_redox_v: 0.34, density_kg_m3: 8960.0, t_melt_k: 1358.0, t_boil_k: 2835.0, specific_heat_j_kgk: 385.0, resistivity_ohm_m: 1.68e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 292.0, base_hardness: 3.0, metallicity: 1.0, bio_toxicity: 0.12 },
    // 18: Zn
    ElementProps { atomic_mass: 65.38, e0_redox_v: -0.76, density_kg_m3: 7140.0, t_melt_k: 693.0, t_boil_k: 1180.0, specific_heat_j_kgk: 388.0, resistivity_ohm_m: 5.9e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 636.0, base_hardness: 2.5, metallicity: 1.0, bio_toxicity: 0.08 },
    // 19: Sn
    ElementProps { atomic_mass: 118.71, e0_redox_v: -0.14, density_kg_m3: 7265.0, t_melt_k: 505.0, t_boil_k: 2875.0, specific_heat_j_kgk: 228.0, resistivity_ohm_m: 1.15e-7, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 519.0, base_hardness: 1.7, metallicity: 1.0, bio_toxicity: 0.05 },
    // 20: Pb
    ElementProps { atomic_mass: 207.2, e0_redox_v: -0.13, density_kg_m3: 11340.0, t_melt_k: 601.0, t_boil_k: 2022.0, specific_heat_j_kgk: 129.0, resistivity_ohm_m: 2.08e-7, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 376.0, base_hardness: 1.5, metallicity: 1.0, bio_toxicity: 0.85 },
    // 21: Ag
    ElementProps { atomic_mass: 107.87, e0_redox_v: 0.80, density_kg_m3: 10490.0, t_melt_k: 1235.0, t_boil_k: 2435.0, specific_heat_j_kgk: 235.0, resistivity_ohm_m: 1.59e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 22.0, base_hardness: 2.7, metallicity: 1.0, bio_toxicity: 0.05 },
    // 22: Au
    ElementProps { atomic_mass: 196.97, e0_redox_v: 1.50, density_kg_m3: 19300.0, t_melt_k: 1337.0, t_boil_k: 3243.0, specific_heat_j_kgk: 129.0, resistivity_ohm_m: 2.44e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 0.0, base_hardness: 2.5, metallicity: 1.0, bio_toxicity: 0.0 },
    // 23: Li
    ElementProps { atomic_mass: 6.94, e0_redox_v: -3.04, density_kg_m3: 534.0, t_melt_k: 454.0, t_boil_k: 1603.0, specific_heat_j_kgk: 3582.0, resistivity_ohm_m: 9.28e-8, relative_permeability: 1.0, oxide_gibbs_kj_mol_o2: 1122.0, base_hardness: 0.6, metallicity: 1.0, bio_toxicity: 0.30 },
];

/// Dominant chemical bonding phase of a physical parcel.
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

/// Exact 40-byte SoA sparse elemental composition (`4-byte` aligned fields first).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MatterComp {
    pub grams: [f32; 6],
    /// `0.0` = fully reduced pure metal/element -> `1.0` = fully oxidized ore/ash/mineral.
    pub oxidation: f32,
    /// Structural crystallinity / polymer cross-linking (`0.0` amorphous/simple -> `1.0` ordered).
    pub order: f32,
    /// Element indices (`0..24`), or `Element::EMPTY` (`255`) for unused slots.
    pub ids: [u8; 6],
    pub bond: BondPhase,
}

const _: () = assert!(std::mem::size_of::<MatterComp>() == 40);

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
    pub fn from_pairs(pairs: &[(Element, f32)], oxidation: f32, order: f32, bond: BondPhase) -> Self {
        let mut c = Self {
            oxidation: oxidation.clamp(0.0, 1.0),
            order: order.clamp(0.0, 1.0),
            bond,
            ..Default::default()
        };
        for &(el, g) in pairs {
            if g > 0.0 {
                c.add_element(el as u8, g);
            }
        }
        c
    }

    /// Add `delta_g` grams of element `el_id` into existing or free slot (mass-conserving).
    pub fn add_element(&mut self, el_id: u8, delta_g: f32) -> bool {
        if delta_g <= 0.0 || (el_id as usize) >= ELEMENT_COUNT {
            return false;
        }
        let mut free_slot = None;
        for i in 0..6 {
            if self.ids[i] == el_id {
                self.grams[i] += delta_g;
                return true;
            }
            if (self.ids[i] == Element::EMPTY || self.grams[i] <= 1e-6) && free_slot.is_none() {
                free_slot = Some(i);
            }
        }
        if let Some(s) = free_slot {
            self.ids[s] = el_id;
            self.grams[s] = delta_g;
            true
        } else {
            // Merge into smallest slot only if completely full (avoid silent drop by checking callers)
            false
        }
    }

    /// Remove up to `req_g` grams of element `el_id`, returning exact removed grams.
    pub fn take_element_id(&mut self, el_id: u8, req_g: f32) -> f32 {
        if req_g <= 0.0 {
            return 0.0;
        }
        for i in 0..6 {
            if self.ids[i] == el_id {
                let taken = self.grams[i].min(req_g);
                self.grams[i] -= taken;
                if self.grams[i] <= 1e-6 {
                    self.grams[i] = 0.0;
                    self.ids[i] = Element::EMPTY;
                }
                return taken;
            }
        }
        0.0
    }

    #[inline]
    pub fn take_element(&mut self, el: Element, req_g: f32) -> f32 {
        self.take_element_id(el as u8, req_g)
    }

    #[inline]
    pub fn total_grams(&self) -> f32 {
        let mut s = 0.0_f32;
        for i in 0..6 {
            if self.ids[i] != Element::EMPTY {
                s += self.grams[i];
            }
        }
        s
    }

    #[inline]
    pub fn mass_kg(&self) -> f32 {
        self.total_grams() * 0.001
    }

    #[inline]
    pub fn element_grams(&self, el: Element) -> f32 {
        let id = el as u8;
        for i in 0..6 {
            if self.ids[i] == id {
                return self.grams[i];
            }
        }
        0.0
    }

    #[inline]
    pub fn element_fraction(&self, el: Element) -> f32 {
        let tot = self.total_grams();
        if tot <= 1e-6 {
            0.0
        } else {
            self.element_grams(el) / tot
        }
    }

    /// Compute continuous physical/chemical/biochemical properties strictly from `MatterComp` and `temp_k`.
    pub fn derive_props(&self, temp_k: f32) -> DerivedMatterProps {
        let tot = self.total_grams();
        if tot <= 1e-6 {
            return DerivedMatterProps::default();
        }

        let temp_k = clamp_finite(temp_k, 1.0, 20_000.0);
        let mut density = 0.0_f32;
        let mut t_melt = 0.0_f32;
        let mut t_boil = 0.0_f32;
        let mut c_p = 0.0_f32;
        let mut perm = 0.0_f32;
        let mut redox = 0.0_f32;
        let mut redox_w = 0.0_f32;
        let mut hard = 0.0_f32;
        let mut metal_frac = 0.0_f32;
        let mut max_metal_w = 0.0_f32;
        let mut inv_rho_sum = 0.0_f32;
        let mut tox = 0.0_f32;
        let mut oxide_gibbs = 0.0_f32;
        let mut oxide_w = 0.0_f32;

        for i in 0..6 {
            let id = self.ids[i];
            if id == Element::EMPTY || (id as usize) >= ELEMENT_COUNT || !self.grams[i].is_finite() || self.grams[i] <= 1e-6 {
                continue;
            }
            let w = self.grams[i] / tot;
            let ep = &ELEMENT_TABLE[id as usize];
            density += w * ep.density_kg_m3;
            t_melt += w * ep.t_melt_k;
            t_boil += w * ep.t_boil_k;
            c_p += w * ep.specific_heat_j_kgk;
            perm += w * ep.relative_permeability;
            hard += w * ep.base_hardness;
            metal_frac += w * ep.metallicity;
            inv_rho_sum += w / ep.resistivity_ohm_m.max(1e-9);
            tox += w * ep.bio_toxicity;
            if ep.metallicity > 0.5 {
                if w > max_metal_w {
                    max_metal_w = w;
                }
                redox += w * ep.e0_redox_v;
                redox_w += w;
                oxide_gibbs += w * ep.oxide_gibbs_kj_mol_o2;
                oxide_w += w;
            } else if id == Element::C as u8 || id == Element::Si as u8 {
                oxide_gibbs += w * ep.oxide_gibbs_kj_mol_o2;
                oxide_w += w;
            }
        }

        let c_f = self.element_fraction(Element::C);
        let h_f = self.element_fraction(Element::H);
        let o_f = self.element_fraction(Element::O);
        let n_f = self.element_fraction(Element::N);
        let si_f = self.element_fraction(Element::Si);
        let na_cl_f = self.element_fraction(Element::Na) + self.element_fraction(Element::Cl);
        let s_f = self.element_fraction(Element::S);

        // Smooth regular-solution mixing factor: 0 for pure metal, peaks smoothly at 1.0 for 50/50 alloy
        let mix_factor = if redox_w > 1e-4 {
            let dom_share = clamp_finite(max_metal_w / redox_w, 0.0, 1.0);
            clamp_finite(4.0 * dom_share * (1.0 - dom_share), 0.0, 1.0)
        } else {
            0.0
        };
        let mix_entropy = 0.14 * mix_factor;
        let interstitial_c = if self.bond == BondPhase::Metallic && metal_frac > 0.7 {
            clamp_finite(c_f * 25.0, 0.0, 1.0)
        } else {
            0.0
        };
        t_melt *= 1.0 - mix_entropy;
        if self.bond == BondPhase::CovalentNetwork {
            // Silicate/oxide ceramic networks have high melting/sintering stability
            t_melt = t_melt.max(1120.0 + 450.0 * si_f * self.order);
            density = density.max(1800.0);
        } else if self.bond == BondPhase::IonicBrine {
            // Aqueous/saline fluid behavior
            let water_like = clamp_finite((h_f * 9.0).min(o_f * 1.125), 0.0, 1.0);
            t_melt = 273.15 - 18.0 * na_cl_f + 600.0 * (1.0 - water_like);
            t_boil = 373.15 + 15.0 * na_cl_f + 900.0 * (1.0 - water_like);
            density = 1000.0 + 1150.0 * (1.0 - water_like);
        } else if self.bond == BondPhase::Gas {
            density = (density * 0.0012).max(0.15);
            t_melt = 50.0;
            t_boil = 100.0;
        }

        // Continuous hardness & ductility (smooth solid-solution strengthening, zero trace-impurity cliff)
        let alloy_boost = if self.bond == BondPhase::Metallic {
            1.0 + 0.45 * mix_factor
        } else {
            1.0
        };
        let hardness = match self.bond {
            BondPhase::Metallic => {
                (hard * alloy_boost * (1.0 - 0.55 * self.oxidation) + 3.2 * interstitial_c)
                    .clamp(0.5, 9.5)
            }
            BondPhase::CovalentNetwork => {
                (2.0 + 4.8 * self.order + 2.0 * si_f * self.order).clamp(0.5, 9.5)
            }
            BondPhase::MolecularOrg => (0.3 + 2.8 * self.order * (1.0 - 0.5 * self.oxidation)).clamp(0.2, 4.5),
            BondPhase::IonicBrine | BondPhase::Gas => 0.05,
        };

        let temp_softening = if temp_k > 0.65 * t_melt {
            ((temp_k - 0.65 * t_melt) / (0.35 * t_melt).max(1.0)).clamp(0.0, 0.9)
        } else {
            0.0
        };
        let ductility = match self.bond {
            BondPhase::Metallic => ((0.85 - 0.35 * interstitial_c - 0.65 * self.oxidation)
                + 0.4 * temp_softening)
                .clamp(0.05, 1.0),
            BondPhase::MolecularOrg => (0.90 - 0.55 * self.order + 0.25 * temp_softening).clamp(0.05, 1.0),
            BondPhase::CovalentNetwork => (0.65 * (1.0 - self.order) + 0.5 * temp_softening).clamp(0.02, 0.95),
            BondPhase::IonicBrine | BondPhase::Gas => 1.0,
        };
        let bond_cohesion = match self.bond {
            BondPhase::Metallic => 1.0,
            BondPhase::CovalentNetwork => 0.01 + 0.99 * self.order * self.order,
            BondPhase::MolecularOrg => 0.02 + 0.45 * self.order,
            BondPhase::IonicBrine | BondPhase::Gas => 0.001,
        };
        let tensile_strength_pa =
            hardness * 1.1e8 * bond_cohesion * (0.25 + 0.75 * ductility) * (1.0 - 0.7 * temp_softening);

        // Electrical resistivity: reduced metals conduct, oxides/covalents insulate, brines conduct ionically
        let resistivity_ohm_m = match self.bond {
            BondPhase::Metallic => {
                let base_r = 1.0 / inv_rho_sum.max(1e-12);
                let ox_penalty = if self.oxidation <= 1e-4 {
                    1.0
                } else {
                    powf(10.0, clamp_finite(self.oxidation, 0.0, 1.0) * 9.0)
                };
                clamp_finite(base_r * ox_penalty, 1.5e-8, 1e12)
            }
            BondPhase::IonicBrine => {
                let ion_strength = (na_cl_f + s_f + self.element_fraction(Element::K)).clamp(0.005, 1.0);
                (0.05 / ion_strength).clamp(0.04, 1e4)
            }
            BondPhase::CovalentNetwork | BondPhase::MolecularOrg => {
                // High-carbon pyrolyzed solids (low O, low H, high C) retain moderate graphite conductivity
                if c_f > 0.75 && self.oxidation < 0.25 {
                    5e-4
                } else {
                    1e9
                }
            }
            BondPhase::Gas => 1e14,
        };

        // Thermal conductivity via Wiedemann-Franz approximation + lattice term
        let thermal_conductivity_w_mk = if self.bond == BondPhase::Metallic && self.oxidation < 0.4 {
            (2.44e-8 * temp_k.max(200.0) / resistivity_ohm_m).clamp(5.0, 420.0)
        } else if self.bond == BondPhase::CovalentNetwork {
            (0.4 + 2.5 * self.order).clamp(0.2, 6.0)
        } else if self.bond == BondPhase::IonicBrine {
            0.6
        } else {
            0.18
        };

        // Magnetic permeability only survives in reduced ferromagnetic phase below Curie (~1043 K)
        let relative_permeability = if self.bond == BondPhase::Metallic
            && self.oxidation < 0.45
            && temp_k < 1043.0
        {
            (1.0 + (perm - 1.0) * (1.0 - self.oxidation)).max(1.0)
        } else {
            1.0
        };

        // Combustible enthalpy (J/kg): reduced carbon/hydrogen molecules release ~15–45 MJ/kg
        let reduced_fuel = (c_f * 3.2e7 + h_f * 1.2e8 + s_f * 9.0e6) * (1.0 - self.oxidation);
        let combustible_enthalpy_j_kg = if matches!(self.bond, BondPhase::MolecularOrg | BondPhase::Gas)
            || (c_f > 0.5 && self.oxidation < 0.4)
        {
            // Self-oxidizing nitrate/sulfur mixtures burn faster
            reduced_fuel.clamp(0.0, 5.0e7)
        } else {
            0.0
        };
        let ignition_temp_k = if combustible_enthalpy_j_kg > 1e6 {
            (580.0 - 160.0 * n_f - 120.0 * s_f + 180.0 * self.order).clamp(380.0, 950.0)
        } else {
            9999.0
        };

        // Continuous biochemistry: edible calories, hydration, fermentability, spoilage, toxicity
        let hydration_fraction = if self.bond == BondPhase::IonicBrine {
            (h_f * 9.0).min(o_f * 1.125).clamp(0.0, 1.0) * (1.0 - na_cl_f * 1.5).clamp(0.0, 1.0)
        } else if self.bond == BondPhase::MolecularOrg {
            (o_f * 0.5).min(h_f * 4.0).clamp(0.0, 0.7) * (1.0 - self.order)
        } else {
            0.0
        };

        // Digestible organic fraction peaks at moderate order (starch/sugar/lipid/protein),
        // drops at very high order (woody cellulose/rubber) or high oxidation (ash/rot)
        let bio_digestibility = if self.bond == BondPhase::MolecularOrg && c_f > 0.15 && h_f > 0.03 {
            let order_window = (1.0 - ((self.order - 0.35) / 0.45).powi(2)).clamp(0.0, 1.0);
            let ox_window = (1.0 - self.oxidation * 1.3).clamp(0.0, 1.0);
            order_window * ox_window * (1.0 - tox).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let edible_kcal_per_kg = bio_digestibility * (4200.0 + 4500.0 * (h_f / (c_f + 0.05)).min(0.3));
        let fermentability = if self.bond == BondPhase::MolecularOrg {
            (bio_digestibility * (1.0 - self.order) * (0.2 + o_f)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let spoilage_rate_per_day = if self.bond == BondPhase::MolecularOrg {
            (bio_digestibility * 0.18 * (1.0 - na_cl_f * 4.0).clamp(0.05, 1.0)).clamp(0.0, 0.45)
        } else {
            0.0
        };
        // Spoiled/oxidized organics or heavy metals raise toxicity
        let organic_putrefaction = if self.bond == BondPhase::MolecularOrg && self.oxidation > 0.45 && n_f > 0.02 {
            (self.oxidation - 0.45) * 1.4
        } else {
            0.0
        };
        let toxicity = (tox + organic_putrefaction).clamp(0.0, 1.0);

        DerivedMatterProps {
            mass_kg: tot * 0.001,
            density_kg_m3: density.max(0.1),
            t_melt_k: t_melt,
            t_boil_k: t_boil.max(t_melt + 50.0),
            specific_heat_j_kgk: c_p.clamp(100.0, 15000.0),
            hardness,
            ductility,
            tensile_strength_pa,
            resistivity_ohm_m,
            thermal_conductivity_w_mk,
            relative_permeability,
            redox_potential_v: if redox_w > 1e-4 { redox / redox_w } else { 0.0 },
            oxide_gibbs_kj_mol_o2: if oxide_w > 1e-4 { oxide_gibbs / oxide_w } else { 0.0 },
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

/// Derived continuous physical properties of a `MatterComp` at temperature `temp_k`.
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

/// Output of one mass-conserving physical/chemical reaction step.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReactionOutcome {
    /// Net exothermic heat released (Joules; negative = endothermic).
    pub net_heat_j: f32,
    /// Volatile gas mass evolved during combustion/reduction/fermentation (conserved!).
    pub gas_evolved: MatterComp,
    /// Magnitude of state/phase transformation (`0.0..1.0`).
    pub state_shift: f32,
}

/// Mass-conserving thermal/electrolytic reduction, roasting, alloying, sintering, and combustion
/// between two touching physical parcels `a` and `b` at temperature `temp_k` and voltage `applied_v`.
pub fn react_matter_pair(
    a: &mut MatterComp,
    b: &mut MatterComp,
    temp_k: f32,
    applied_voltage_v: f32,
    oxygen_available_g: f32,
    dt_s: f32,
) -> ReactionOutcome {
    let temp_k = clamp_finite(temp_k, 1.0, 20_000.0);
    let applied_voltage_v = clamp_finite(applied_voltage_v, 0.0, 1e5);
    let mut rem_o2_g = clamp_finite(oxygen_available_g, 0.0, 1e6);
    let dt_s = clamp_finite(dt_s, 0.0, 3600.0);

    let mut out = ReactionOutcome {
        gas_evolved: MatterComp {
            bond: BondPhase::Gas,
            oxidation: 1.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let pa = a.derive_props(temp_k);
    let pb = b.derive_props(temp_k);

    // Helper ensuring gas evolution never drops mass if 6 gas slots are full
    let push_gas = |gas: &mut MatterComp, src: &mut MatterComp, el: Element, amount: f32| -> f32 {
        if amount <= 1e-6 {
            return 0.0;
        }
        let id = el as u8;
        let can_fit = (0..6).any(|s| gas.ids[s] == id || gas.ids[s] == Element::EMPTY || gas.grams[s] <= 1e-6);
        if !can_fit {
            return 0.0;
        }
        let taken = src.take_element(el, amount);
        if taken > 0.0 {
            let _ = gas.add_element(id, taken);
        }
        taken
    };

    // 1. Exothermic Combustion & Low-O2 Pyrolysis (strict element conservation & shared ambient O2 budget)
    for (parcel, props) in [(&mut *a, pa), (&mut *b, pb)] {
        if props.combustible_enthalpy_j_kg > 1e6 && temp_k >= props.ignition_temp_k {
            let max_burn_frac = clamp_finite(0.002 * dt_s, 0.0, 0.25);
            let c_avail = parcel.element_grams(Element::C);
            let h_avail = parcel.element_grams(Element::H);
            let o_int = parcel.element_grams(Element::O);
            let total_o = rem_o2_g + o_int;
            if total_o > 0.1 && (c_avail + h_avail) > 0.1 {
                // Stoichiometric O2 demand: C + O2 -> CO2 (2.667 g O / g C); 2H2 + O2 -> 2H2O (8 g O / g H)
                let burn_c = (c_avail * max_burn_frac).min(total_o * 0.375);
                let burn_h = (h_avail * max_burn_frac).min((total_o - burn_c * 2.667).max(0.0) * 0.125);
                let taken_c = push_gas(&mut out.gas_evolved, parcel, Element::C, burn_c);
                let taken_h = push_gas(&mut out.gas_evolved, parcel, Element::H, burn_h);
                let o_needed = taken_c * 2.667 + taken_h * 8.0;
                let taken_o_int = push_gas(&mut out.gas_evolved, parcel, Element::O, o_needed.min(o_int));
                let ambient_o_used = (o_needed - taken_o_int).max(0.0).min(rem_o2_g);
                rem_o2_g = (rem_o2_g - ambient_o_used).max(0.0);
                // Exact per-element combustion enthalpy (C -> CO2: 32.8 kJ/g; H2 -> H2O: 120.0 kJ/g)
                // avoids diluting fuel energy by inert ash mass fraction!
                out.net_heat_j += taken_c * 32_800.0 + taken_h * 120_000.0;
                parcel.oxidation = clamp_finite(parcel.oxidation + 0.15 * max_burn_frac, 0.0, 1.0);
                out.state_shift = out.state_shift.max(0.4);
            } else if rem_o2_g <= 0.05 && h_avail > 0.1 && temp_k >= 650.0 {
                // Low-O2 thermal pyrolysis drives off volatile H/O, concentrating solid carbon
                let f = clamp_finite(0.004 * dt_s, 0.0, 0.4);
                let _ = push_gas(&mut out.gas_evolved, parcel, Element::H, h_avail * f);
                let _ = push_gas(&mut out.gas_evolved, parcel, Element::O, o_int * f);
                parcel.order = clamp_finite(parcel.order + 0.08, 0.0, 1.0);
                out.state_shift = out.state_shift.max(0.5);
            }
        }
    }

    // 1b. Aerobic Sulfide Roasting (S-bearing ores release SO2 gas above 650 K when O2 present)
    for parcel in [&mut *a, &mut *b] {
        let s_g = parcel.element_grams(Element::S);
        let o_g = parcel.element_grams(Element::O);
        if s_g > 0.5 && o_g <= 0.5 && rem_o2_g > 0.5 && temp_k >= 650.0 {
            let roast_rate = clamp_finite(0.003 * dt_s, 0.02, 0.35);
            let s_req = (s_g * roast_rate).min(rem_o2_g * 0.5);
            let s_out = push_gas(&mut out.gas_evolved, parcel, Element::S, s_req);
            if s_out > 0.0 {
                // 2 MS + 3 O2 -> 2 MO + 2 SO2: bind stoichiometric oxygen (~0.5 g O per g S) so roasted
                // sulfides become reducible oxides in subsequent smelting!
                let o_bind = (0.5 * s_out).min(rem_o2_g * 0.5);
                if o_bind > 0.0 {
                    parcel.add_element(Element::O as u8, o_bind);
                }
                rem_o2_g = (rem_o2_g - (s_out + o_bind)).max(0.0);
                // Exothermic roasting (~9.2 kJ/g S) converts sulfide toward oxide
                out.net_heat_j += s_out * 9200.0;
                out.state_shift = out.state_shift.max(0.5);
            }
        }
    }

    // 2. Symmetric Gibbs Free-Energy Thermal Reduction OR Electrolytic Reduction
    // True Ellingham 2C + O2 -> 2CO line: |ΔG°_CO(T)| ≈ 274 + 0.175*(T-298) kJ/mol O2
    // Metal oxide stability decreases with T (O2 gas entropy): |ΔG°_MO(T)| ≈ |ΔG°_298| - 0.14*(T-298)
    let dt_ref = (temp_k - 298.0).max(0.0);
    let carbon_co_gibbs = 274.0 + 0.175 * dt_ref;
    let reduce_one = |ore: &mut MatterComp,
                      reductant: &mut MatterComp,
                      ore_props: DerivedMatterProps,
                      gas: &mut MatterComp,
                      net_heat_j: &mut f32,
                      state_shift: &mut f32| {
        let o_avail = ore.element_grams(Element::O);
        let s_avail = ore.element_grams(Element::S);
        // Must actually contain bonded oxygen (not unroasted sulfide!) to undergo oxide reduction
        if ore.oxidation > 0.05 && o_avail > 0.05 && s_avail < o_avail * 0.25 && ore_props.oxide_gibbs_kj_mol_o2 > 10.0 {
            let oxide_gibbs_t = (ore_props.oxide_gibbs_kj_mol_o2 - 0.14 * dt_ref).max(50.0);
            let red_has_c = reductant.element_grams(Element::C) > 0.5 && reductant.oxidation < 0.5;
            let thermal_reducible = red_has_c && temp_k >= 900.0 && carbon_co_gibbs >= oxide_gibbs_t;
            // Decomposition voltage V_decomp = ΔG / (4 * F) ~ ΔG_kJ / 386
            let required_v = oxide_gibbs_t / 386.0;
            let electro_reducible = applied_voltage_v >= required_v && temp_k >= 0.65 * ore_props.t_melt_k;

            if thermal_reducible || electro_reducible {
                let rate = clamp_finite(0.003 * dt_s, 0.02, 0.5);
                let o_removed = push_gas(gas, ore, Element::O, o_avail * rate);
                if o_removed > 0.0 {
                    if thermal_reducible {
                        let c_req = o_removed * 0.75; // C + O -> CO (12 g C / 16 g O)
                        let _ = push_gas(gas, reductant, Element::C, c_req);
                    }
                    ore.oxidation = clamp_finite(ore.oxidation - rate, 0.0, 1.0);
                    if ore.oxidation < 0.25 && ore.derive_props(temp_k).redox_potential_v.abs() > 0.01 {
                        ore.bond = BondPhase::Metallic;
                    }
                    // Exact SI endothermic enthalpy: (o_removed_g / 32 g/mol O2) * ΔG (kJ/mol) * 1000 J/kJ
                    *net_heat_j -= (o_removed / 32.0) * oxide_gibbs_t * 1000.0;
                    *state_shift = state_shift.max(0.75);
                }
            }
        }
    };
    reduce_one(a, b, pa, &mut out.gas_evolved, &mut out.net_heat_j, &mut out.state_shift);
    reduce_one(b, a, pb, &mut out.gas_evolved, &mut out.net_heat_j, &mut out.state_shift);

    // 3. Molten Alloy / Sintering Mixing (strictly conserved mass transfer across molten metals)
    if a.bond == BondPhase::Metallic
        && b.bond == BondPhase::Metallic
        && temp_k >= pa.t_melt_k.min(pb.t_melt_k) * 0.92
    {
        let mix_frac = clamp_finite(0.004 * dt_s, 0.05, 0.35);
        for i in 0..6 {
            let id = b.ids[i];
            if id != Element::EMPTY && (id as usize) < ELEMENT_COUNT && b.grams[i] > 0.1 {
                let req = b.grams[i] * mix_frac;
                let can_fit = (0..6).any(|s| a.ids[s] == id || a.ids[s] == Element::EMPTY || a.grams[s] <= 1e-6);
                if can_fit {
                    let moved = b.take_element_id(id, req);
                    let _ = a.add_element(id, moved);
                    out.state_shift = out.state_shift.max(0.6);
                }
            }
        }
    }

    // 4. Symmetric Covalent Network Vitrification / Sintering (high-T consolidation of silicates/clays)
    for parcel in [&mut *a, &mut *b] {
        if parcel.bond == BondPhase::CovalentNetwork && temp_k >= 1100.0 && parcel.order < 0.9 {
            let _ = push_gas(&mut out.gas_evolved, parcel, Element::H, parcel.element_grams(Element::H) * 0.5);
            parcel.order = clamp_finite(parcel.order + (0.004 * dt_s).min(0.4), 0.0, 0.95);
            out.state_shift = out.state_shift.max(0.65);
        }
    }

    out
}

/// Output of one biochemical fermentation/spoilage step on organic matter.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BiochemOutcome {
    pub heat_j: f32,
    pub gas_evolved: MatterComp,
    pub fermented_shift: f32,
    pub spoilage_shift: f32,
}

/// Step continuous biochemical fermentation (low-O2 warm sugar/starch -> preserved lower-spoilage)
/// vs. aerobic putrefaction/spoilage (high-O2 + warm moisture -> oxidized toxic rot).
pub fn step_biochemistry(
    comp: &mut MatterComp,
    temp_k: f32,
    moisture: f32,
    anaerobic: bool,
    dt_days: f32,
) -> BiochemOutcome {
    let mut out = BiochemOutcome {
        gas_evolved: MatterComp {
            bond: BondPhase::Gas,
            oxidation: 1.0,
            ..Default::default()
        },
        ..Default::default()
    };
    if comp.bond != BondPhase::MolecularOrg || temp_k < 276.0 || temp_k > 335.0 || moisture < 0.1 {
        return out;
    }
    let props = comp.derive_props(temp_k);
    // Thermal microbial activity peaks around 303 K (30 C)
    let temp_factor = (1.0 - ((temp_k - 303.0) / 32.0).powi(2)).clamp(0.0, 1.0);
    let rate = temp_factor * moisture.clamp(0.0, 1.0) * dt_days;

    if anaerobic && props.fermentability > 0.1 {
        // Anaerobic fermentation releases small CO2 gas and stabilizes against rapid putrefaction
        let shift = (props.fermentability * 0.25 * rate).clamp(0.0, 0.35);
        let c_gas = comp.take_element(Element::C, comp.element_grams(Element::C) * shift * 0.08);
        let o_gas = comp.take_element(Element::O, comp.element_grams(Element::O) * shift * 0.12);
        out.gas_evolved.add_element(Element::C as u8, c_gas);
        out.gas_evolved.add_element(Element::O as u8, o_gas);
        // Preserves organic matter by stabilizing order slightly and keeping oxidation low
        comp.order = (comp.order - shift * 0.15).clamp(0.10, 0.95);
        comp.oxidation = (comp.oxidation - shift * 0.10).clamp(0.0, 1.0);
        out.heat_j = (c_gas + o_gas) * 0.8;
        out.fermented_shift = shift;
    } else if props.spoilage_rate_per_day > 0.001 {
        // Aerobic putrefaction oxidizes organic matter -> toxicity rises & calories fall
        let shift = (props.spoilage_rate_per_day * rate).clamp(0.0, 0.5);
        comp.oxidation = (comp.oxidation + shift).clamp(0.0, 1.0);
        let h_loss = comp.take_element(Element::H, comp.element_grams(Element::H) * shift * 0.05);
        out.gas_evolved.add_element(Element::H as u8, h_loss);
        out.spoilage_shift = shift;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matter_comp_is_exactly_40_bytes_and_conserves_elemental_grams() {
        assert_eq!(std::mem::size_of::<MatterComp>(), 40);

        let mut ore = MatterComp::from_pairs(
            &[(Element::Fe, 700.0), (Element::O, 300.0)],
            0.95,
            0.6,
            BondPhase::CovalentNetwork,
        );
        let mut carbon = MatterComp::from_pairs(
            &[(Element::C, 500.0)],
            0.05,
            0.7,
            BondPhase::MolecularOrg,
        );

        let init_fe = ore.element_grams(Element::Fe) + carbon.element_grams(Element::Fe);
        let init_o = ore.element_grams(Element::O) + carbon.element_grams(Element::O);
        let init_c = ore.element_grams(Element::C) + carbon.element_grams(Element::C);

        let out = react_matter_pair(&mut ore, &mut carbon, 1550.0, 0.0, 0.0, 120.0);

        let end_fe = ore.element_grams(Element::Fe)
            + carbon.element_grams(Element::Fe)
            + out.gas_evolved.element_grams(Element::Fe);
        let end_o = ore.element_grams(Element::O)
            + carbon.element_grams(Element::O)
            + out.gas_evolved.element_grams(Element::O);
        let end_c = ore.element_grams(Element::C)
            + carbon.element_grams(Element::C)
            + out.gas_evolved.element_grams(Element::C);

        assert!((init_fe - end_fe).abs() < 1e-3);
        assert!((init_o - end_o).abs() < 1e-3);
        assert!((init_c - end_c).abs() < 1e-3);
        assert!(ore.oxidation < 0.95, "Fe oxide should thermally reduce at 1550K with C");
    }

    #[test]
    fn aluminum_oxide_resists_thermal_carbon_but_reduces_electrolytically() {
        let mut bauxite = MatterComp::from_pairs(
            &[(Element::Al, 530.0), (Element::O, 470.0)],
            1.0,
            0.7,
            BondPhase::CovalentNetwork,
        );
        let mut carbon = MatterComp::from_pairs(&[(Element::C, 400.0)], 0.0, 0.7, BondPhase::MolecularOrg);

        let _ = react_matter_pair(&mut bauxite, &mut carbon, 1550.0, 0.0, 0.0, 100.0);
        assert!((bauxite.oxidation - 1.0).abs() < 1e-5, "Al2O3 must not reduce thermally at 1550K");

        // Now apply sufficient electrolytic voltage (> ΔG / 386 ~ 2.73V) at molten flux temp
        let out = react_matter_pair(&mut bauxite, &mut carbon, 1250.0, 4.5, 0.0, 100.0);
        assert!(bauxite.oxidation < 1.0, "Al2O3 should reduce under electrolytic voltage");
        assert!(out.gas_evolved.element_grams(Element::O) > 0.0);
    }

    #[test]
    fn biochemistry_distinguishes_anaerobic_fermentation_from_aerobic_putrefaction() {
        let base_food = MatterComp::from_pairs(
            &[
                (Element::C, 400.0),
                (Element::H, 70.0),
                (Element::O, 450.0),
                (Element::N, 80.0),
            ],
            0.05,
            0.35,
            BondPhase::MolecularOrg,
        );
        let mut fermented = base_food;
        let mut spoiled = base_food;

        for _ in 0..8 {
            step_biochemistry(&mut fermented, 300.0, 0.7, true, 1.0);
            step_biochemistry(&mut spoiled, 300.0, 0.7, false, 1.0);
        }

        let p_ferm = fermented.derive_props(300.0);
        let p_spoil = spoiled.derive_props(300.0);
        assert!(
            p_spoil.toxicity > p_ferm.toxicity + 0.15,
            "aerobic spoilage should generate higher toxicity ({}) than anaerobic fermentation ({})",
            p_spoil.toxicity,
            p_ferm.toxicity
        );
        assert!(
            p_ferm.edible_kcal_per_kg > p_spoil.edible_kcal_per_kg,
            "fermented food ({}) should retain more calories than spoiled rot ({})",
            p_ferm.edible_kcal_per_kg,
            p_spoil.edible_kcal_per_kg
        );
    }

    #[test]
    fn symmetric_reduction_smooth_alloy_and_sulfide_guard() {
        // Symmetric reduction: C in parcel `a`, FeO in parcel `b` must reduce `b` identically
        let mut carbon = MatterComp::from_pairs(&[(Element::C, 500.0)], 0.05, 0.7, BondPhase::MolecularOrg);
        let mut ore = MatterComp::from_pairs(&[(Element::Fe, 700.0), (Element::O, 300.0)], 0.95, 0.6, BondPhase::CovalentNetwork);
        let out = react_matter_pair(&mut carbon, &mut ore, 1550.0, 0.0, 0.0, 120.0);
        assert!(ore.oxidation < 0.95, "symmetric reduction must reduce parcel b using parcel a carbon");
        assert!(out.net_heat_j < -100_000.0, "SI endothermic enthalpy must be on order of 10^5-10^6 J, got {}", out.net_heat_j);

        // Smooth alloy curve: trace impurity must NOT trigger 45% hardness cliff
        let pure_cu = MatterComp::from_pairs(&[(Element::Cu, 1000.0)], 0.0, 0.5, BondPhase::Metallic).derive_props(300.0);
        let trace_cu = MatterComp::from_pairs(&[(Element::Cu, 999.9), (Element::Sn, 0.1)], 0.0, 0.5, BondPhase::Metallic).derive_props(300.0);
        let bronze = MatterComp::from_pairs(&[(Element::Cu, 880.0), (Element::Sn, 120.0)], 0.0, 0.5, BondPhase::Metallic).derive_props(300.0);
        assert!((trace_cu.hardness - pure_cu.hardness).abs() < 0.02, "trace impurity should not jump hardness");
        assert!(bronze.hardness > pure_cu.hardness + 0.3, "12% bronze should smoothly harden");

        // Sulfide ore (0 g O) must NOT falsely reduce to metal without roasting
        let mut zns = MatterComp::from_pairs(&[(Element::Zn, 670.0), (Element::S, 330.0)], 0.85, 0.6, BondPhase::CovalentNetwork);
        let mut c2 = MatterComp::from_pairs(&[(Element::C, 400.0)], 0.0, 0.7, BondPhase::MolecularOrg);
        let _ = react_matter_pair(&mut zns, &mut c2, 1300.0, 0.0, 0.0, 100.0);
        assert_eq!(zns.bond, BondPhase::CovalentNetwork, "unroasted sulfide must not turn into sulfur-laden metal");

        // Corrupted element ID & NaN temperature must never panic or return NaN
        let bad = MatterComp { ids: [200, 255, 255, 255, 255, 255], grams: [100.0, 0.0, 0.0, 0.0, 0.0, 0.0], ..Default::default() };
        let bp = bad.derive_props(f32::NAN);
        assert!(bp.hardness.is_finite() && bp.t_melt_k.is_finite());
    }
}
