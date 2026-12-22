//! Orographic precipitation, biome classification, soil fertility, and chunk assembly.

use crate::minerals::{StratumMineral, generate_strata_column, is_ore_mineral};
use crate::terrain::FAULT_ORE_BIT;
use crate::types::{
    Biome, Lithology, MINERAL_COUNT, WorldgenConfig, WorldgenError, WorldgenSummary,
};
use auton_ca::{BaseTileStrata, CHUNK_DIM, CHUNK_TILES, DirtySparseGrid, StaticChunk};
use auton_core::math::{clamp_finite, ln_1pf, sanitize_f32};
use rayon::prelude::*;

/// Computes quantized orographic precipitation (`0..=255`) across rows along the wind axis.
pub(crate) fn compute_orographic_precip(
    w: usize,
    n: usize,
    elev: &[f32],
    wind_from_east: bool,
) -> Vec<u8> {
    let mut precip_q = vec![0u8; n];
    precip_q
        .par_chunks_mut(w)
        .enumerate()
        .for_each(|(y, p_row)| {
            let row_off = y * w;
            let mut moisture = 0.88f32;
            let mut prev_z = 0.0f32;
            for step in 0..w {
                let x = if wind_from_east { w - 1 - step } else { step };
                let z = elev[row_off + x].max(0.0);
                let rise = (z - prev_z).max(0.0);
                let oro_boost = (rise / 140.0).min(0.45);
                let rain = if elev[row_off + x] <= 0.0 {
                    moisture = (moisture + 0.09).min(1.0);
                    clamp_finite(0.55 + moisture * 0.25, 0.0, 1.0)
                } else {
                    let drop = clamp_finite(
                        moisture * (0.045 + oro_boost * 0.55) + 0.03 * oro_boost,
                        0.0,
                        moisture,
                    );
                    moisture = (moisture - drop).max(0.06);
                    clamp_finite(drop * 7.5 + 0.06 * moisture, 0.04, 1.0)
                };
                p_row[x] = (clamp_finite(rain, 0.0, 1.0) * 255.0).round() as u8;
                prev_z = z;
            }
        });
    precip_q
}

/// Stage 4: Climate, biome synthesis, mineral strata, and chunk assembly.
#[allow(clippy::too_many_arguments)]
pub(crate) fn assemble_chunks_and_summary(
    cfg: &WorldgenConfig,
    w: usize,
    h: usize,
    elev: &[f32],
    discharge: &[f32],
    precip_q: &[u8],
    meta_bits: &[u8],
) -> Result<(DirtySparseGrid, WorldgenSummary), WorldgenError> {
    let mut grid = DirtySparseGrid::try_new(cfg.width, cfg.height).map_err(|_| {
        WorldgenError::InvalidDimensions {
            width: cfg.width,
            height: cfg.height,
            chunk_dim: CHUNK_DIM,
        }
    })?;

    let chunks_x = grid.chunks_x as usize;
    let chunks_y = grid.chunks_y as usize;
    let warm_edge = cfg.climate.warm_edge_temp_c;
    let lat_span = cfg.climate.lat_temp_span_c;
    let inv_h = 1.0 / (h.max(1) as f32);
    let valley_count = cfg.valley_count as usize;
    let seed = cfg.seed;

    let chunk_results: Vec<(StaticChunk, ChunkGenStats)> = (0..(chunks_x * chunks_y))
        .into_par_iter()
        .map(|chunk_idx| {
            let cx = chunk_idx % chunks_x;
            let cy = chunk_idx / chunks_x;
            let x0 = cx * CHUNK_DIM;
            let y0 = cy * CHUNK_DIM;
            let mut tiles = [BaseTileStrata::default(); CHUNK_TILES];
            let mut stats = ChunkGenStats::default();

            for ly in 0..CHUNK_DIM {
                let y = y0 + ly;
                let ny = (y as f32 + 0.5) * inv_h;
                let row_off = y * w;
                for lx in 0..CHUNK_DIM {
                    let x = x0 + lx;
                    let idx = row_off + x;
                    let z = sanitize_f32(elev[idx], 0.0);
                    let q = sanitize_f32(discharge[idx], 0.0);
                    let p = (precip_q[idx] as f32) / 255.0;
                    let meta = meta_bits[idx];
                    let lith_id = meta & 0x07;
                    let lith = Lithology::try_from_u8(lith_id).unwrap_or(Lithology::Granite);
                    let basin_id = (meta >> 3) & 0x07;
                    let has_ore_fault = (meta & FAULT_ORE_BIT) != 0;

                    let temp_c =
                        clamp_finite(warm_edge - 0.0065 * z.max(0.0) - lat_span * ny, -30.0, 48.0);
                    let alluvial_moist = clamp_finite(p * 0.7 + ln_1pf(q) * 0.14, 0.05, 1.0);

                    let biome = classify_biome(z, q, temp_c, alluvial_moist);
                    let soil_npk = compute_soil_npk(biome, alluvial_moist, lith);
                    let strata = generate_strata_column(
                        z,
                        q,
                        alluvial_moist,
                        biome,
                        lith,
                        basin_id,
                        has_ore_fault,
                        x as u32,
                        y as u32,
                        seed,
                    );

                    stats.min_elev = stats.min_elev.min(z);
                    stats.max_elev = stats.max_elev.max(z);
                    stats.max_discharge = stats.max_discharge.max(q);
                    stats.biome_mask |= 1u8 << (biome as u8);

                    if matches!(
                        biome,
                        Biome::WetlandBasin
                            | Biome::MesicGrassland
                            | Biome::DenseCanopy
                            | Biome::BorealTaiga
                    ) {
                        stats.vegetated_land_tiles += 1;
                    }

                    let mut has_deposit = false;
                    let mut has_ore = false;
                    for &m_id in &strata {
                        if (m_id as usize) < MINERAL_COUNT {
                            stats.mineral_mask |= 1u32 << m_id;
                        }
                        if m_id != StratumMineral::SoilAlluvium as u8
                            && m_id != StratumMineral::Bedrock as u8
                        {
                            has_deposit = true;
                        }
                        if is_ore_mineral(m_id) {
                            has_ore = true;
                        }
                    }
                    if has_deposit {
                        stats.mineral_deposit_tiles += 1;
                    }
                    if has_ore && (basin_id as usize) < valley_count {
                        stats.basin_ore_mask |= 1u8 << basin_id;
                    }

                    tiles[ly * CHUNK_DIM + lx] = BaseTileStrata::pack(
                        z,
                        q,
                        p,
                        temp_c,
                        alluvial_moist,
                        soil_npk,
                        lith as u8,
                        biome as u8,
                        basin_id,
                        strata,
                    );
                }
            }

            (StaticChunk::from_tiles(tiles), stats)
        })
        .collect();

    let mut min_elevation_m = f32::INFINITY;
    let mut max_elevation_m = f32::NEG_INFINITY;
    let mut max_river_discharge = 0.0f32;
    let mut vegetated_land_tiles = 0usize;
    let mut mineral_deposit_tiles = 0usize;
    let mut mineral_mask = 0u32;
    let mut biome_mask = 0u8;
    let mut basin_ore_mask = 0u8;

    for (i, (chunk, stats)) in chunk_results.into_iter().enumerate() {
        grid.base.chunks[i] = chunk;
        min_elevation_m = min_elevation_m.min(stats.min_elev);
        max_elevation_m = max_elevation_m.max(stats.max_elev);
        max_river_discharge = max_river_discharge.max(stats.max_discharge);
        vegetated_land_tiles += stats.vegetated_land_tiles;
        mineral_deposit_tiles += stats.mineral_deposit_tiles;
        mineral_mask |= stats.mineral_mask;
        biome_mask |= stats.biome_mask;
        basin_ore_mask |= stats.basin_ore_mask;
    }

    if !min_elevation_m.is_finite()
        || !max_elevation_m.is_finite()
        || !max_river_discharge.is_finite()
    {
        return Err(WorldgenError::NonFiniteState { stage: "summary" });
    }

    let summary = WorldgenSummary {
        width: cfg.width,
        height: cfg.height,
        min_elevation_m,
        max_elevation_m,
        max_river_discharge,
        vegetated_land_tiles,
        mineral_deposit_tiles,
        distinct_mineral_types: mineral_mask.count_ones() as usize,
        distinct_biomes: biome_mask.count_ones() as usize,
        distinct_basins_with_ores: basin_ore_mask.count_ones() as usize,
        chunk_count: grid.base.chunks.len(),
    };

    Ok((grid, summary))
}

#[derive(Debug, Clone, Copy)]
struct ChunkGenStats {
    min_elev: f32,
    max_elev: f32,
    max_discharge: f32,
    vegetated_land_tiles: usize,
    mineral_deposit_tiles: usize,
    mineral_mask: u32,
    biome_mask: u8,
    basin_ore_mask: u8,
}

impl Default for ChunkGenStats {
    fn default() -> Self {
        Self {
            min_elev: f32::INFINITY,
            max_elev: f32::NEG_INFINITY,
            max_discharge: 0.0,
            vegetated_land_tiles: 0,
            mineral_deposit_tiles: 0,
            mineral_mask: 0,
            biome_mask: 0,
            basin_ore_mask: 0,
        }
    }
}

#[inline]
fn classify_biome(elev_m: f32, discharge: f32, temp_c: f32, moist: f32) -> Biome {
    if elev_m <= 0.0 {
        Biome::PelagicOcean
    } else if elev_m > 780.0 || temp_c < -2.0 {
        Biome::AlpineTundra
    } else if elev_m > 420.0 {
        Biome::Montane
    } else if discharge > 40.0 || (elev_m < 45.0 && moist > 0.72) {
        Biome::WetlandBasin
    } else if temp_c < 7.0 {
        Biome::BorealTaiga
    } else if moist < 0.32 {
        Biome::AridBarrens
    } else if moist > 0.56 {
        Biome::DenseCanopy
    } else {
        Biome::MesicGrassland
    }
}

#[inline]
fn compute_soil_npk(biome: Biome, moist: f32, lith: Lithology) -> f32 {
    let base = match biome {
        Biome::PelagicOcean => 0.0,
        Biome::WetlandBasin => 0.85,
        Biome::DenseCanopy => 0.72,
        Biome::MesicGrassland => 0.78,
        Biome::BorealTaiga => 0.48,
        Biome::Montane => 0.30,
        Biome::AridBarrens => 0.22,
        Biome::AlpineTundra => 0.14,
    };
    let lith_bonus = match lith {
        Lithology::Limestone | Lithology::Basalt => 0.08,
        Lithology::Shale | Lithology::Sandstone => 0.04,
        Lithology::Granite | Lithology::Metamorphic => -0.02,
    };
    clamp_finite(base * (0.65 + 0.35 * moist) + lith_bonus, 0.0, 1.0)
}
