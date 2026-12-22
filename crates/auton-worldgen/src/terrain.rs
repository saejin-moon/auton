//! Tectonic basin generation, lithology assignment, coastlines, and procedural noise.

use crate::types::{LITHOLOGY_COUNT, WorldgenConfig};
use auton_core::DetRng;
use auton_core::math::{clamp_finite, sanitize_f32};
use auton_core::rng::quick_hash;
use rayon::prelude::*;

pub(crate) const FAULT_PASS_SEAL_BIT: u8 = 1 << 6;
pub(crate) const FAULT_ORE_BIT: u8 = 1 << 7;
const FAULT_PASS_SEAL_THRESHOLD: f32 = 0.35;
const FAULT_ORE_THRESHOLD: f32 = 0.38;
const WORLDGEN_RNG_DOMAIN: u64 = 0x5747_454E;

pub(crate) struct TectonicField {
    pub(crate) uplift: Vec<f32>,
    pub(crate) elev: Vec<f32>,
    pub(crate) meta_bits: Vec<u8>,
}

/// Stage 1: Tectonic plates, sutures, fault arcs, lithology, and coastlines.
pub(crate) fn generate_tectonics(
    cfg: &WorldgenConfig,
    w: usize,
    h: usize,
    n: usize,
) -> TectonicField {
    let mut rng = DetRng::new(cfg.seed, 0, WORLDGEN_RNG_DOMAIN);
    let valley_count = cfg.valley_count as usize;
    let mut basins = Vec::with_capacity(valley_count);
    for i in 0..valley_count {
        let base_angle = (i as f32) * (core::f32::consts::TAU / (valley_count as f32));
        let jitter_a = (rng.next_f32() - 0.5) * 0.55;
        let angle = base_angle + jitter_a;
        let radius = 0.16 + rng.next_f32() * 0.22;
        let bx = clamp_finite(0.5 + angle.cos() * radius, 0.16, 0.84);
        let by = clamp_finite(0.5 + angle.sin() * radius, 0.16, 0.84);
        basins.push((bx, by));
    }

    let mut uplift = vec![0.0f32; n];
    let mut elev = vec![0.0f32; n];
    let mut meta_bits = vec![0u8; n];

    let seed = cfg.seed;
    let seal_passes = cfg.seal_passes;
    let inv_w = 1.0 / (w.max(1) as f32);
    let inv_h = 1.0 / (h.max(1) as f32);

    elev.par_chunks_mut(w)
        .zip(uplift.par_chunks_mut(w))
        .zip(meta_bits.par_chunks_mut(w))
        .enumerate()
        .for_each(|(y, ((elev_row, uplift_row), meta_row))| {
            let ny = (y as f32 + 0.5) * inv_h;
            for x in 0..w {
                let nx = (x as f32 + 0.5) * inv_w;

                // Domain-warped coordinates
                let warp_x = (fbm_2d(nx * 3.1, ny * 3.1, seed ^ 0x1111, 3) - 0.5) * 0.22;
                let warp_y = (fbm_2d(nx * 3.1 + 7.3, ny * 3.1 - 4.1, seed ^ 0x2222, 3) - 0.5) * 0.22;
                let wx = nx + warp_x;
                let wy = ny + warp_y;

                // Two nearest Voronoi basins
                let mut d1 = f32::INFINITY;
                let mut d2 = f32::INFINITY;
                let mut best_v = 0usize;
                for (i, &(bx, by)) in basins.iter().enumerate() {
                    let dx = wx - bx;
                    let dy = wy - by;
                    let d = (dx * dx + dy * dy).sqrt();
                    if d < d1 {
                        d2 = d1;
                        d1 = d;
                        best_v = i;
                    } else if d < d2 {
                        d2 = d;
                    }
                }

                let suture_t = (1.0 - ((d2 - d1) / 0.16).min(1.0)).max(0.0);
                let suture = suture_t * suture_t;

                let ridge_noise = ridged_fbm_2d(wx * 6.5, wy * 6.5, seed ^ 0x3333, 4);
                let pass_carve = if seal_passes {
                    0.0
                } else {
                    let pn = fbm_2d(wx * 4.5 + 1.9, wy * 4.5 - 3.7, seed ^ 0x4444, 3);
                    if pn > 0.58 { (pn - 0.58) * 1.4 } else { 0.0 }
                };

                let fault_dist = (1.3 * wx - 0.9 * wy - 0.12).abs();
                let fault_t = (1.0 - (fault_dist * 5.0).min(1.0)).max(0.0);
                let fault_band = fault_t * fault_t;
                let fault = (0.65 * suture + 0.55 * fault_band).min(1.0);

                // Continental mask with organic coastline fBM, radial falloff, and border taper
                let dx_c = nx - 0.5;
                let dy_c = ny - 0.5;
                let r_c = (dx_c * dx_c + dy_c * dy_c).sqrt() * 2.0;
                let coast_n = fbm_2d(nx * 4.2, ny * 4.2, seed ^ 0x5555, 4);
                let island_n = fbm_2d(nx * 9.0 + 3.1, ny * 9.0 + 1.7, seed ^ 0x6666, 3);
                let edge_d = nx.min(1.0 - nx).min(ny.min(1.0 - ny));
                let border_taper = if edge_d < 0.04 {
                    let t = (edge_d / 0.04).max(0.0);
                    t * t
                } else {
                    1.0
                };

                let cont_raw =
                    (coast_n * 0.78 + island_n * 0.22 - (r_c * 0.50 - 0.16)) * border_taper;
                let is_land = cont_raw > 0.22 && edge_d > 0.008;

                // Lithology derived from basin + slow geological fBM
                let lith_n = fbm_2d(wx * 5.0 + 11.1, wy * 5.0 - 9.4, seed ^ 0x7777, 2);
                let lith_idx = if fault > 0.45 {
                    ((lith_n * 3.0) as usize).min(2) // Granite / Basalt / Metamorphic near sutures
                } else {
                    ((lith_n * (LITHOLOGY_COUNT as f32)) as usize).min(LITHOLOGY_COUNT - 1)
                };

                let mut bits = (lith_idx as u8) | (((best_v as u8) & 0x07) << 3);
                if fault > FAULT_PASS_SEAL_THRESHOLD {
                    bits |= FAULT_PASS_SEAL_BIT;
                }
                if fault > FAULT_ORE_THRESHOLD {
                    bits |= FAULT_ORE_BIT;
                }
                meta_row[x] = bits;

                if is_land {
                    let base_h = (cont_raw - 0.22) * 580.0;
                    let mtns = (suture * 560.0 + fault_band * 240.0) * (0.45 + 0.85 * ridge_noise);
                    let carve = (pass_carve * 220.0).min(mtns * 0.55);
                    let detail = (fbm_2d(nx * 14.0, ny * 14.0, seed ^ 0x8888, 3) - 0.5) * 45.0;
                    let h_m = clamp_finite(0.5 + base_h + mtns - carve + detail, 0.5, 4200.0);
                    elev_row[x] = h_m;
                    uplift_row[x] = clamp_finite(0.15 + suture * 0.65 + fault_band * 0.35, 0.0, 2.0);
                } else {
                    let depth =
                        clamp_finite(-0.5 - (0.22 - cont_raw).max(0.0) * 140.0, -48.0, -0.5);
                    elev_row[x] = depth;
                    uplift_row[x] = 0.0;
                }
            }
        });

    TectonicField {
        uplift,
        elev,
        meta_bits,
    }
}

#[inline]
fn hash_noise_2d(ix: i32, iy: i32, seed: u64) -> f32 {
    let h = quick_hash(seed, ix as i64 as u64, iy as i64 as u64);
    ((h >> 40) as f32) * (1.0 / 16_777_216.0)
}

fn value_noise_2d(x: f32, y: f32, seed: u64) -> f32 {
    let sx = sanitize_f32(x, 0.0).clamp(-1.0e6, 1.0e6);
    let sy = sanitize_f32(y, 0.0).clamp(-1.0e6, 1.0e6);
    let fx = sx.floor();
    let fy = sy.floor();
    let ix = fx as i32;
    let iy = fy as i32;
    let tx = sx - fx;
    let ty = sy - fy;
    let ux = tx * tx * (3.0 - 2.0 * tx);
    let uy = ty * ty * (3.0 - 2.0 * ty);

    let v00 = hash_noise_2d(ix, iy, seed);
    let v10 = hash_noise_2d(ix.wrapping_add(1), iy, seed);
    let v01 = hash_noise_2d(ix, iy.wrapping_add(1), seed);
    let v11 = hash_noise_2d(ix.wrapping_add(1), iy.wrapping_add(1), seed);

    let a = v00 + (v10 - v00) * ux;
    let b = v01 + (v11 - v01) * ux;
    a + (b - a) * uy
}

fn fbm_2d(x: f32, y: f32, seed: u64, octaves: usize) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut freq = 1.0f32;
    let mut norm = 0.0f32;
    for oct in 0..octaves {
        sum +=
            value_noise_2d(x * freq, y * freq, seed.wrapping_add(oct as u64 * 0x9E37_79B9)) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

fn ridged_fbm_2d(x: f32, y: f32, seed: u64, octaves: usize) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut freq = 1.0f32;
    let mut norm = 0.0f32;
    for oct in 0..octaves {
        let n = value_noise_2d(x * freq, y * freq, seed.wrapping_add(oct as u64 * 0x85EB_CA6B));
        let r = 1.0 - (2.0 * n - 1.0).abs();
        sum += r * r * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}
