//! seed-det geomorphology, drainage erosion, climate, and mineral strata gen

mod climate;
mod hydrology;
mod minerals;
mod terrain;
mod types;

pub use minerals::{StratumMineral, stratum_to_matter_comp};
pub use types::{
    BIOME_COUNT, Biome, ClimateConfig, DEFAULT_MAX_TRANSIENT_BYTES, LITHOLOGY_COUNT, Lithology,
    MAX_VALLEY_COUNT, MIN_VALLEY_COUNT, MINERAL_COUNT, STRATA_LAYER_COUNT, WorldgenConfig,
    WorldgenError, WorldgenLimits, WorldgenSummary, estimate_transient_bytes,
};

use auton_ca::DirtySparseGrid;

pub fn generate_world(
    cfg: &WorldgenConfig,
) -> Result<(DirtySparseGrid, WorldgenSummary), WorldgenError> {
    generate_world_with_limits(cfg, &WorldgenLimits::default())
}

/// checks `limits` before allocating transient buffers
pub fn generate_world_with_limits(
    cfg: &WorldgenConfig,
    limits: &WorldgenLimits,
) -> Result<(DirtySparseGrid, WorldgenSummary), WorldgenError> {
    cfg.validate_with_limits(limits)?;

    let w = cfg.width as usize;
    let h = cfg.height as usize;
    let n = w.checked_mul(h).ok_or(WorldgenError::IndexOverflow {
        width: cfg.width,
        height: cfg.height,
    })?;
    if u32::try_from(n).is_err() {
        return Err(WorldgenError::IndexOverflow {
            width: cfg.width,
            height: cfg.height,
        });
    }

    // stage 1: plates, sutures, faults, lithology, coastlines
    let mut tectonics = terrain::generate_tectonics(cfg, w, h, n);

    // stage 2: priority-flood drain, stream-power incision, hillslope diffusion
    let drainage = hydrology::erode_and_drain(
        w,
        h,
        n,
        cfg.seal_passes,
        &mut tectonics.elev,
        &tectonics.meta_bits,
    );

    // stage 3: orographic precip + river discharge (reuses `uplift` buffer)
    let precip_q =
        climate::compute_orographic_precip(w, n, &tectonics.elev, cfg.climate.wind_from_east);
    let mut discharge = tectonics.uplift;
    hydrology::accumulate_discharge(
        w,
        h,
        n,
        &tectonics.elev,
        &precip_q,
        &drainage,
        &mut discharge,
    );

    // stage 4: climate, biomes, strata, chunk assembly
    climate::assemble_chunks_and_summary(
        cfg,
        w,
        h,
        &tectonics.elev,
        &discharge,
        &precip_q,
        &tectonics.meta_bits,
    )
}
