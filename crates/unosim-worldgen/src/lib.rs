//! Four-stage continental geomorphology & causal 8-layer ore genesis:
//! 1. Tectonic uplift & multi-strata bedrock lithology
//! 2. Priority-flood drainage + analytical Stream Power Law + hillslope & debris-flow erosion
//! 3. Orographic moisture advection, rain shadows & vegetation biomes
//! 4. Causal 8-layer vertical ore genesis (hydrothermal, sedimentary/evaporite, alluvial placer)

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use unosim_ca::{BondPhase, DirtySparseGrid, Element, MatterComp};
use unosim_core::DetRng;
use unosim_core::math::{clamp_finite, cosf, ln_1pf, powf, sinf, sqrtf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Lithology {
    Granite = 0,
    Basalt = 1,
    Metamorphic = 2,
    Limestone = 3,
    Sandstone = 4,
    Shale = 5,
}

impl Lithology {
    #[inline]
    pub fn erodibility(self) -> f32 {
        match self {
            Self::Granite => 0.55,
            Self::Basalt => 0.65,
            Self::Metamorphic => 0.72,
            Self::Limestone => 0.90,
            Self::Sandstone => 1.05,
            Self::Shale => 1.25,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Biome {
    PelagicOcean = 0,
    WetlandBasin = 1,
    MesicGrassland = 2,
    DenseCanopy = 3,
    AridBarrens = 4,
    BorealTaiga = 5,
    Montane = 6,
    AlpineTundra = 7,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

/// Convert any geological stratum mineral code into a mass-conserving V5 `40 B` `MatterComp`.
pub fn stratum_to_matter_comp(mineral_id: u8, grams: f32) -> MatterComp {
    let g = grams.max(1.0);
    match mineral_id {
        0 => MatterComp::from_pairs(
            &[(Element::Si, g * 0.35), (Element::O, g * 0.45), (Element::C, g * 0.12), (Element::Al, g * 0.08)],
            0.85, 0.20, BondPhase::CovalentNetwork,
        ),
        1 => MatterComp::from_pairs(
            &[(Element::Al, g * 0.20), (Element::Si, g * 0.25), (Element::O, g * 0.45), (Element::H, g * 0.10)],
            0.90, 0.15, BondPhase::CovalentNetwork,
        ),
        2 | 17 => MatterComp::from_pairs(
            &[(Element::Si, g * 0.47), (Element::O, g * 0.53)],
            1.0, 0.90, BondPhase::CovalentNetwork,
        ),
        3 => MatterComp::from_pairs(
            &[(Element::Ca, g * 0.40), (Element::C, g * 0.12), (Element::O, g * 0.48)],
            1.0, 0.65, BondPhase::CovalentNetwork,
        ),
        4 => MatterComp::from_pairs(
            &[(Element::Na, g * 0.39), (Element::Cl, g * 0.61)],
            0.95, 0.80, BondPhase::IonicBrine,
        ),
        5 => MatterComp::from_pairs(
            &[(Element::C, g * 0.82), (Element::H, g * 0.08), (Element::O, g * 0.08), (Element::S, g * 0.02)],
            0.10, 0.72, BondPhase::MolecularOrg,
        ),
        6 => MatterComp::from_pairs(
            &[(Element::Fe, g * 0.68), (Element::O, g * 0.32)],
            0.95, 0.60, BondPhase::CovalentNetwork,
        ),
        7 => MatterComp::from_pairs(
            &[(Element::Cu, g * 0.57), (Element::C, g * 0.06), (Element::O, g * 0.36), (Element::H, g * 0.01)],
            0.95, 0.65, BondPhase::CovalentNetwork,
        ),
        8 => MatterComp::from_pairs(
            &[(Element::Sn, g * 0.79), (Element::O, g * 0.21)],
            0.95, 0.75, BondPhase::CovalentNetwork,
        ),
        9 => MatterComp::from_pairs(
            &[(Element::Pb, g * 0.75), (Element::Ag, g * 0.10), (Element::S, g * 0.15)],
            0.80, 0.60, BondPhase::CovalentNetwork,
        ),
        10 => MatterComp::from_pairs(
            &[(Element::Cu, g * 0.85), (Element::Au, g * 0.15)],
            0.05, 0.80, BondPhase::Metallic,
        ),
        12 => MatterComp::from_pairs(
            &[(Element::Al, g * 0.53), (Element::O, g * 0.47)],
            1.0, 0.70, BondPhase::CovalentNetwork,
        ),
        13 => MatterComp::from_pairs(
            &[(Element::C, g * 0.85), (Element::H, g * 0.13), (Element::S, g * 0.02)],
            0.05, 0.25, BondPhase::MolecularOrg,
        ),
        14 => MatterComp::from_pairs(
            &[(Element::S, g * 0.55), (Element::Fe, g * 0.45)],
            0.70, 0.60, BondPhase::CovalentNetwork,
        ),
        15 => MatterComp::from_pairs(
            &[(Element::Fe, g * 0.70), (Element::Ni, g * 0.05), (Element::O, g * 0.25)],
            0.35, 0.85, BondPhase::Metallic,
        ),
        16 => MatterComp::from_pairs(
            &[(Element::Zn, g * 0.67), (Element::S, g * 0.33)],
            0.85, 0.65, BondPhase::CovalentNetwork,
        ),
        18 => MatterComp::from_pairs(
            &[(Element::K, g * 0.38), (Element::N, g * 0.14), (Element::O, g * 0.48)],
            0.95, 0.70, BondPhase::IonicBrine,
        ),
        19 => MatterComp::from_pairs(
            &[(Element::Mg, g * 0.26), (Element::Ca, g * 0.22), (Element::C, g * 0.13), (Element::O, g * 0.39)],
            0.95, 0.68, BondPhase::CovalentNetwork,
        ),
        20 => MatterComp::from_pairs(
            &[(Element::Ca, g * 0.38), (Element::P, g * 0.20), (Element::O, g * 0.42)],
            0.95, 0.60, BondPhase::CovalentNetwork,
        ),
        21 => MatterComp::from_pairs(
            &[(Element::Ti, g * 0.32), (Element::Fe, g * 0.36), (Element::O, g * 0.32)],
            0.95, 0.75, BondPhase::CovalentNetwork,
        ),
        22 => MatterComp::from_pairs(
            &[(Element::Co, g * 0.35), (Element::Ni, g * 0.15), (Element::S, g * 0.50)],
            0.85, 0.65, BondPhase::CovalentNetwork,
        ),
        23 => MatterComp::from_pairs(
            &[(Element::Li, g * 0.08), (Element::Al, g * 0.15), (Element::Si, g * 0.30), (Element::O, g * 0.47)],
            0.95, 0.75, BondPhase::CovalentNetwork,
        ),
        _ => MatterComp::from_pairs(
            &[(Element::Si, g * 0.30), (Element::O, g * 0.48), (Element::Al, g * 0.12), (Element::Ca, g * 0.10)],
            1.0, 0.85, BondPhase::CovalentNetwork,
        ),
    }
}

/// Planetary climate boundary parameters (avoids hardcoded Northern-hemisphere European defaults).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClimateConfig {
    /// Mean equatorial/warm-edge lowland temperature (°C).
    pub warm_edge_temp_c: f32,
    /// Latitudinal temperature span across map height (°C).
    pub lat_temp_span_c: f32,
    /// If `true`, prevailing moisture advects East -> West (trade winds); if `false`, West -> East.
    pub wind_from_east: bool,
    /// Planetary axial tilt driving seasonal temperature amplitude (°C swing ~ tilt * 0.45).
    pub axial_tilt_deg: f32,
}

impl Default for ClimateConfig {
    fn default() -> Self {
        Self {
            warm_edge_temp_c: 29.0,
            lat_temp_span_c: 22.0,
            wind_from_east: false,
            axial_tilt_deg: 23.4,
        }
    }
}

/// Configuration for continental multi-basin world generation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WorldgenConfig {
    pub width: u16,
    pub height: u16,
    pub seed: u64,
    pub valley_count: u8,
    pub seal_passes: bool,
    pub climate: ClimateConfig,
}

impl Default for WorldgenConfig {
    fn default() -> Self {
        Self {
            width: 256,
            height: 256,
            seed: 42,
            valley_count: 4,
            seal_passes: false,
            climate: ClimateConfig::default(),
        }
    }
}

/// Value-neutral geological & hydrological diagnostic summary returned by worldgen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldgenSummary {
    pub width: u16,
    pub height: u16,
    pub min_elevation_m: f32,
    pub max_elevation_m: f32,
    pub max_river_discharge: f32,
    pub vegetated_land_tiles: usize,
    pub mineral_deposit_tiles: usize,
    pub distinct_mineral_types: usize,
    pub distinct_biomes: usize,
    pub distinct_basins_with_ores: usize,
    pub chunk_count: usize,
}

#[derive(Clone, Copy)]
struct FloodCell {
    elev: f32,
    idx: usize,
}

impl PartialEq for FloodCell {
    fn eq(&self, other: &Self) -> bool {
        self.elev.to_bits() == other.elev.to_bits() && self.idx == other.idx
    }
}
impl Eq for FloodCell {}
impl PartialOrd for FloodCell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for FloodCell {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by elevation, tie-broken deterministically by tile index
        other
            .elev
            .total_cmp(&self.elev)
            .then_with(|| other.idx.cmp(&self.idx))
    }
}

/// Smooth deterministic value noise on `[0.0, 1.0]` for tectonic/strata variation.
#[inline]
fn hash_noise_2d(seed: u64, x: i32, y: i32) -> f32 {
    let mut h = seed
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 30)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    ((h >> 40) as f32) / ((1u32 << 24) as f32)
}

fn fbm_2d(seed: u64, x: f32, y: f32, octaves: u8) -> f32 {
    let mut amp = 0.5_f32;
    let mut freq = 1.0_f32;
    let mut sum = 0.0_f32;
    let mut norm = 0.0_f32;
    for oct in 0..octaves {
        let sx = x * freq;
        let sy = y * freq;
        let ix = sx.floor() as i32;
        let iy = sy.floor() as i32;
        let fx = sx - (ix as f32);
        let fy = sy - (iy as f32);
        let ux = fx * fx * (3.0 - 2.0 * fx);
        let uy = fy * fy * (3.0 - 2.0 * fy);
        let s = seed.wrapping_add((oct as u64) * 1013);
        let n00 = hash_noise_2d(s, ix, iy);
        let n10 = hash_noise_2d(s, ix + 1, iy);
        let n01 = hash_noise_2d(s, ix, iy + 1);
        let n11 = hash_noise_2d(s, ix + 1, iy + 1);
        let nx0 = n00 + (n10 - n00) * ux;
        let nx1 = n01 + (n11 - n01) * ux;
        sum += (nx0 + (nx1 - nx0) * uy) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.05;
    }
    sum / norm.max(1e-6)
}

/// Generate a multi-basin world via the 4-stage physical geomorphology pipeline.
pub fn generate_world(cfg: &WorldgenConfig) -> (DirtySparseGrid, WorldgenSummary) {
    let w = cfg.width as usize;
    let h = cfg.height as usize;
    let n = w * h;
    let mut grid = DirtySparseGrid::new(cfg.width, cfg.height);
    let mut rng = DetRng::new(cfg.seed, 0, 0x5747_454E);

    // Pick valley/basin centers partitioned across the map to guarantee 4-6 distinct basins
    let v_count = cfg.valley_count.clamp(2, 6) as usize;
    let mut valley_centers = Vec::with_capacity(v_count);
    for v in 0..v_count {
        let angle = (v as f32) * std::f32::consts::TAU / (v_count as f32) + rng.next_f32() * 0.4;
        let radius = 0.25 + 0.08 * rng.next_f32();
        let vx = clamp_finite(0.5 + radius * cosf(angle), 0.18, 0.82);
        let vy = clamp_finite(0.5 + radius * sinf(angle), 0.18, 0.82);
        valley_centers.push((vx, vy));
    }

    // Stage 1: Tectonic uplift u(x), ridge seams separating valleys, and bedrock lithology
    let mut uplift = vec![0.0_f32; n];
    let mut elev = vec![0.0_f32; n];
    let mut litho = vec![Lithology::Sandstone; n];
    let mut basin_id = vec![0u8; n];
    let mut fault_arc = vec![0.0_f32; n];

    for y in 0..h {
        let ny = (y as f32) / (h as f32);
        for x in 0..w {
            let nx = (x as f32) / (w as f32);
            let idx = y * w + x;

            // Find closest and 2nd-closest valley center -> Voronoi ridge boundaries!
            let mut d1 = f32::INFINITY;
            let mut d2 = f32::INFINITY;
            let mut best_v = 0usize;
            for (v, &(vx, vy)) in valley_centers.iter().enumerate() {
                let d = sqrtf((nx - vx) * (nx - vx) + (ny - vy) * (ny - vy));
                if d < d1 {
                    d2 = d1;
                    d1 = d;
                    best_v = v;
                } else if d < d2 {
                    d2 = d;
                }
            }
            basin_id[idx] = best_v as u8;

            // Ridge suture between adjacent valleys (carved into passes unless --ablate-passes)
            let border_dist = (d2 - d1).max(0.0);
            let r_lin = 1.0 - (border_dist / 0.14).min(1.0);
            let ridge = r_lin * r_lin;
            let pass_carve = if cfg.seal_passes {
                0.0
            } else {
                0.55 * fbm_2d(cfg.seed ^ 0xA11CE, nx * 8.0, ny * 8.0, 2)
            };

            let edge_dist = nx.min(1.0 - nx).min(ny).min(1.0 - ny);
            let coast_drop = if edge_dist < 0.06 {
                (0.06 - edge_dist) / 0.06
            } else {
                0.0
            };

            let macro_noise = fbm_2d(cfg.seed, nx * 5.0, ny * 5.0, 4);
            let litho_field = fbm_2d(cfg.seed ^ 0x7170_C0DE, nx * 3.5, ny * 3.5, 3);
            let fault_band = (1.0 - ((nx * 1.4 - ny * 0.9 - 0.15).abs() * 6.0).min(1.0)).powi(2);
            fault_arc[idx] = (ridge * 0.6 + fault_band * 0.6).min(1.0);

            let u_val = (0.18 + 1.45 * (ridge - pass_carve).max(0.0) + 0.45 * macro_noise
                - 1.3 * coast_drop)
                .max(0.0);
            uplift[idx] = u_val;
            elev[idx] = (120.0 * u_val + 40.0 * macro_noise - 45.0 * coast_drop).max(-10.0);

            litho[idx] = if ridge > 0.45 || fault_band > 0.55 {
                if macro_noise > 0.55 {
                    Lithology::Granite
                } else {
                    Lithology::Metamorphic
                }
            } else if macro_noise > 0.62 {
                Lithology::Basalt
            } else if d1 < 0.14 {
                Lithology::Shale
            } else if litho_field > 0.50 {
                Lithology::Limestone
            } else {
                Lithology::Sandstone
            };
        }
    }

    // Stage 2: Priority-flood depression filling + Stream Power Law incision + Hillslope/Debris diffusion
    let mut receivers = vec![usize::MAX; n];
    let mut area = vec![1.0_f32; n];
    let mut order = Vec::with_capacity(n);

    for _iter in 0..5 {
        priority_flood_fill(&mut elev, w, h);
        compute_flow_and_area(&elev, w, h, &mut receivers, &mut area, &mut order);

        // Analytical / implicit-like Stream Power Law step (m=0.45, n=1.0)
        const M_EXP: f32 = 0.45;
        const DT: f32 = 0.08;
        for &idx in order.iter().rev() {
            let r = receivers[idx];
            if r == usize::MAX {
                continue;
            }
            let x = idx % w;
            let y = idx / w;
            let rx = r % w;
            let ry = r / w;
            let dist = if x != rx && y != ry { 1.414_f32 } else { 1.0_f32 };
            let slope = ((elev[idx] - elev[r]) / dist).max(0.0);
            let k = litho[idx].erodibility() * 0.015;
            let incision = k * powf(area[idx], M_EXP) * slope;
            let new_z = (elev[idx] + DT * (uplift[idx] * 25.0 - incision)).max(elev[r] + 0.02);
            elev[idx] = new_z;
        }

        // Hillslope diffusion + steep-slope debris-flow smoothing
        let prev = elev.clone();
        for y in 1..(h - 1) {
            for x in 1..(w - 1) {
                let idx = y * w + x;
                let lap = 0.25
                    * (prev[idx - 1] + prev[idx + 1] + prev[idx - w] + prev[idx + w])
                    - prev[idx];
                let slope_est = (prev[idx] - prev[idx - 1])
                    .abs()
                    .max((prev[idx] - prev[idx + 1]).abs())
                    .max((prev[idx] - prev[idx - w]).abs())
                    .max((prev[idx] - prev[idx + w]).abs());
                let debris_coeff = if slope_est > 18.0 { 0.22 } else { 0.08 };
                elev[idx] += debris_coeff * lap;
            }
        }
    }

    // Seal inter-valley saddles BEFORE final priority-flood & flow pass so hydrology stays sink-free!
    if cfg.seal_passes {
        for idx in 0..n {
            if fault_arc[idx] > 0.35 && area[idx] < 25.0 {
                elev[idx] += 320.0;
            }
        }
    }

    // Final drainage pass after last erosion, diffusion, and pass-sealing (strictly zero interior sinks!)
    priority_flood_fill(&mut elev, w, h);
    compute_flow_and_area(&elev, w, h, &mut receivers, &mut area, &mut order);

    // Stage 3: Orographic Moisture Advection (configurable prevailing wind direction) & Hydrology
    let mut precip = vec![0.0_f32; n];
    for y in 0..h {
        let mut air_moisture = 1.0_f32;
        let start_x = if cfg.climate.wind_from_east { w - 1 } else { 0 };
        let mut prev_z = elev[y * w + start_x].max(0.0);
        for step in 0..w {
            let x = if cfg.climate.wind_from_east { w - 1 - step } else { step };
            let idx = y * w + x;
            let z = elev[idx].max(0.0);
            let dz = (z - prev_z).max(0.0);
            let orographic_rain = (0.18 + 0.025 * dz) * air_moisture;
            let rain = clamp_finite(orographic_rain, 0.05, 1.0);
            precip[idx] = rain;
            air_moisture = clamp_finite(air_moisture - 0.045 * rain + 0.008 * (1.0 - air_moisture), 0.12, 1.0);
            prev_z = z;
        }
    }

    // Accumulate runoff along drainage network to get physical river discharge Q(x)
    let mut discharge = precip.clone();
    for &idx in &order {
        let r = receivers[idx];
        if r != usize::MAX {
            discharge[r] += discharge[idx];
        }
    }

    // Stage 4: Causal 8-Layer Crustal Mineral Genesis & Climate-Neutral Biome Assignment
    let mut min_e = f32::INFINITY;
    let mut max_e = f32::NEG_INFINITY;
    let mut max_q = 0.0_f32;
    let mut vegetated_land_tiles = 0usize;
    let mut mineral_deposit_tiles = 0usize;
    let mut mineral_seen_mask = 0u32;
    let mut biome_seen_mask = 0u16;
    let mut basin_ore_mask = [0u32; 8];

    for y in 0..h {
        let ny = (y as f32) / (h as f32);
        for x in 0..w {
            let nx = (x as f32) / (w as f32);
            let idx = y * w + x;
            let z = elev[idx];
            let q = discharge[idx];
            let p = precip[idx];
            let lit = litho[idx];
            let b_id = basin_id[idx];

            min_e = min_e.min(z);
            max_e = max_e.max(z);
            max_q = max_q.max(q);

            let temp_c = clamp_finite(
                cfg.climate.warm_edge_temp_c
                    - 0.0065 * z.max(0.0)
                    - cfg.climate.lat_temp_span_c * ny,
                -30.0,
                48.0,
            );
            let alluvial_moisture = clamp_finite(p * 0.7 + ln_1pf(q) * 0.14, 0.05, 1.0);
            let slope_approx = if receivers[idx] != usize::MAX {
                (z - elev[receivers[idx]]).abs()
            } else {
                0.0
            };

            let biome = if z <= 0.0 {
                Biome::PelagicOcean
            } else if z > 220.0 {
                Biome::AlpineTundra
            } else if z > 140.0 {
                Biome::Montane
            } else if q > 35.0 && slope_approx < 6.0 {
                Biome::WetlandBasin
            } else if temp_c < 9.0 {
                Biome::BorealTaiga
            } else if alluvial_moisture < 0.28 {
                Biome::AridBarrens
            } else if alluvial_moisture > 0.55 {
                Biome::DenseCanopy
            } else {
                Biome::MesicGrassland
            };
            biome_seen_mask |= 1u16 << (biome as u8);

            let npk = match biome {
                Biome::WetlandBasin => 0.92,
                Biome::DenseCanopy => 0.80,
                Biome::MesicGrassland => 0.70,
                Biome::BorealTaiga => 0.45,
                Biome::AridBarrens => 0.28,
                _ => 0.15,
            };
            if matches!(
                biome,
                Biome::WetlandBasin | Biome::MesicGrassland | Biome::DenseCanopy | Biome::BorealTaiga
            ) && slope_approx < 8.0
            {
                vegetated_land_tiles += 1;
            }

            // Continuous geochemical province field (zero basin-modulo hardcoding!)
            let chem_field = fbm_2d(cfg.seed ^ 0xC4E3_1577, nx * 4.5, ny * 4.5, 3);
            let mut layers = [StratumMineral::Bedrock as u8; 8];
            layers[0] = if matches!(biome, Biome::WetlandBasin) {
                StratumMineral::SoilAlluvium as u8
            } else if q > 15.0 && lit == Lithology::Shale {
                StratumMineral::Clay as u8
            } else {
                StratumMineral::SoilAlluvium as u8
            };
            layers[1] = if q > 40.0 && chem_field > 0.52 {
                StratumMineral::PlacerCopperGold as u8
            } else if lit == Lithology::Shale || matches!(biome, Biome::WetlandBasin) {
                StratumMineral::Clay as u8
            } else {
                StratumMineral::Flint as u8
            };

            // Sedimentary/evaporite/laterite/phosphate/dolomite beds driven strictly by lithology & hydrology
            if lit == Lithology::Limestone {
                layers[2] = if chem_field > 0.54 {
                    StratumMineral::DolomiteMg as u8
                } else {
                    StratumMineral::Limestone as u8
                };
                layers[3] = if alluvial_moisture > 0.45 {
                    StratumMineral::PhosphoriteP as u8
                } else {
                    StratumMineral::Flint as u8
                };
            } else if lit == Lithology::Shale && chem_field < 0.52 {
                layers[2] = StratumMineral::BogIron as u8;
                layers[3] = StratumMineral::Coal as u8;
                layers[5] = StratumMineral::BitumenOil as u8;
                mineral_deposit_tiles += 1;
                basin_ore_mask[(b_id as usize) % 8] |= 1 << 2;
            } else if lit == Lithology::Shale && p > 0.52 {
                layers[2] = StratumMineral::Bauxite as u8;
                layers[3] = StratumMineral::Clay as u8;
                mineral_deposit_tiles += 1;
                basin_ore_mask[(b_id as usize) % 8] |= 1 << 3;
            } else if lit == Lithology::Sandstone && alluvial_moisture < 0.42 {
                layers[2] = StratumMineral::Salt as u8;
                layers[3] = if alluvial_moisture < 0.24 {
                    StratumMineral::NitrateEvaporite as u8
                } else {
                    StratumMineral::QuartzSilica as u8
                };
            }

            // Hydrothermal & magmatic fault veins driven by lithology + continuous geochemistry
            if fault_arc[idx] > 0.38 {
                if lit == Lithology::Basalt {
                    layers[4] = StratumMineral::Malachite as u8;
                    layers[5] = StratumMineral::IlmeniteTi as u8;
                    layers[6] = StratumMineral::CobaltiteCo as u8;
                    mineral_deposit_tiles += 1;
                    basin_ore_mask[(b_id as usize) % 8] |= 1 << 0;
                } else if lit == Lithology::Granite {
                    layers[4] = StratumMineral::Cassiterite as u8;
                    layers[5] = StratumMineral::SpodumeneLi as u8;
                    layers[6] = StratumMineral::QuartzSilica as u8;
                    mineral_deposit_tiles += 1;
                    basin_ore_mask[(b_id as usize) % 8] |= 1 << 1;
                } else if lit == Lithology::Metamorphic {
                    layers[4] = StratumMineral::Magnetite as u8;
                    layers[5] = StratumMineral::SulfurSulfide as u8;
                    layers[6] = if chem_field > 0.48 {
                        StratumMineral::ZincSphalerite as u8
                    } else {
                        StratumMineral::LeadSilver as u8
                    };
                    mineral_deposit_tiles += 1;
                    basin_ore_mask[(b_id as usize) % 8] |= 1 << 4;
                } else {
                    layers[4] = StratumMineral::BogIron as u8;
                    layers[5] = StratumMineral::LeadSilver as u8;
                    layers[6] = StratumMineral::ZincSphalerite as u8;
                    mineral_deposit_tiles += 1;
                    basin_ore_mask[(b_id as usize) % 8] |= 1 << 5;
                }
            }

            for &m in &layers {
                if (m as usize) < 32 {
                    mineral_seen_mask |= 1u32 << m;
                }
            }

            let tile = &mut grid.base[idx];
            tile.elevation_m = z;
            tile.river_discharge = q;
            tile.precipitation = p;
            tile.temperature_mean_c = temp_c;
            tile.surface_moisture = alluvial_moisture;
            tile.soil_npk = npk;
            tile.lithology_id = lit as u8;
            tile.biome_id = biome as u8;
            tile.basin_id = b_id;
            tile.strata_layers = layers;
        }
    }

    let distinct_basins_with_ores = basin_ore_mask.iter().filter(|&&m| m != 0).count();
    let summary = WorldgenSummary {
        width: cfg.width,
        height: cfg.height,
        min_elevation_m: min_e,
        max_elevation_m: max_e,
        max_river_discharge: max_q,
        vegetated_land_tiles,
        mineral_deposit_tiles,
        distinct_mineral_types: mineral_seen_mask.count_ones() as usize,
        distinct_biomes: biome_seen_mask.count_ones() as usize,
        distinct_basins_with_ores,
        chunk_count: grid.active_chunks.len(),
    };
    (grid, summary)
}

/// Priority-flood algorithm ensuring every interior cell has a strictly non-increasing
/// drainage path to the map boundary (eliminates spurious closed depressions).
fn priority_flood_fill(elev: &mut [f32], w: usize, h: usize) {
    let n = w * h;
    let mut visited = vec![false; n];
    let mut heap = BinaryHeap::with_capacity(w * 2 + h * 2);

    for x in 0..w {
        for y in [0usize, h - 1] {
            let idx = y * w + x;
            if !visited[idx] {
                visited[idx] = true;
                heap.push(FloodCell {
                    elev: elev[idx],
                    idx,
                });
            }
        }
    }
    for y in 1..(h - 1) {
        for x in [0usize, w - 1] {
            let idx = y * w + x;
            if !visited[idx] {
                visited[idx] = true;
                heap.push(FloodCell {
                    elev: elev[idx],
                    idx,
                });
            }
        }
    }

    const DIRS: [(isize, isize); 8] = [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ];

    while let Some(cell) = heap.pop() {
        let cx = (cell.idx % w) as isize;
        let cy = (cell.idx / w) as isize;
        for (dx, dy) in DIRS {
            let nx = cx + dx;
            let ny = cy + dy;
            if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                continue;
            }
            let nidx = (ny as usize) * w + (nx as usize);
            if visited[nidx] {
                continue;
            }
            visited[nidx] = true;
            if elev[nidx] <= cell.elev {
                elev[nidx] = cell.elev + 0.005;
            }
            heap.push(FloodCell {
                elev: elev[nidx],
                idx: nidx,
            });
        }
    }
}

/// Compute steepest-descent D8 receivers, topological upstream->downstream order, and drainage area.
fn compute_flow_and_area(
    elev: &[f32],
    w: usize,
    h: usize,
    receivers: &mut [usize],
    area: &mut [f32],
    order: &mut Vec<usize>,
) {
    let n = w * h;
    receivers.fill(usize::MAX);
    area.fill(1.0);
    let mut indegree = vec![0u16; n];

    const DIRS: [(isize, isize, f32); 8] = [
        (-1, 0, 1.0),
        (1, 0, 1.0),
        (0, -1, 1.0),
        (0, 1, 1.0),
        (-1, -1, 1.414),
        (1, -1, 1.414),
        (-1, 1, 1.414),
        (1, 1, 1.414),
    ];

    for y in 1..(h - 1) {
        for x in 1..(w - 1) {
            let idx = y * w + x;
            let z = elev[idx];
            let mut best_slope = 0.0_f32;
            let mut best_r = usize::MAX;
            for (dx, dy, dist) in DIRS {
                let nx = (x as isize + dx) as usize;
                let ny = (y as isize + dy) as usize;
                let r = ny * w + nx;
                let slope = (z - elev[r]) / dist;
                if slope > best_slope {
                    best_slope = slope;
                    best_r = r;
                }
            }
            receivers[idx] = best_r;
            if best_r != usize::MAX {
                indegree[best_r] += 1;
            }
        }
    }

    // Kahn's topological sort (headwaters -> outlets)
    order.clear();
    for (idx, &deg) in indegree.iter().enumerate() {
        if deg == 0 {
            order.push(idx);
        }
    }
    let mut head = 0usize;
    while head < order.len() {
        let u = order[head];
        head += 1;
        let r = receivers[u];
        if r != usize::MAX {
            area[r] += area[u];
            indegree[r] -= 1;
            if indegree[r] == 0 {
                order.push(r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count_interior_sinks(grid: &DirtySparseGrid) -> usize {
        let w = grid.width as usize;
        let h = grid.height as usize;
        let mut sinks = 0usize;
        for y in 1..(h - 1) {
            for x in 1..(w - 1) {
                let z = grid.base[y * w + x].elevation_m;
                let mut has_lower = false;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nz = grid.base[(y as isize + dy) as usize * w + (x as isize + dx) as usize].elevation_m;
                        if nz < z {
                            has_lower = true;
                        }
                    }
                }
                if !has_lower {
                    sinks += 1;
                }
            }
        }
        sinks
    }

    #[test]
    fn worldgen_produces_sink_free_rivers_rain_shadows_and_all_24_periodic_elements() {
        let cfg = WorldgenConfig {
            width: 128,
            height: 128,
            seed: 42,
            valley_count: 4,
            seal_passes: false,
            climate: ClimateConfig::default(),
        };
        let (grid1, sum1) = generate_world(&cfg);
        let (grid2, sum2) = generate_world(&cfg);

        // Determinism
        assert_eq!(sum1, sum2);
        assert_eq!(grid1.base, grid2.base);

        // Hydrological continuity: zero interior sinks and large catchments
        assert_eq!(count_interior_sinks(&grid1), 0, "unsealed map must have zero interior sinks");
        assert!(sum1.max_river_discharge > 200.0);
        assert!(sum1.vegetated_land_tiles > 1200);

        // Orographic rain shadow check: windward (west quarter) wetter than leeward (east quarter)
        let w = grid1.width as usize;
        let h = grid1.height as usize;
        let base = &grid1.base;
        let west_p: f32 = (0..h).flat_map(|y| (0..w / 4).map(move |x| base[y * w + x].precipitation)).sum::<f32>()
            / ((h * (w / 4)) as f32);
        let east_p: f32 = (0..h).flat_map(|y| (3 * w / 4..w).map(move |x| base[y * w + x].precipitation)).sum::<f32>()
            / ((h * (w / 4)) as f32);
        assert!(west_p > east_p, "windward side ({west_p}) must be wetter than leeward rain shadow ({east_p})");

        // Generalized mineral & biome diversity
        assert!(sum1.mineral_deposit_tiles > 200);
        assert!(sum1.distinct_mineral_types >= 14);
        assert!(sum1.distinct_biomes >= 5);
        assert!(sum1.distinct_basins_with_ores >= 3);

        // --ablate-passes raises ridge height AND stays 100% sink-free!
        let sealed_cfg = WorldgenConfig {
            seal_passes: true,
            ..cfg
        };
        let (sealed_grid, sealed_sum) = generate_world(&sealed_cfg);
        assert!(sealed_sum.max_elevation_m > sum1.max_elevation_m);
        assert_eq!(count_interior_sinks(&sealed_grid), 0, "sealed-pass map must ALSO have zero interior sinks");

        // Every stratum 0..=23 conserves mass AND all 24 periodic elements appear across strata
        let mut el_mask = 0u32;
        for id in 0..=23u8 {
            let comp = stratum_to_matter_comp(id, 1000.0);
            assert!(
                (comp.total_grams() - 1000.0).abs() < 1e-2,
                "stratum {id} did not conserve 1000 g: got {}",
                comp.total_grams()
            );
            for s in 0..6 {
                if comp.ids[s] != Element::EMPTY && comp.grams[s] > 0.0 {
                    el_mask |= 1u32 << comp.ids[s];
                }
            }
        }
        assert_eq!(el_mask.count_ones(), 24, "all 24 periodic elements must be represented in crustal strata");
    }
}
