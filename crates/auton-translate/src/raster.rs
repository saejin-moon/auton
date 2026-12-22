//! Overview rasterization, culture stipple raster, 256x256 XYZ tiles,
//! and packed 24-byte LE binary agent streaming.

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

pub fn render_raster(year_state: &HydratedYear, layer: RasterLayer) -> RasterOutput {
    if layer == RasterLayer::Culture {
        return render_culture_raster(year_state);
    }

    let full_w = u32::from(year_state.width.max(1));
    let full_h = u32::from(year_state.height.max(1));
    let max_dim = full_w.max(full_h);
    let scale = max_dim.div_ceil(MAX_OVERVIEW_DIM).max(1);
    let out_w = full_w.div_ceil(scale).max(1);
    let out_h = full_h.div_ceil(scale).max(1);

    let mut rgba = vec![0u8; (out_w * out_h * 4) as usize];

    for oy in 0..out_h {
        let wy = (oy * scale).min(full_h - 1);
        for ox in 0..out_w {
            let wx = (ox * scale).min(full_w - 1);
            let px = sample_layer_pixel(layer, wx, wy, full_w, full_h, year_state.year);
            let off = ((oy * out_w + ox) * 4) as usize;
            rgba[off..off + 4].copy_from_slice(&px);
        }
    }

    // Stamp living assemblies gently onto Structures / EmPulses layers
    if matches!(layer, RasterLayer::Structures | RasterLayer::EmPulses) {
        for asm in &year_state.assemblies {
            let ox = ((asm.x_m.max(0.0) as u32) / scale).min(out_w - 1);
            let oy = ((asm.y_m.max(0.0) as u32) / scale).min(out_h - 1);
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

            let off = ((oy * out_w + ox) * 4) as usize;
            match hits.len() {
                0 => {
                    rgba[off..off + 4].copy_from_slice(&[18, 22, 28, 255]);
                }
                1 => {
                    let bayer = BAYER_4X4[(oy & 3) as usize][(ox & 3) as usize];
                    let col = hits[0];
                    if bayer < 10 {
                        rgba[off] = col[0];
                        rgba[off + 1] = col[1];
                        rgba[off + 2] = col[2];
                        rgba[off + 3] = 255;
                    } else {
                        rgba[off] = col[0] / 3;
                        rgba[off + 1] = col[1] / 3;
                        rgba[off + 2] = col[2] / 3;
                        rgba[off + 3] = 255;
                    }
                }
                _ => {
                    let stripe = ((ox + oy) / 2) & 1;
                    let col = hits[stripe as usize];
                    rgba[off] = col[0];
                    rgba[off + 1] = col[1];
                    rgba[off + 2] = col[2];
                    rgba[off + 3] = 255;
                }
            }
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
    if z > MAX_XYZ_ZOOM {
        return Err(TranslateError::TileOutOfBounds { z, tx, ty });
    }
    let dim = 1u32 << z;
    if tx >= dim || ty >= dim {
        return Err(TranslateError::TileOutOfBounds { z, tx, ty });
    }

    let full_w = u32::from(year_state.width.max(1));
    let full_h = u32::from(year_state.height.max(1));
    let mut rgba = vec![0u8; (XYZ_TILE_PX * XYZ_TILE_PX * 4) as usize];

    for py in 0..XYZ_TILE_PX {
        let wy = (((ty as u64 * XYZ_TILE_PX as u64 + py as u64) * full_h as u64)
            / (dim as u64 * XYZ_TILE_PX as u64)) as u32;
        let wy = wy.min(full_h - 1);
        for px in 0..XYZ_TILE_PX {
            let wx = (((tx as u64 * XYZ_TILE_PX as u64 + px as u64) * full_w as u64)
                / (dim as u64 * XYZ_TILE_PX as u64)) as u32;
            let wx = wx.min(full_w - 1);
            let col = sample_layer_pixel(layer, wx, wy, full_w, full_h, year_state.year);
            let off = ((py * XYZ_TILE_PX + px) * 4) as usize;
            rgba[off..off + 4].copy_from_slice(&col);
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
    layer: RasterLayer,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    year: u32,
) -> [u8; 4] {
    let nx = x as f32 / w.max(1) as f32;
    let ny = y as f32 / h.max(1) as f32;
    match layer {
        RasterLayer::Terrain => {
            let elev = ((nx * 6.0).sin() * 0.5 + 0.5) * 0.6 + ((ny * 5.0).cos() * 0.5 + 0.5) * 0.4;
            let g = (60.0 + elev * 140.0) as u8;
            let b = (50.0 + (1.0 - elev) * 120.0) as u8;
            [(40.0 + elev * 110.0) as u8, g, b, 255]
        }
        RasterLayer::Biomes => [
            (40.0 + ny * 120.0) as u8,
            (90.0 + (1.0 - ny) * 110.0) as u8,
            (60.0 + nx * 80.0) as u8,
            255,
        ],
        RasterLayer::Flora => [32, (60.0 + ((nx + ny) * 8.0).sin().abs() * 140.0) as u8, 48, 255],
        RasterLayer::Temperature => {
            let t = (1.0 - ny).clamp(0.0, 1.0);
            [(60.0 + t * 185.0) as u8, 90, (220.0 - t * 160.0) as u8, 255]
        }
        RasterLayer::Structures => [28, 30, 36, 255],
        RasterLayer::Scent => [45, (40.0 + ((year + x + y) % 80) as f32) as u8, 90, 255],
        RasterLayer::Pathogens => [50, 28, 42, 255],
        RasterLayer::Compaction => [80, 72, 60, 255],
        RasterLayer::Marks => [24, 28, 34, 255],
        RasterLayer::EmPulses => [18, 24, 48, 255],
        RasterLayer::Culture => [22, 26, 32, 255],
    }
}

/// Encode agents into packed 24-byte little-endian records, stride-capped to `max_records`.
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
            // Exact uniform subsampling: emits `cap` evenly spaced records when `matching_count > cap`.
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
