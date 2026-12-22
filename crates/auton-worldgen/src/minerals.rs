//! Geological stratum mineral definitions, stoichiometry, and vertical strata synthesis.

use crate::types::{Biome, Lithology, STRATA_LAYER_COUNT, WorldgenError};
use auton_ca::{BondPhase, Element, MatterComp};
use auton_core::rng::quick_hash;
use serde::{Deserialize, Serialize};

/// The 24 geological stratum minerals spanning all 24 simulation elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum StratumMineral {
    SoilAlluvium = 0,
    Clay = 1,
    Flint = 2,
    Limestone = 3,
    Salt = 4,
    Coal = 5,
    BogIron = 6,
    Malachite = 7,
    Cassiterite = 8,
    LeadSilver = 9,
    PlacerCopperGold = 10,
    Bedrock = 11,
    Bauxite = 12,
    BitumenOil = 13,
    SulfurSulfide = 14,
    Magnetite = 15,
    ZincSphalerite = 16,
    QuartzSilica = 17,
    NitrateEvaporite = 18,
    DolomiteMg = 19,
    PhosphoriteP = 20,
    IlmeniteTi = 21,
    CobaltiteCo = 22,
    SpodumeneLi = 23,
}

impl StratumMineral {
    /// Strict conversion from raw `u8`; returns `None` outside `0..=23`.
    pub fn try_from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::SoilAlluvium),
            1 => Some(Self::Clay),
            2 => Some(Self::Flint),
            3 => Some(Self::Limestone),
            4 => Some(Self::Salt),
            5 => Some(Self::Coal),
            6 => Some(Self::BogIron),
            7 => Some(Self::Malachite),
            8 => Some(Self::Cassiterite),
            9 => Some(Self::LeadSilver),
            10 => Some(Self::PlacerCopperGold),
            11 => Some(Self::Bedrock),
            12 => Some(Self::Bauxite),
            13 => Some(Self::BitumenOil),
            14 => Some(Self::SulfurSulfide),
            15 => Some(Self::Magnetite),
            16 => Some(Self::ZincSphalerite),
            17 => Some(Self::QuartzSilica),
            18 => Some(Self::NitrateEvaporite),
            19 => Some(Self::DolomiteMg),
            20 => Some(Self::PhosphoriteP),
            21 => Some(Self::IlmeniteTi),
            22 => Some(Self::CobaltiteCo),
            23 => Some(Self::SpodumeneLi),
            _ => None,
        }
    }

    /// Converts `grams` of this mineral into a stoichiometric [`MatterComp`].
    pub fn to_matter_comp(self, grams: f32) -> Result<MatterComp, WorldgenError> {
        stratum_to_matter_comp(self, grams)
    }
}

/// Converts `grams` of a [`StratumMineral`] into its elemental [`MatterComp`].
///
/// Rejects non-finite or `<= 0.0` `grams` with [`WorldgenError::InvalidGrams`].
pub fn stratum_to_matter_comp(
    mineral: StratumMineral,
    grams: f32,
) -> Result<MatterComp, WorldgenError> {
    if !grams.is_finite() || grams <= 0.0 {
        return Err(WorldgenError::InvalidGrams { grams });
    }

    let (pairs, oxidation, order, bond): (&[(Element, f32)], f32, f32, BondPhase) = match mineral {
        StratumMineral::SoilAlluvium => (
            &[
                (Element::Si, 0.35),
                (Element::O, 0.45),
                (Element::C, 0.10),
                (Element::Al, 0.08),
                (Element::H, 0.02),
            ],
            0.80,
            0.20,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::Clay => (
            &[
                (Element::Si, 0.28),
                (Element::Al, 0.22),
                (Element::O, 0.45),
                (Element::H, 0.05),
            ],
            0.90,
            0.30,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::Flint => (
            &[(Element::Si, 0.47), (Element::O, 0.53)],
            0.95,
            0.75,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::Limestone => (
            &[
                (Element::Ca, 0.40),
                (Element::C, 0.12),
                (Element::O, 0.48),
            ],
            0.90,
            0.55,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::Salt => (
            &[(Element::Na, 0.39), (Element::Cl, 0.61)],
            0.00,
            0.90,
            BondPhase::IonicBrine,
        ),
        StratumMineral::Coal => (
            &[
                (Element::C, 0.82),
                (Element::H, 0.06),
                (Element::O, 0.09),
                (Element::S, 0.03),
            ],
            0.10,
            0.35,
            BondPhase::MolecularOrg,
        ),
        StratumMineral::BogIron => (
            &[
                (Element::Fe, 0.52),
                (Element::O, 0.40),
                (Element::H, 0.04),
                (Element::Si, 0.04),
            ],
            0.85,
            0.30,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::Malachite => (
            &[
                (Element::Cu, 0.57),
                (Element::C, 0.06),
                (Element::O, 0.35),
                (Element::H, 0.02),
            ],
            0.80,
            0.50,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::Cassiterite => (
            &[(Element::Sn, 0.78), (Element::O, 0.22)],
            0.95,
            0.70,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::LeadSilver => (
            &[
                (Element::Pb, 0.75),
                (Element::S, 0.13),
                (Element::Ag, 0.07),
                (Element::Fe, 0.05),
            ],
            0.15,
            0.50,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::PlacerCopperGold => (
            &[
                (Element::Cu, 0.55),
                (Element::Au, 0.25),
                (Element::Ag, 0.10),
                (Element::Fe, 0.10),
            ],
            0.05,
            0.60,
            BondPhase::Metallic,
        ),
        StratumMineral::Bedrock => (
            &[
                (Element::Si, 0.32),
                (Element::O, 0.48),
                (Element::Al, 0.10),
                (Element::Ca, 0.05),
                (Element::Fe, 0.05),
            ],
            0.95,
            0.65,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::Bauxite => (
            &[
                (Element::Al, 0.40),
                (Element::O, 0.52),
                (Element::H, 0.06),
                (Element::Fe, 0.02),
            ],
            0.95,
            0.45,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::BitumenOil => (
            &[
                (Element::C, 0.84),
                (Element::H, 0.12),
                (Element::S, 0.02),
                (Element::N, 0.02),
            ],
            0.05,
            0.10,
            BondPhase::MolecularOrg,
        ),
        StratumMineral::SulfurSulfide => (
            &[
                (Element::S, 0.48),
                (Element::Fe, 0.34),
                (Element::Cu, 0.10),
                (Element::Ni, 0.08),
            ],
            0.10,
            0.40,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::Magnetite => (
            &[
                (Element::Fe, 0.70),
                (Element::O, 0.28),
                (Element::Ni, 0.02),
            ],
            0.85,
            0.75,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::ZincSphalerite => (
            &[
                (Element::Zn, 0.62),
                (Element::S, 0.33),
                (Element::Fe, 0.05),
            ],
            0.10,
            0.55,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::QuartzSilica => (
            &[(Element::Si, 0.47), (Element::O, 0.53)],
            0.98,
            0.90,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::NitrateEvaporite => (
            &[
                (Element::K, 0.32),
                (Element::N, 0.14),
                (Element::O, 0.44),
                (Element::Na, 0.10),
            ],
            0.85,
            0.65,
            BondPhase::IonicBrine,
        ),
        StratumMineral::DolomiteMg => (
            &[
                (Element::Mg, 0.15),
                (Element::Ca, 0.22),
                (Element::C, 0.13),
                (Element::O, 0.50),
            ],
            0.95,
            0.60,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::PhosphoriteP => (
            &[
                (Element::P, 0.18),
                (Element::Ca, 0.38),
                (Element::O, 0.40),
                (Element::K, 0.04),
            ],
            0.90,
            0.50,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::IlmeniteTi => (
            &[
                (Element::Ti, 0.32),
                (Element::Fe, 0.36),
                (Element::O, 0.32),
            ],
            0.90,
            0.70,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::CobaltiteCo => (
            &[
                (Element::Co, 0.35),
                (Element::S, 0.20),
                (Element::Fe, 0.25),
                (Element::Ni, 0.20),
            ],
            0.15,
            0.60,
            BondPhase::CovalentNetwork,
        ),
        StratumMineral::SpodumeneLi => (
            &[
                (Element::Li, 0.04),
                (Element::Al, 0.15),
                (Element::Si, 0.30),
                (Element::O, 0.51),
            ],
            0.95,
            0.70,
            BondPhase::CovalentNetwork,
        ),
    };

    let mut scaled: [(Element, f32); 6] = [(Element::H, 0.0); 6];
    let len = pairs.len().min(6);
    for i in 0..len {
        let (el, frac) = pairs[i];
        scaled[i] = (el, grams * frac);
    }
    Ok(MatterComp::from_pairs(&scaled[..len], oxidation, order, bond))
}

#[inline]
pub(crate) fn is_ore_mineral(m_id: u8) -> bool {
    matches!(
        StratumMineral::try_from_u8(m_id),
        Some(
            StratumMineral::BogIron
                | StratumMineral::Malachite
                | StratumMineral::Cassiterite
                | StratumMineral::LeadSilver
                | StratumMineral::PlacerCopperGold
                | StratumMineral::Bauxite
                | StratumMineral::SulfurSulfide
                | StratumMineral::Magnetite
                | StratumMineral::ZincSphalerite
                | StratumMineral::IlmeniteTi
                | StratumMineral::CobaltiteCo
                | StratumMineral::SpodumeneLi
        )
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn generate_strata_column(
    elev_m: f32,
    discharge: f32,
    moist: f32,
    biome: Biome,
    lith: Lithology,
    basin_id: u8,
    has_ore_fault: bool,
    x: u32,
    y: u32,
    seed: u64,
) -> [u8; STRATA_LAYER_COUNT] {
    let mut s = [StratumMineral::Bedrock as u8; STRATA_LAYER_COUNT];
    let tag = ((x as u64) << 32) | (y as u64);
    let h0 = quick_hash(seed ^ 0xA111, basin_id as u64, tag);
    let h1 = quick_hash(seed ^ 0xB222, lith as u64, tag);
    let r0 = ((h0 & 0xFFFF) as f32) / 65536.0;
    let r1 = (((h0 >> 16) & 0xFFFF) as f32) / 65536.0;
    let r2 = ((h1 & 0xFFFF) as f32) / 65536.0;

    if elev_m <= 0.0 {
        s[0] = StratumMineral::Clay as u8;
        s[1] = if r0 < 0.25 {
            StratumMineral::Salt as u8
        } else {
            StratumMineral::Limestone as u8
        };
        s[2] = StratumMineral::Bedrock as u8;
        return s;
    }

    // Surface / near-surface layers
    s[0] = match biome {
        Biome::AridBarrens => StratumMineral::QuartzSilica as u8,
        Biome::WetlandBasin => StratumMineral::Clay as u8,
        Biome::Montane | Biome::AlpineTundra => StratumMineral::Flint as u8,
        _ => StratumMineral::SoilAlluvium as u8,
    };

    s[1] = if discharge > 18.0 && r0 < 0.35 {
        StratumMineral::PlacerCopperGold as u8
    } else if biome == Biome::WetlandBasin && r0 < 0.45 {
        StratumMineral::BogIron as u8
    } else if biome == Biome::AridBarrens && r0 < 0.30 {
        if r1 < 0.5 {
            StratumMineral::Salt as u8
        } else {
            StratumMineral::NitrateEvaporite as u8
        }
    } else if moist > 0.55 && r0 < 0.40 {
        StratumMineral::Clay as u8
    } else {
        StratumMineral::SoilAlluvium as u8
    };

    // Sedimentary / intermediate strata
    s[2] = match lith {
        Lithology::Limestone => {
            if r1 < 0.35 {
                StratumMineral::DolomiteMg as u8
            } else if r1 < 0.55 {
                StratumMineral::PhosphoriteP as u8
            } else {
                StratumMineral::Limestone as u8
            }
        }
        Lithology::Sandstone => {
            if r1 < 0.35 {
                StratumMineral::QuartzSilica as u8
            } else if r1 < 0.55 {
                StratumMineral::Flint as u8
            } else {
                StratumMineral::Coal as u8
            }
        }
        Lithology::Shale => {
            if r1 < 0.35 {
                StratumMineral::Coal as u8
            } else if r1 < 0.55 {
                StratumMineral::BitumenOil as u8
            } else {
                StratumMineral::Clay as u8
            }
        }
        Lithology::Granite => StratumMineral::Bauxite as u8,
        Lithology::Basalt => StratumMineral::Magnetite as u8,
        Lithology::Metamorphic => StratumMineral::QuartzSilica as u8,
    };

    // Deep sedimentary / evaporite / hydrocarbon layer
    s[3] = if r2 < 0.22 {
        match lith {
            Lithology::Limestone => StratumMineral::LeadSilver as u8,
            Lithology::Shale => StratumMineral::BitumenOil as u8,
            Lithology::Sandstone => StratumMineral::PhosphoriteP as u8,
            Lithology::Granite => StratumMineral::SpodumeneLi as u8,
            Lithology::Basalt => StratumMineral::IlmeniteTi as u8,
            Lithology::Metamorphic => StratumMineral::SulfurSulfide as u8,
        }
    } else if r2 < 0.45 {
        StratumMineral::Limestone as u8
    } else {
        StratumMineral::Bedrock as u8
    };

    // Fault-gated ore suites
    if has_ore_fault || elev_m > 340.0 {
        let ore_pick = ((h1 >> 20) as usize) % 6;
        s[4] = match (lith, ore_pick) {
            (Lithology::Granite, 0) => StratumMineral::Cassiterite as u8,
            (Lithology::Granite, 1) => StratumMineral::SpodumeneLi as u8,
            (Lithology::Granite, _) => StratumMineral::Magnetite as u8,
            (Lithology::Basalt, 0) => StratumMineral::Malachite as u8,
            (Lithology::Basalt, 1) => StratumMineral::IlmeniteTi as u8,
            (Lithology::Basalt, _) => StratumMineral::CobaltiteCo as u8,
            (Lithology::Metamorphic, 0) => StratumMineral::ZincSphalerite as u8,
            (Lithology::Metamorphic, 1) => StratumMineral::LeadSilver as u8,
            (Lithology::Metamorphic, _) => StratumMineral::SulfurSulfide as u8,
            (Lithology::Limestone, 0) => StratumMineral::ZincSphalerite as u8,
            (Lithology::Limestone, 1) => StratumMineral::LeadSilver as u8,
            (Lithology::Limestone, _) => StratumMineral::Malachite as u8,
            (Lithology::Sandstone, 0) => StratumMineral::BogIron as u8,
            (Lithology::Sandstone, _) => StratumMineral::Malachite as u8,
            (Lithology::Shale, 0) => StratumMineral::SulfurSulfide as u8,
            (Lithology::Shale, _) => StratumMineral::Bauxite as u8,
        };
        s[5] = match (basin_id as usize + ore_pick) % 4 {
            0 => StratumMineral::Magnetite as u8,
            1 => StratumMineral::Malachite as u8,
            2 => StratumMineral::Cassiterite as u8,
            _ => StratumMineral::LeadSilver as u8,
        };
    }

    s[6] = StratumMineral::Bedrock as u8;
    s[7] = StratumMineral::Bedrock as u8;
    s
}
