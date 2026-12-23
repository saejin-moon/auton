//! overview rasterization, culture stipple raster, 256x256 xyz tiles,
//! and packed 24-byte le binary agent streaming

use crate::TranslateError;
use crate::cluster::{ATLAS_PALETTE, cluster_color};
use crate::types::{AgentYearRecord, HydratedYear};
use serde::{Deserialize, Serialize};

pub const XYZ_TILE_PX: u32 = 256;
pub const MAX_OVERVIEW_DIM: u32 = 512;
pub const MAX_XYZ_ZOOM: u8 = 8;
pub const AGENTS_BIN_RECORD_BYTES: usize = 24;
pub const MAX_AGENTS_BIN_RECORDS: usize = 64_000;

const BAYER_4X4: [[u8; 4]; 4] = [
    [0, 8, 2, 10],
    [12, 4, 14, 6],
    [3, 11, 1, 9],
    [15, 7, 13, 5],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum RasterLayer {
    Terrain = 0,
    Biomes = 1,
    Flora = 2,
    Temperature = 3,
    Structures = 4,
    Scent = 5,
    Pathogens = 6,
    Compaction = 7,
    Marks = 8,
    EmPulses = 9,
    Culture = 10,
}

impl RasterLayer {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "terrain" => Some(Self::Terrain),
            "biomes" => Some(Self::Biomes),
            "flora" => Some(Self::Flora),
            "temperature" => Some(Self::Temperature),
            "structures" => Some(Self::Structures),
            "scent" => Some(Self::Scent),
            "pathogens" => Some(Self::Pathogens),
            "compaction" => Some(Self::Compaction),
            "marks" => Some(Self::Marks),
            "em_pulses" | "em-pulses" | "empulses" => Some(Self::EmPulses),
            "culture" => Some(Self::Culture),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Terrain => "terrain",
            Self::Biomes => "biomes",
            Self::Flora => "flora",
            Self::Temperature => "temperature",
            Self::Structures => "structures",
            Self::Scent => "scent",
            Self::Pathogens => "pathogens",
            Self::Compaction => "compaction",
            Self::Marks => "marks",
            Self::EmPulses => "em_pulses",
            Self::Culture => "culture",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RasterOutput {
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub rgba: Vec<u8>,
}

pub const DEFAULT_TILE_METERS: f32 = 4.0;

fn normalize_tile_meters(tile_meters: f32) -> f32 {
    if tile_meters.is_finite() && tile_meters > 0.0 {
        tile_meters
    } else {
        DEFAULT_TILE_METERS
    }
}

fn sample_culture_pixel(year_state: &HydratedYear, wx: f32, wy: f32, ox: u32, oy: u32) -> [u8; 4] {
    let mut hits: Vec<[u8; 3]> = Vec::new();
    for c in &year_state.communities {
        if hits.len() >= 2 {
            break;
        }
        let dx = wx - c.centroid.0;
        let dy = wy - c.centroid.1;
        let r = 8.0 + (c.members.len() as f32).sqrt() * 2.5;
        if dx * dx + dy * dy <= r * r {
            hits.push(cluster_color(&c.id).0);
        }
    }

    match hits.len() {
        0 => [18, 22, 28, 255],
        1 => {
            let bayer = BAYER_4X4[(oy & 3) as usize][(ox & 3) as usize];
            let col = hits[0];
            if bayer < 10 {
                [col[0], col[1], col[2], 255]
            } else {
                [col[0] / 3, col[1] / 3, col[2] / 3, 255]
            }
        }
        _ => {
            let stripe = ((ox + oy) / 2) & 1;
            let col = hits[stripe as usize];
            [col[0], col[1], col[2], 255]
        }
    }
}

pub fn render_raster(year_state: &HydratedYear, layer: RasterLayer) -> RasterOutput {
    render_raster_with_tile_meters(year_state, layer, DEFAULT_TILE_METERS)
}

pub fn render_raster_with_tile_meters(
    year_state: &HydratedYear,
    layer: RasterLayer,
    tile_meters: f32,
) -> RasterOutput {
    if layer == RasterLayer::Culture {
        return render_culture_raster(year_state);
    }

    let full_w = u32::from(year_state.width.max(1));
    let full_h = u32::from(year_state.height.max(1));
    let max_dim = full_w.max(full_h);
    let scale = max_dim.div_ceil(MAX_OVERVIEW_DIM).max(1);
    let out_w = full_w.div_ceil(scale).max(1);
    let out_h = full_h.div_ceil(scale).max(1);
    let tm = normalize_tile_meters(tile_meters);

    let mut rgba = vec![0u8; (out_w * out_h * 4) as usize];

    for oy in 0..out_h {
        let wy = (oy * scale).min(full_h - 1);
        for ox in 0..out_w {
            let wx = (ox * scale).min(full_w - 1);
            let px = sample_layer_pixel(year_state, layer, wx, wy, full_w, full_h);
            let off = ((oy * out_w + ox) * 4) as usize;
            rgba[off..off + 4].copy_from_slice(&px);
        }
    }

    // stamp living assemblies onto structures / em_pulses layers using tile coords
    if matches!(layer, RasterLayer::Structures | RasterLayer::EmPulses) {
        for asm in &year_state.assemblies {
            let xm = if asm.x_m.is_finite() { asm.x_m.max(0.0) } else { 0.0 };
            let ym = if asm.y_m.is_finite() { asm.y_m.max(0.0) } else { 0.0 };
            let tx = (xm / tm) as u32;
            let ty = (ym / tm) as u32;
            let ox = (tx / scale).min(out_w - 1);
            let oy = (ty / scale).min(out_h - 1);
            let off = ((oy * out_w + ox) * 4) as usize;
            rgba[off] = 240;
            rgba[off + 1] = 200;
            rgba[off + 2] = 90;
            rgba[off + 3] = 255;
        }
    }

    RasterOutput {
        width: out_w,
        height: out_h,
        scale,
        rgba,
    }
}

pub fn render_culture_raster(year_state: &HydratedYear) -> RasterOutput {
    let full_w = u32::from(year_state.width.max(1));
    let full_h = u32::from(year_state.height.max(1));
    let max_dim = full_w.max(full_h);
    let scale = max_dim.div_ceil(MAX_OVERVIEW_DIM).max(1);
    let out_w = full_w.div_ceil(scale).max(1);
    let out_h = full_h.div_ceil(scale).max(1);

    let mut rgba = vec![0u8; (out_w * out_h * 4) as usize];

    for oy in 0..out_h {
        let wy = (oy * scale) as f32;
        for ox in 0..out_w {
            let wx = (ox * scale) as f32;
            let px = sample_culture_pixel(year_state, wx, wy, ox, oy);
            let off = ((oy * out_w + ox) * 4) as usize;
            rgba[off..off + 4].copy_from_slice(&px);
        }
    }

    RasterOutput {
        width: out_w,
        height: out_h,
        scale,
        rgba,
    }
}

pub fn render_xyz_tile(
    year_state: &HydratedYear,
    layer: RasterLayer,
    z: u8,
    tx: u32,
    ty: u32,
) -> Result<RasterOutput, TranslateError> {
    render_xyz_tile_with_tile_meters(year_state, layer, z, tx, ty, DEFAULT_TILE_METERS)
}

pub fn render_xyz_tile_with_tile_meters(
    year_state: &HydratedYear,
    layer: RasterLayer,
    z: u8,
    tx: u32,
    ty: u32,
    tile_meters: f32,
) -> Result<RasterOutput, TranslateError> {
    if z > MAX_XYZ_ZOOM {
        return Err(TranslateError::TileOutOfBounds { z, tx, ty });
    }
    let dim = 1u32 << z;
    if tx >= dim || ty >= dim {
        return Err(TranslateError::TileOutOfBounds { z, tx, ty });
    }

    let full_w = u32::from(year_state.width.max(1));
    let full_h = u32::from(year_state.height.max(1));
    let total_px = dim as u64 * XYZ_TILE_PX as u64;
    let mut rgba = vec![0u8; (XYZ_TILE_PX * XYZ_TILE_PX * 4) as usize];

    for py in 0..XYZ_TILE_PX {
        let gy = ty as u64 * XYZ_TILE_PX as u64 + py as u64;
        let wy_f = (gy as f32 * full_h as f32) / total_px as f32;
        let wy = ((gy * full_h as u64) / total_px) as u32;
        let wy = wy.min(full_h - 1);
        for px in 0..XYZ_TILE_PX {
            let gx = tx as u64 * XYZ_TILE_PX as u64 + px as u64;
            let wx_f = (gx as f32 * full_w as f32) / total_px as f32;
            let wx = ((gx * full_w as u64) / total_px) as u32;
            let wx = wx.min(full_w - 1);
            let col = if layer == RasterLayer::Culture {
                sample_culture_pixel(year_state, wx_f, wy_f, px, py)
            } else {
                sample_layer_pixel(year_state, layer, wx, wy, full_w, full_h)
            };
            let off = ((py * XYZ_TILE_PX + px) * 4) as usize;
            rgba[off..off + 4].copy_from_slice(&col);
        }
    }

    if matches!(layer, RasterLayer::Structures | RasterLayer::EmPulses) {
        let tm = normalize_tile_meters(tile_meters);
        let x0 = tx as u64 * XYZ_TILE_PX as u64;
        let y0 = ty as u64 * XYZ_TILE_PX as u64;
        for asm in &year_state.assemblies {
            let wx = (asm.x_m / tm).max(0.0);
            let wy = (asm.y_m / tm).max(0.0);
            let gx = (wx * total_px as f32 / full_w as f32) as u64;
            let gy = (wy * total_px as f32 / full_h as f32) as u64;
            if gx >= x0 && gx < x0 + XYZ_TILE_PX as u64 && gy >= y0 && gy < y0 + XYZ_TILE_PX as u64 {
                let px = (gx - x0) as u32;
                let py = (gy - y0) as u32;
                let off = ((py * XYZ_TILE_PX + px) * 4) as usize;
                rgba[off] = 240;
                rgba[off + 1] = 200;
                rgba[off + 2] = 90;
                rgba[off + 3] = 255;
            }
        }
    }

    Ok(RasterOutput {
        width: XYZ_TILE_PX,
        height: XYZ_TILE_PX,
        scale: dim,
        rgba,
    })
}

fn sample_layer_pixel(
    year_state: &HydratedYear,
    layer: RasterLayer,
    x: u32,
    y: u32,
    _w: u32,
    _h: u32,
) -> [u8; 4] {
    if let Some(tg) = &year_state.tile_grid {
        let sx = (x / tg.scale.max(1)).min(tg.width.saturating_sub(1));
        let sy = (y / tg.scale.max(1)).min(tg.height.saturating_sub(1));
        if let Some(s) = tg.samples.get((sy * tg.width + sx) as usize) {
            return match layer {
                RasterLayer::Terrain => {
                    if s.elev_m <= 0.0 || s.water_m > 0.35 {
                        let d = ((-s.elev_m).max(s.water_m) / 40.0).clamp(0.0, 1.0);
                        [(24.0 * (1.0 - d)) as u8, (64.0 + 40.0 * (1.0 - d)) as u8, (130.0 + 60.0 * (1.0 - d)) as u8, 255]
                    } else {
                        let e = (s.elev_m / 180.0).clamp(0.0, 1.0);
                        [(68.0 + e * 130.0) as u8, (112.0 + e * 76.0) as u8, (62.0 + e * 96.0) as u8, 255]
                    }
                }
                RasterLayer::Biomes => match s.biome_id {
                    0 => [26, 68, 128, 255],  // ocean
                    1 => [52, 118, 96, 255],  // wetland
                    2 => [124, 158, 72, 255], // grassland
                    3 => [38, 102, 52, 255],  // dense canopy
                    4 => [194, 166, 104, 255],// arid barrens
                    5 => [64, 106, 86, 255],  // taiga
                    6 => [138, 130, 120, 255],// montane
                    _ => [186, 194, 200, 255],// tundra
                },
                RasterLayer::Flora => {
                    let f = (s.flora_kcal / 4_000.0).clamp(0.0, 1.0);
                    [(26.0 + f * 22.0) as u8, (42.0 + f * 176.0) as u8, (32.0 + f * 26.0) as u8, 255]
                }
                RasterLayer::Temperature => {
                    let t = ((s.temp_c + 10.0) / 50.0).clamp(0.0, 1.0);
                    [(45.0 + t * 205.0) as u8, (90.0 + (0.5 - (t - 0.5).abs()) * 110.0) as u8, (220.0 - t * 185.0) as u8, 255]
                }
                RasterLayer::Structures => [28, 30, 36, 255],
                RasterLayer::Scent => {
                    let sc = s.scent.clamp(0.0, 1.0);
                    [(32.0 + sc * 150.0) as u8, (36.0 + sc * 90.0) as u8, (64.0 + sc * 180.0) as u8, 255]
                }
                RasterLayer::Pathogens => {
                    let p = s.pathogen.clamp(0.0, 1.0);
                    [(38.0 + p * 210.0) as u8, (26.0 + p * 38.0) as u8, (40.0 + p * 52.0) as u8, 255]
                }
                RasterLayer::Compaction => {
                    let c = s.compaction.clamp(0.0, 1.0);
                    [(68.0 + c * 110.0) as u8, (62.0 + c * 96.0) as u8, (54.0 + c * 74.0) as u8, 255]
                }
                RasterLayer::Marks => {
                    if s.has_mark { [230, 198, 96, 255] } else { [24, 28, 34, 255] }
                }
                RasterLayer::EmPulses => [18, 24, 48, 255],
                RasterLayer::Culture => [22, 26, 32, 255],
            };
        }
    }
    match layer {
        RasterLayer::Structures => [28, 30, 36, 255],
        RasterLayer::Marks => [24, 28, 34, 255],
        RasterLayer::EmPulses => [18, 24, 48, 255],
        _ => [22, 26, 32, 255],
    }
}

/// packed 24-byte le records, stride-capped to `max_records`
pub fn encode_agents_bin(
    agents: &[AgentYearRecord],
    bbox: Option<(f32, f32, f32, f32)>,
    max_records: usize,
) -> Vec<u8> {
    let cap = max_records.min(MAX_AGENTS_BIN_RECORDS);
    if cap == 0 || agents.is_empty() {
        return Vec::new();
    }

    let in_bbox = |a: &AgentYearRecord| -> bool {
        match bbox {
            None => true,
            Some((x0, y0, x1, y1)) => {
                let ax = f32::from(a.x);
                let ay = f32::from(a.y);
                ax >= x0 && ax <= x1 && ay >= y0 && ay <= y1
            }
        }
    };

    let matching_count = agents.iter().filter(|a| in_bbox(a)).count();
    if matching_count == 0 {
        return Vec::new();
    }

    let out_len = matching_count.min(cap);
    let mut buf = Vec::with_capacity(out_len * AGENTS_BIN_RECORD_BYTES);

    let mut seen = 0usize;
    let mut written = 0usize;
    for a in agents {
        if !in_bbox(a) {
            continue;
        }
        let take = if matching_count <= cap {
            true
        } else {
            // uniform subsampling: emits `cap` evenly spaced records when `matching_count > cap`
            let target_idx = (written as u128 * matching_count as u128 / cap as u128) as usize;
            seen == target_idx
        };
        seen += 1;
        if !take {
            continue;
        }
        if written >= cap {
            break;
        }
        let color_idx: u8 = match a.community_ids.first() {
            Some(cid) => {
                let rgb = cluster_color(cid).0;
                ATLAS_PALETTE
                    .iter()
                    .position(|(p, _)| *p == rgb)
                    .map(|i| i as u8)
                    .unwrap_or(255)
            }
            None => 255,
        };

        buf.extend_from_slice(&a.id.to_le_bytes());
        buf.extend_from_slice(&a.x.to_le_bytes());
        buf.extend_from_slice(&a.y.to_le_bytes());
        buf.extend_from_slice(&a.homeothermy.to_le_bytes());
        buf.extend_from_slice(&a.body_mass_kg.to_le_bytes());
        buf.push((a.loco_mode as u8).min(2));
        buf.push(color_idx);
        buf.extend_from_slice(&0u16.to_le_bytes());
        written += 1;
    }

    buf
}
