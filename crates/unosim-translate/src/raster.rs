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

const BAYER_4X4: [[f32; 4]; 4] = [
    [0.0 / 16.0, 8.0 / 16.0, 2.0 / 16.0, 10.0 / 16.0],
    [12.0 / 16.0, 4.0 / 16.0, 14.0 / 16.0, 6.0 / 16.0],
    [3.0 / 16.0, 11.0 / 16.0, 1.0 / 16.0, 9.0 / 16.0],
    [15.0 / 16.0, 7.0 / 16.0, 13.0 / 16.0, 5.0 / 16.0],
];

#[inline]
fn bayer_pick(x: u32, y: u32, t: f32, a: [u8; 3], b: [u8; 3]) -> [u8; 3] {
    let thresh = BAYER_4X4[(y & 3) as usize][(x & 3) as usize];
    if t.clamp(0.0, 1.0) > thresh { b } else { a }
}

#[inline]
fn shade_rgb(rgb: [u8; 3], factor: f32) -> [u8; 3] {
    [
        ((rgb[0] as f32) * factor).clamp(0.0, 255.0) as u8,
        ((rgb[1] as f32) * factor).clamp(0.0, 255.0) as u8,
        ((rgb[2] as f32) * factor).clamp(0.0, 255.0) as u8,
    ]
}

fn biome_rgb(id: u8) -> [u8; 3] {
    match id {
        0 => [20, 56, 98],    // PelagicOcean
        1 => [64, 132, 110],  // WetlandBasin
        2 => [138, 168, 92],  // MesicGrassland
        3 => [54, 112, 62],   // DenseCanopy
        4 => [198, 172, 120], // AridBarrens
        5 => [72, 108, 92],   // BorealTaiga
        6 => [138, 126, 114], // Montane
        7 => [216, 224, 232], // AlpineTundra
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
        w.max(h).div_ceil(512).max(1)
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
                    // River-preserving block sampling for 1024x1024 mip scale
                    let mut best_q = 0.0_f32;
                    let mut best_w = 0.0_f32;
                    let mut elev_sum = 0.0_f32;
                    let mut samples = 0.0_f32;
                    let mut rep_biome = 0u8;
                    let mut rep_moist = 0.0_f32;
                    for dy in 0..(scale as usize) {
                        for dx in 0..(scale as usize) {
                            let gx = (sx0 + dx).min(w_us - 1);
                            let gy = (sy0 + dy).min(h as usize - 1);
                            if let Some(bt) = base.get(gy * w_us + gx) {
                                let dt = RunIndex::dynamic_tile(active, year_state.width, gx as u16, gy as u16);
                                let e = bt.elevation_m + dt.map(|d| d.elevation_delta_m).unwrap_or(0.0);
                                elev_sum += e;
                                samples += 1.0;
                                if bt.river_discharge > best_q {
                                    best_q = bt.river_discharge;
                                }
                                let wd = dt.map(|d| d.water_depth_m).unwrap_or(0.0);
                                if wd > best_w {
                                    best_w = wd;
                                }
                                if dx == 0 && dy == 0 {
                                    rep_biome = bt.biome_id;
                                    rep_moist = bt.surface_moisture;
                                }
                            }
                        }
                    }
                    let elev = if samples > 0.0 { elev_sum / samples } else { 0.0 };

                    // Check immediate cardinal neighbors for crisp 1px shoreline & 30m topo contours
                    let mut borders_ocean = false;
                    let mut is_contour = false;
                    let band = (elev / 30.0).floor() as i32;
                    let step = scale as isize;
                    for (dx, dy) in [(-step, 0), (step, 0), (0, -step), (0, step)] {
                        let nx = (sx0 as isize + dx).clamp(0, w_us as isize - 1) as usize;
                        let ny = (sy0 as isize + dy).clamp(0, h as isize - 1) as usize;
                        if let Some(nb) = base.get(ny * w_us + nx) {
                            if nb.elevation_m <= 0.0 {
                                borders_ocean = true;
                            } else if elev > 0.0 && ((nb.elevation_m / 30.0).floor() as i32) < band {
                                is_contour = true;
                            }
                        }
                    }

                    let rgb = if elev <= 0.0 {
                        // 4-band Bayer-dithered ocean bathymetry
                        let d = (-elev).clamp(0.0, 48.0);
                        let deep = [11, 32, 58];
                        let shelf = [19, 54, 92];
                        let shallow = [32, 86, 128];
                        let surf = [64, 134, 172];
                        if d < 5.0 {
                            bayer_pick(ox, oy, d / 5.0, surf, shallow)
                        } else if d < 16.0 {
                            bayer_pick(ox, oy, (d - 5.0) / 11.0, shallow, shelf)
                        } else {
                            bayer_pick(ox, oy, ((d - 16.0) / 24.0).clamp(0.0, 1.0), shelf, deep)
                        }
                    } else if best_q > 28.0 || best_w > 0.14 {
                        // Crisp dendritic river channels
                        let river_dark = [28, 96, 158];
                        let river_bright = [64, 152, 212];
                        bayer_pick(ox, oy, (best_q / 140.0).clamp(0.15, 0.9), river_bright, river_dark)
                    } else {
                        // Directional NW hillshade
                        let e_nw = base
                            .get(sy0.saturating_sub(scale as usize) * w_us + sx0.saturating_sub(scale as usize))
                            .map(|t| t.elevation_m)
                            .unwrap_or(elev);
                        let e_w = base
                            .get(sy0 * w_us + sx0.saturating_sub(scale as usize))
                            .map(|t| t.elevation_m)
                            .unwrap_or(elev);
                        let slope_nw = (elev - 0.65 * e_nw - 0.35 * e_w).clamp(-22.0, 22.0);
                        let shade = (1.0 + slope_nw * 0.028).clamp(0.70, 1.24);

                        // Hypsometric + biome-tinted 1990s cartographic palette with 4x4 Bayer dithering
                        let base_col = if borders_ocean && elev < 14.0 {
                            // Crisp sandy/pebble shoreline
                            bayer_pick(ox, oy, 0.55, [196, 184, 138], [156, 166, 108])
                        } else if elev > 190.0 {
                            let k = ((elev - 190.0) / 55.0).clamp(0.0, 1.0);
                            bayer_pick(ox, oy, k, [164, 156, 148], [234, 238, 242])
                        } else if elev > 125.0 {
                            let k = ((elev - 125.0) / 65.0).clamp(0.0, 1.0);
                            bayer_pick(ox, oy, k, [142, 132, 98], [158, 148, 136])
                        } else {
                            // Lowland & hill biome texture (eliminates flat solid green slabs)
                            let (lo, hi, blend) = match rep_biome {
                                1 => ([68, 126, 104], [96, 148, 96], (elev / 40.0).clamp(0.0, 1.0)),
                                3 => ([48, 102, 58], [76, 130, 68], (1.0 - rep_moist).clamp(0.15, 0.85)),
                                4 => ([192, 168, 114], [166, 148, 98], (elev / 90.0).clamp(0.1, 0.9)),
                                5 => ([68, 104, 88], [94, 126, 98], (elev / 110.0).clamp(0.1, 0.9)),
                                _ => ([116, 154, 82], [148, 164, 96], (elev / 95.0).clamp(0.0, 1.0)),
                            };
                            bayer_pick(ox, oy, blend, lo, hi)
                        };
                        let lit = shade_rgb(base_col, shade);
                        if is_contour {
                            shade_rgb(lit, 0.78)
                        } else {
                            lit
                        }
                    };
                    rgba[px_idx] = rgb[0];
                    rgba[px_idx + 1] = rgb[1];
                    rgba[px_idx + 2] = rgb[2];
                    rgba[px_idx + 3] = 255;
                }
                RasterLayer::Biomes => {
                    let b = &base[sy0 * w_us + sx0];
                    let base_rgb = biome_rgb(b.biome_id);
                    let alt_rgb = shade_rgb(base_rgb, 0.88);
                    let rgb = bayer_pick(ox, oy, (b.elevation_m / 180.0).clamp(0.15, 0.85), alt_rgb, base_rgb);
                    rgba[px_idx] = rgb[0];
                    rgba[px_idx + 1] = rgb[1];
                    rgba[px_idx + 2] = rgb[2];
                    rgba[px_idx + 3] = 255;
                }
                RasterLayer::Flora => {
                    let b = &base[sy0 * w_us + sx0];
                    let dt = RunIndex::dynamic_tile(active, year_state.width, sx0 as u16, sy0 as u16);
                    if b.elevation_m <= 0.0 {
                        let c = bayer_pick(ox, oy, (-b.elevation_m / 36.0).clamp(0.0, 1.0), [24, 58, 92], [12, 32, 56]);
                        rgba[px_idx..px_idx + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                    } else {
                        let flora = dt.map(|d| d.flora_kcal).unwrap_or_else(|| {
                            if b.elevation_m > 0.0 && b.elevation_m < 195.0 {
                                (b.soil_npk * b.surface_moisture * 4800.0).clamp(0.0, 5500.0)
                            } else {
                                0.0
                            }
                        });
                        let k = (flora / 4800.0).clamp(0.0, 1.0);
                        let c = if k < 0.4 {
                            bayer_pick(ox, oy, k / 0.4, [96, 86, 66], [92, 134, 72])
                        } else {
                            bayer_pick(ox, oy, (k - 0.4) / 0.6, [92, 134, 72], [44, 178, 84])
                        };
                        rgba[px_idx..px_idx + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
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

        // Verify 1024x1024 downsamples via 2x2 river-preserving mip pooling to exact 512x512 RGBA
        let mut base1024 = vec![
            unosim_ca::BaseTileStrata {
                elevation_m: 40.0,
                biome_id: 2,
                temperature_mean_c: 18.0,
                soil_npk: 0.6,
                surface_moisture: 0.5,
                ..Default::default()
            };
            1024 * 1024
        ];
        base1024[100 * 1024 + 201].river_discharge = 120.0;
        let mut dyn1024 = hyd.dynamic.clone();
        dyn1024.config.grid_width = 1024;
        dyn1024.config.grid_height = 1024;
        dyn1024.active_chunks.clear();
        let hyd1024 = HydratedYear {
            year: 0,
            width: 1024,
            height: 1024,
            base: std::sync::Arc::new(base1024),
            dynamic: dyn1024,
        };
        let r1024 = render_raster(&hyd1024, RasterLayer::Terrain);
        assert_eq!(r1024.scale, 2);
        assert_eq!(r1024.width, 512);
        assert_eq!(r1024.height, 512);
        assert_eq!(r1024.rgba.len(), 512 * 512 * 4);
        // River pixel at (201, 100) must survive 2x2 pooling at (100, 50) as blue channel dominant
        let px = ((50 * 512 + 100) * 4) as usize;
        assert!(r1024.rgba[px + 2] > r1024.rgba[px], "river pixel should be preserved under 2x2 mip pooling");
    }
}
