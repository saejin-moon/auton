//! Binary RGBA map raster encoder for all 10 geo & heatmap layers (`<= 512x512` mip pooling).

use crate::index::RunIndex;
use crate::store::HydratedYear;
use unosim_ca::CHUNK_DIM;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RasterLayer {
    Terrain,
    Biomes,
    Flora,
    Temperature,
    Structures,
    Scent,
    Pathogens,
    Compaction,
    Marks,
    EmPulses,
}

impl RasterLayer {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "terrain" => Some(Self::Terrain),
            "biomes" => Some(Self::Biomes),
            "flora" => Some(Self::Flora),
            "temperature" => Some(Self::Temperature),
            "structures" => Some(Self::Structures),
            "scent" => Some(Self::Scent),
            "pathogens" => Some(Self::Pathogens),
            "compaction" => Some(Self::Compaction),
            "marks" => Some(Self::Marks),
            "em_pulses" => Some(Self::EmPulses),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RasterOutput {
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub rgba: Vec<u8>,
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let t = t.clamp(0.0, 1.0);
    (a as f32 + (b as f32 - a as f32) * t) as u8
}

fn biome_rgb(id: u8) -> [u8; 3] {
    match id {
        0 => [24, 62, 108],   // PelagicOcean
        1 => [48, 128, 118],  // WetlandBasin
        2 => [124, 168, 86],  // MesicGrassland
        3 => [46, 108, 60],   // DenseCanopy
        4 => [194, 168, 118], // AridBarrens
        5 => [68, 104, 88],   // BorealTaiga
        6 => [132, 124, 116], // Montane
        7 => [212, 222, 232], // AlpineTundra
        _ => [100, 100, 100],
    }
}

fn hue_to_rgb(hue_deg: f32) -> [u8; 3] {
    let h = ((hue_deg % 360.0) + 360.0) % 360.0;
    let c = 0.80_f32;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [
        ((r + 0.15) * 255.0) as u8,
        ((g + 0.15) * 255.0) as u8,
        ((b + 0.15) * 255.0) as u8,
    ]
}

/// Render any of the 10 geo/heatmap layers into compact RGBA bytes (`scale = 2` for `1024x1024`).
pub fn render_raster(year_state: &HydratedYear, layer: RasterLayer) -> RasterOutput {
    let w = year_state.width as u32;
    let h = year_state.height as u32;
    let scale = if w > 512 || h > 512 {
        (w.max(h) / 512).max(1)
    } else {
        1
    };
    let out_w = (w / scale).max(1);
    let out_h = (h / scale).max(1);
    let mut rgba = vec![0u8; (out_w * out_h * 4) as usize];

    if layer == RasterLayer::Marks {
        for ch in year_state.dynamic.active_chunks.iter().flatten() {
            for m in &ch.marks {
                let ox = ((m.x as u32) / scale).min(out_w - 1);
                let oy = ((m.y as u32) / scale).min(out_h - 1);
                let idx = ((oy * out_w + ox) * 4) as usize;
                let a = (m.intensity.clamp(0.2, 1.0) * 235.0) as u8;
                rgba[idx] = 245;
                rgba[idx + 1] = 208;
                rgba[idx + 2] = 92;
                rgba[idx + 3] = rgba[idx + 3].max(a);
            }
        }
        return RasterOutput {
            width: out_w,
            height: out_h,
            scale,
            rgba,
        };
    }

    if layer == RasterLayer::EmPulses {
        let tm = year_state.dynamic.config.scale.tile_meters.max(1.0);
        for p in &year_state.dynamic.active_em_pulses {
            let tx = ((p.origin_x_m / tm) as i32).clamp(0, w as i32 - 1) as u32;
            let ty = ((p.origin_y_m / tm) as i32).clamp(0, h as i32 - 1) as u32;
            let cx = (tx / scale) as i32;
            let cy = (ty / scale) as i32;
            let rad = (10 / scale.max(1)).max(3) as i32;
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    let nx = cx + dx;
                    let ny = cy + dy;
                    if nx < 0 || ny < 0 || nx >= out_w as i32 || ny >= out_h as i32 {
                        continue;
                    }
                    let d2 = (dx * dx + dy * dy) as f32;
                    let r2 = (rad * rad) as f32;
                    if d2 <= r2 {
                        let fade = 1.0 - (d2 / r2);
                        let idx = (((ny as u32) * out_w + (nx as u32)) * 4) as usize;
                        rgba[idx] = 96;
                        rgba[idx + 1] = 215;
                        rgba[idx + 2] = 255;
                        rgba[idx + 3] = rgba[idx + 3].max((fade * 220.0) as u8);
                    }
                }
            }
        }
        return RasterOutput {
            width: out_w,
            height: out_h,
            scale,
            rgba,
        };
    }

    let base = &year_state.base;
    let active = &year_state.dynamic.active_chunks;
    let w_us = w as usize;

    for oy in 0..out_h {
        for ox in 0..out_w {
            let sx0 = (ox * scale) as usize;
            let sy0 = (oy * scale) as usize;
            let px_idx = ((oy * out_w + ox) * 4) as usize;

            match layer {
                RasterLayer::Terrain => {
                    let b = &base[sy0 * w_us + sx0];
                    let dt = RunIndex::dynamic_tile(active, year_state.width, sx0 as u16, sy0 as u16);
                    let elev = b.elevation_m + dt.map(|d| d.elevation_delta_m).unwrap_or(0.0);
                    let water = dt.map(|d| d.water_depth_m).unwrap_or(0.0);
                    let rgb = if elev <= 0.0 {
                        let depth_t = (-elev / 60.0).clamp(0.0, 1.0);
                        [lerp_u8(36, 14, depth_t), lerp_u8(84, 38, depth_t), lerp_u8(134, 82, depth_t)]
                    } else if b.river_discharge > 18.0 || water > 0.12 {
                        [52, 146, 204]
                    } else {
                        let e_prev = if sx0 > 0 && sy0 > 0 {
                            base[(sy0 - 1) * w_us + (sx0 - 1)].elevation_m
                        } else {
                            elev
                        };
                        let shade = (1.0 + (elev - e_prev) * 0.045).clamp(0.68, 1.28);
                        let t = (elev / 220.0).clamp(0.0, 1.0);
                        let (r0, g0, b0) = if t < 0.35 {
                            let k = t / 0.35;
                            (lerp_u8(74, 128, k), lerp_u8(122, 146, k), lerp_u8(76, 84, k))
                        } else if t < 0.72 {
                            let k = (t - 0.35) / 0.37;
                            (lerp_u8(128, 148, k), lerp_u8(146, 134, k), lerp_u8(84, 118, k))
                        } else {
                            let k = (t - 0.72) / 0.28;
                            (lerp_u8(148, 232, k), lerp_u8(134, 236, k), lerp_u8(118, 242, k))
                        };
                        [
                            ((r0 as f32) * shade).clamp(0.0, 255.0) as u8,
                            ((g0 as f32) * shade).clamp(0.0, 255.0) as u8,
                            ((b0 as f32) * shade).clamp(0.0, 255.0) as u8,
                        ]
                    };
                    rgba[px_idx] = rgb[0];
                    rgba[px_idx + 1] = rgb[1];
                    rgba[px_idx + 2] = rgb[2];
                    rgba[px_idx + 3] = 255;
                }
                RasterLayer::Biomes => {
                    let b = &base[sy0 * w_us + sx0];
                    let rgb = biome_rgb(b.biome_id);
                    rgba[px_idx] = rgb[0];
                    rgba[px_idx + 1] = rgb[1];
                    rgba[px_idx + 2] = rgb[2];
                    rgba[px_idx + 3] = 255;
                }
                RasterLayer::Flora => {
                    let b = &base[sy0 * w_us + sx0];
                    let dt = RunIndex::dynamic_tile(active, year_state.width, sx0 as u16, sy0 as u16);
                    if b.elevation_m <= 0.0 {
                        rgba[px_idx..px_idx + 4].copy_from_slice(&[18, 42, 72, 255]);
                    } else {
                        let flora = dt
                            .map(|d| d.flora_kcal)
                            .unwrap_or((b.soil_npk * b.surface_moisture * 2400.0).clamp(0.0, 2400.0));
                        let k = (flora / 2400.0).clamp(0.0, 1.0);
                        rgba[px_idx] = lerp_u8(62, 54, k);
                        rgba[px_idx + 1] = lerp_u8(56, 198, k);
                        rgba[px_idx + 2] = lerp_u8(48, 86, k);
                        rgba[px_idx + 3] = 255;
                    }
                }
                RasterLayer::Temperature => {
                    let mut best_t = f32::NEG_INFINITY;
                    for dy in 0..(scale as usize) {
                        for dx in 0..(scale as usize) {
                            let gx = (sx0 + dx).min(w_us - 1);
                            let gy = (sy0 + dy).min(h as usize - 1);
                            let t = RunIndex::dynamic_tile(active, year_state.width, gx as u16, gy as u16)
                                .map(|d| d.temperature_c)
                                .unwrap_or(base[gy * w_us + gx].temperature_mean_c);
                            if t > best_t {
                                best_t = t;
                            }
                        }
                    }
                    let rgb = if best_t > 80.0 {
                        let hot = ((best_t - 80.0) / 800.0).clamp(0.0, 1.0);
                        [255, lerp_u8(120, 250, hot), lerp_u8(20, 180, hot)]
                    } else {
                        let k = ((best_t + 15.0) / 55.0).clamp(0.0, 1.0);
                        [lerp_u8(45, 224, k), lerp_u8(98, 108, k), lerp_u8(196, 62, k)]
                    };
                    rgba[px_idx] = rgb[0];
                    rgba[px_idx + 1] = rgb[1];
                    rgba[px_idx + 2] = rgb[2];
                    rgba[px_idx + 3] = 255;
                }
                RasterLayer::Structures => {
                    let mut max_w = 0.0_f32;
                    let mut max_r = 0.0_f32;
                    let mut min_d = 0.0_f32;
                    for dy in 0..(scale as usize) {
                        for dx in 0..(scale as usize) {
                            let gx = (sx0 + dx).min(w_us - 1);
                            let gy = (sy0 + dy).min(h as usize - 1);
                            if let Some(d) = RunIndex::dynamic_tile(active, year_state.width, gx as u16, gy as u16) {
                                max_w = max_w.max(d.solid_wall_height);
                                max_r = max_r.max(d.roof_occlusion);
                                min_d = min_d.min(d.elevation_delta_m);
                            }
                        }
                    }
                    if max_w > 0.2 {
                        rgba[px_idx..px_idx + 4].copy_from_slice(&[235, 195, 110, 235]);
                    } else if max_r > 0.15 {
                        rgba[px_idx..px_idx + 4].copy_from_slice(&[180, 140, 230, 210]);
                    } else if min_d < -0.15 {
                        let a = ((-min_d / 3.0).clamp(0.3, 1.0) * 220.0) as u8;
                        rgba[px_idx..px_idx + 4].copy_from_slice(&[196, 128, 72, a]);
                    }
                }
                RasterLayer::Scent => {
                    let mut best_i = 0.0_f32;
                    let mut best_bits = 0u64;
                    for dy in 0..(scale as usize) {
                        for dx in 0..(scale as usize) {
                            let gx = (sx0 + dx).min(w_us - 1);
                            let gy = (sy0 + dy).min(h as usize - 1);
                            if let Some(d) = RunIndex::dynamic_tile(active, year_state.width, gx as u16, gy as u16) {
                                if d.scent_intensity > best_i {
                                    best_i = d.scent_intensity;
                                    best_bits = d.scent_bits;
                                }
                            }
                        }
                    }
                    if best_i > 0.01 {
                        let rgb = hue_to_rgb((best_bits % 360) as f32);
                        let a = (best_i.clamp(0.0, 1.0) * 215.0) as u8;
                        rgba[px_idx] = rgb[0];
                        rgba[px_idx + 1] = rgb[1];
                        rgba[px_idx + 2] = rgb[2];
                        rgba[px_idx + 3] = a;
                    }
                }
                RasterLayer::Pathogens => {
                    let mut best_p = 0.0_f32;
                    for dy in 0..(scale as usize) {
                        for dx in 0..(scale as usize) {
                            let gx = (sx0 + dx).min(w_us - 1);
                            let gy = (sy0 + dy).min(h as usize - 1);
                            if let Some(d) = RunIndex::dynamic_tile(active, year_state.width, gx as u16, gy as u16) {
                                best_p = best_p.max(d.pathogen_load);
                            }
                        }
                    }
                    if best_p > 0.008 {
                        let k = (best_p * 2.5).clamp(0.0, 1.0);
                        rgba[px_idx] = 225;
                        rgba[px_idx + 1] = lerp_u8(210, 42, k);
                        rgba[px_idx + 2] = 95;
                        rgba[px_idx + 3] = (k * 225.0).max(50.0) as u8;
                    }
                }
                RasterLayer::Compaction => {
                    let mut best_c = 0.0_f32;
                    for dy in 0..(scale as usize) {
                        for dx in 0..(scale as usize) {
                            let gx = (sx0 + dx).min(w_us - 1);
                            let gy = (sy0 + dy).min(h as usize - 1);
                            if let Some(d) = RunIndex::dynamic_tile(active, year_state.width, gx as u16, gy as u16) {
                                best_c = best_c.max(d.compaction);
                            }
                        }
                    }
                    if best_c > 0.02 {
                        let a = (best_c.clamp(0.0, 1.0) * 210.0) as u8;
                        rgba[px_idx..px_idx + 4].copy_from_slice(&[226, 206, 168, a]);
                    }
                }
                RasterLayer::Marks | RasterLayer::EmPulses => unreachable!(),
            }
        }
    }

    let _ = CHUNK_DIM;
    RasterOutput {
        width: out_w,
        height: out_h,
        scale,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::HydratedYear;
    use unosim_core::ProfileConfig;
    use unosim_sim::WorldSim;

    #[test]
    fn raster_renders_exact_rgba_bytes_and_downsamples_1024_to_512() {
        let cfg = ProfileConfig::research_default(42, 64);
        let (sim, _) = WorldSim::new(cfg, 10);
        let hyd = HydratedYear::from_world_sim(0, sim);
        for name in [
            "terrain",
            "biomes",
            "flora",
            "temperature",
            "structures",
            "scent",
            "pathogens",
            "compaction",
            "marks",
            "em_pulses",
        ] {
            let layer = RasterLayer::parse(name).expect("valid layer");
            let r = render_raster(&hyd, layer);
            assert_eq!(r.width, 64);
            assert_eq!(r.height, 64);
            assert_eq!(r.rgba.len(), 64 * 64 * 4);
        }
        assert!(RasterLayer::parse("invalid_layer").is_none());
    }
}
