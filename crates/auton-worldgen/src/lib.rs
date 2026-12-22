//! Seed-deterministic geomorphology, drainage erosion, climate, and mineral strata generation.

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

/// Generates a deterministic world using [`WorldgenLimits::default`].
pub fn generate_world(
    cfg: &WorldgenConfig,
) -> Result<(DirtySparseGrid, WorldgenSummary), WorldgenError> {
    generate_world_with_limits(cfg, &WorldgenLimits::default())
}

/// Generates a deterministic world enforcing `limits` before allocating transient buffers.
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

    // Stage 1: Tectonic plates, sutures, fault arcs, lithology, coastlines.
    let mut tectonics = terrain::generate_tectonics(cfg, w, h, n);

    // Stage 2: Priority-Flood sink drainage, stream-power incision, and hillslope diffusion.
    let drainage = hydrology::erode_and_drain(
        w,
        h,
        n,
        cfg.seal_passes,
        &mut tectonics.elev,
        &tectonics.meta_bits,
    );

    // Stage 3: Orographic moisture & river discharge (reuse `uplift` buffer as `discharge`).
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

    // Stage 4: Climate, biome synthesis, mineral strata & chunk assembly.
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
