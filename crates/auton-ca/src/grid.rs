use crate::geometry::PhysicalMark;
use auton_core::Tick;
use auton_core::math::{clamp_finite, sanitize_f32};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

pub const CHUNK_DIM: usize = 32;
pub const CHUNK_TILES: usize = CHUNK_DIM * CHUNK_DIM;
pub const MAX_CHUNK_MARKS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridError {
    InvalidDimensions { width: u16, height: u16 },
    TileOutOfBounds { x: u16, y: u16 },
    ChunkOutOfBounds { coord: ChunkCoord },
    InvalidState(&'static str),
}

impl fmt::Display for GridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions { width, height } => {
                write!(
                    f,
                    "invalid grid dimensions ({width}x{height}): must be non-zero multiples of {CHUNK_DIM}"
                )
            }
            Self::TileOutOfBounds { x, y } => {
                write!(f, "tile ({x}, {y}) is out of bounds")
            }
            Self::ChunkOutOfBounds { coord } => {
                write!(f, "chunk ({}, {}) is out of bounds", coord.cx, coord.cy)
            }
            Self::InvalidState(msg) => write!(f, "invalid grid state: {msg}"),
        }
    }
}

impl std::error::Error for GridError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct TilePos {
    pub x: u16,
    pub y: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct ChunkCoord {
    pub cx: u16,
    pub cy: u16,
}

impl ChunkCoord {
    pub fn from_tile(pos: TilePos) -> Self {
        Self {
            cx: pos.x / (CHUNK_DIM as u16),
            cy: pos.y / (CHUNK_DIM as u16),
        }
    }

    pub fn checkerboard_color(self) -> u8 {
        ((self.cx ^ self.cy) & 1) as u8
    }
}

/// encode non-negative finite f32 as ieee-754 f16 bits
fn f32_to_f16_bits(val: f32) -> u16 {
    let v = clamp_finite(val, 0.0, 65_504.0);
    if v == 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let mant = bits & 0x007F_FFFF;
    if exp <= 0 {
        // subnormal half-precision
        if exp < -10 {
            return 0;
        }
        let m = (mant | 0x0080_0000) >> (1 - exp + 13);
        (m as u16) & 0x03FF
    } else if exp >= 31 {
        // clamp to max finite f16 (65504.0)
        0x7BFF
    } else {
        ((exp as u16) << 10) | ((mant >> 13) as u16)
    }
}

/// decode f16 bits to a finite non-negative f32
fn f16_bits_to_f32(bits: u16) -> f32 {
    let sign = bits & 0x8000;
    if sign != 0 {
        return 0.0;
    }
    let exp = (bits >> 10) & 0x1F;
    let mant = bits & 0x03FF;
    if exp == 0 {
        if mant == 0 {
            0.0
        } else {
            // subnormal: mant * 2^-24
            (mant as f32) * (1.0 / 16_777_216.0)
        }
    } else if exp == 0x1F {
        // sanitize inf/nan to 0.0
        0.0
    } else {
        let f_exp = ((exp as i32) - 15 + 127) as u32;
        let f_mant = (mant as u32) << 13;
        let v = f32::from_bits((f_exp << 23) | f_mant);
        if v.is_finite() && v >= 0.0 { v } else { 0.0 }
    }
}

fn pack_strata5(layers: [u8; 8]) -> [u8; 5] {
    let mut bits = 0u64;
    for (i, &id) in layers.iter().enumerate() {
        bits |= ((id & 0x1F) as u64) << (i * 5);
    }
    [
        bits as u8,
        (bits >> 8) as u8,
        (bits >> 16) as u8,
        (bits >> 24) as u8,
        (bits >> 32) as u8,
    ]
}

fn unpack_strata5(bytes: [u8; 5]) -> [u8; 8] {
    let bits = (bytes[0] as u64)
        | ((bytes[1] as u64) << 8)
        | ((bytes[2] as u64) << 16)
        | ((bytes[3] as u64) << 24)
        | ((bytes[4] as u64) << 32);
    let mut out = [0u8; 8];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = ((bits >> (i * 5)) & 0x1F) as u8;
    }
    out
}

/// 20-byte packed geological & climate base column (strata5 = 8 x 5-bit mineral ids)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BaseTileStrata {
    pub elev_q: u32,
    pub river_f16: u16,
    pub temp_q: i16,
    pub meta_u16: u16,
    pub precip_q: u8,
    pub moist_q: u8,
    pub soil_q: u8,
    pub strata5: [u8; 5],
}

const _: () = assert!(core::mem::size_of::<BaseTileStrata>() == 20);

impl BaseTileStrata {
    #[allow(clippy::too_many_arguments)]
    pub fn pack(
        elevation_m: f32,
        river_discharge: f32,
        precipitation: f32,
        temperature_mean_c: f32,
        surface_moisture: f32,
        soil_npk: f32,
        lithology_id: u8,
        biome_id: u8,
        basin_id: u8,
        strata_layers: [u8; 8],
    ) -> Self {
        let elev_bits = clamp_finite(elevation_m, -12_000.0, 12_000.0).to_bits();
        let river_f16 = f32_to_f16_bits(river_discharge);
        let temp_q = (clamp_finite(temperature_mean_c, -300.0, 300.0) * 100.0).round() as i16;
        let meta_u16 = ((lithology_id & 0x1F) as u16)
            | (((biome_id & 0x1F) as u16) << 5)
            | (((basin_id & 0x3F) as u16) << 10);
        let precip_q = (clamp_finite(precipitation, 0.0, 1.0) * 255.0).round() as u8;
        let moist_q = (clamp_finite(surface_moisture, 0.0, 1.0) * 255.0).round() as u8;
        let soil_q = (clamp_finite(soil_npk, 0.0, 1.0) * 255.0).round() as u8;
        let strata5 = pack_strata5(strata_layers);
        Self {
            elev_q: elev_bits,
            river_f16,
            temp_q,
            meta_u16,
            precip_q,
            moist_q,
            soil_q,
            strata5,
        }
    }

    pub fn elevation_m(self) -> f32 {
        sanitize_f32(f32::from_bits(self.elev_q), 0.0)
    }

    pub fn set_elevation_m(&mut self, v: f32) {
        self.elev_q = clamp_finite(v, -12_000.0, 12_000.0).to_bits();
    }

    pub fn river_discharge(self) -> f32 {
        f16_bits_to_f32(self.river_f16)
    }

    pub fn set_river_discharge(&mut self, v: f32) {
        self.river_f16 = f32_to_f16_bits(v);
    }

    pub fn temperature_mean_c(self) -> f32 {
        (self.temp_q as f32) * 0.01
    }

    pub fn set_temperature_mean_c(&mut self, v: f32) {
        self.temp_q = (clamp_finite(v, -300.0, 300.0) * 100.0).round() as i16;
    }

    pub fn precipitation(self) -> f32 {
        (self.precip_q as f32) / 255.0
    }

    pub fn surface_moisture(self) -> f32 {
        (self.moist_q as f32) / 255.0
    }

    pub fn set_surface_moisture(&mut self, v: f32) {
        self.moist_q = (clamp_finite(v, 0.0, 1.0) * 255.0).round() as u8;
    }

    pub fn soil_npk(self) -> f32 {
        (self.soil_q as f32) / 255.0
    }

    pub fn set_soil_npk(&mut self, v: f32) {
        self.soil_q = (clamp_finite(v, 0.0, 1.0) * 255.0).round() as u8;
    }

    pub fn lithology_id(self) -> u8 {
        (self.meta_u16 & 0x1F) as u8
    }

    pub fn biome_id(self) -> u8 {
        ((self.meta_u16 >> 5) & 0x1F) as u8
    }

    pub fn basin_id(self) -> u8 {
        ((self.meta_u16 >> 10) & 0x3F) as u8
    }

    pub fn strata_layers(self) -> [u8; 8] {
        unpack_strata5(self.strata5)
    }

    pub fn strata_layer(self, depth: usize) -> u8 {
        if depth < 8 {
            unpack_strata5(self.strata5)[depth]
        } else {
            0
        }
    }

    pub fn set_strata_layers(&mut self, layers: [u8; 8]) {
        self.strata5 = pack_strata5(layers);
    }
}

mod arr1024_base {
    use super::BaseTileStrata;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(
        v: &[BaseTileStrata; 1024],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        v.as_slice().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Box<[BaseTileStrata; 1024]>, D::Error> {
        let vec = Vec::<BaseTileStrata>::deserialize(d)?;
        if vec.len() != 1024 {
            return Err(serde::de::Error::custom("expected 1024 BaseTileStrata"));
        }
        let mut out = Box::new([BaseTileStrata::default(); 1024]);
        out.copy_from_slice(&vec);
        Ok(out)
    }
}

mod arr1024 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &[f32; 1024], s: S) -> Result<S::Ok, S::Error> {
        v.as_slice().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[f32; 1024], D::Error> {
        let vec = Vec::<f32>::deserialize(d)?;
        if vec.len() != 1024 {
            return Err(serde::de::Error::custom("expected 1024 f32"));
        }
        let mut out = [0.0_f32; 1024];
        out.copy_from_slice(&vec);
        Ok(out)
    }
}

mod arr1024_u64 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &[u64; 1024], s: S) -> Result<S::Ok, S::Error> {
        v.as_slice().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u64; 1024], D::Error> {
        let vec = Vec::<u64>::deserialize(d)?;
        if vec.len() != 1024 {
            return Err(serde::de::Error::custom("expected 1024 u64"));
        }
        let mut out = [0u64; 1024];
        out.copy_from_slice(&vec);
        Ok(out)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StaticChunk {
    Uniform(BaseTileStrata),
    Dense(#[serde(with = "arr1024_base")] Box<[BaseTileStrata; CHUNK_TILES]>),
}

impl StaticChunk {
    pub fn tile(&self, li: usize) -> BaseTileStrata {
        match self {
            Self::Uniform(t) => *t,
            Self::Dense(arr) => arr[li],
        }
    }

    pub fn from_tiles(arr: [BaseTileStrata; CHUNK_TILES]) -> Self {
        let first = arr[0];
        if arr.iter().all(|&t| t == first) {
            Self::Uniform(first)
        } else {
            Self::Dense(Box::new(arr))
        }
    }
}

/// chunk-tiled base terrain collapsing uniform chunks to one entry
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaticBaseGrid {
    pub chunks_x: u16,
    pub chunks_y: u16,
    pub chunks: Vec<StaticChunk>,
}

impl StaticBaseGrid {
    pub fn new(chunks_x: u16, chunks_y: u16) -> Self {
        let count = (chunks_x as usize) * (chunks_y as usize);
        Self {
            chunks_x,
            chunks_y,
            chunks: vec![StaticChunk::Uniform(BaseTileStrata::default()); count],
        }
    }

    pub fn chunk(&self, cx: usize, cy: usize) -> &StaticChunk {
        let idx = cy * (self.chunks_x as usize) + cx;
        &self.chunks[idx]
    }

    pub fn get(&self, x: usize, y: usize) -> BaseTileStrata {
        let cx = x / CHUNK_DIM;
        let cy = y / CHUNK_DIM;
        let lx = x % CHUNK_DIM;
        let ly = y % CHUNK_DIM;
        self.chunk(cx, cy).tile(ly * CHUNK_DIM + lx)
    }

    pub fn try_get(&self, x: usize, y: usize) -> Result<BaseTileStrata, GridError> {
        let w = (self.chunks_x as usize) * CHUNK_DIM;
        let h = (self.chunks_y as usize) * CHUNK_DIM;
        if x >= w || y >= h {
            return Err(GridError::TileOutOfBounds {
                x: x.min(u16::MAX as usize) as u16,
                y: y.min(u16::MAX as usize) as u16,
            });
        }
        let cx = x / CHUNK_DIM;
        let cy = y / CHUNK_DIM;
        let lx = x % CHUNK_DIM;
        let ly = y % CHUNK_DIM;
        let idx = cy * (self.chunks_x as usize) + cx;
        self.chunks
            .get(idx)
            .map(|c| c.tile(ly * CHUNK_DIM + lx))
            .ok_or(GridError::ChunkOutOfBounds {
                coord: ChunkCoord {
                    cx: cx as u16,
                    cy: cy as u16,
                },
            })
    }

    pub fn update_tile<F: FnOnce(&mut BaseTileStrata)>(&mut self, x: usize, y: usize, f: F) {
        let w = (self.chunks_x as usize) * CHUNK_DIM;
        let h = (self.chunks_y as usize) * CHUNK_DIM;
        if x >= w || y >= h {
            return;
        }
        let cx = x / CHUNK_DIM;
        let cy = y / CHUNK_DIM;
        let lx = x % CHUNK_DIM;
        let ly = y % CHUNK_DIM;
        let li = ly * CHUNK_DIM + lx;
        let idx = cy * (self.chunks_x as usize) + cx;
        if let Some(chunk) = self.chunks.get_mut(idx) {
            match chunk {
                StaticChunk::Uniform(t) => {
                    let mut updated = *t;
                    f(&mut updated);
                    if updated != *t {
                        let mut arr = Box::new([*t; CHUNK_TILES]);
                        arr[li] = updated;
                        *chunk = StaticChunk::Dense(arr);
                    }
                }
                StaticChunk::Dense(arr) => {
                    f(&mut arr[li]);
                }
            }
        }
    }

    pub fn set_chunk(&mut self, cx: usize, cy: usize, arr: [BaseTileStrata; CHUNK_TILES]) {
        if cx >= self.chunks_x as usize || cy >= self.chunks_y as usize {
            return;
        }
        let idx = cy * (self.chunks_x as usize) + cx;
        if let Some(slot) = self.chunks.get_mut(idx) {
            *slot = StaticChunk::from_tiles(arr);
        }
    }

    pub fn fill_all<F: FnMut(&mut BaseTileStrata)>(&mut self, mut f: F) {
        for chunk in &mut self.chunks {
            match chunk {
                StaticChunk::Uniform(t) => f(t),
                StaticChunk::Dense(arr) => {
                    for t in arr.iter_mut() {
                        f(t);
                    }
                }
            }
        }
    }

    pub fn dense_chunk_count(&self) -> usize {
        self.chunks
            .iter()
            .filter(|c| matches!(c, StaticChunk::Dense(_)))
            .count()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct DynamicTileState {
    pub water_depth_m: f32,
    pub temperature_c: f32,
    pub air_flow: f32,
    pub roof_occlusion: f32,
    pub solid_wall_height: f32,
    pub pathogen_load: f32,
    pub detritus_mass: f32,
    pub flora_kcal: f32,
    pub elevation_delta_m: f32,
    pub surface_roughness: f32,
    pub compaction: f32,
    pub moisture_delta: f32,
    pub scent_bits: u64,
    pub scent_intensity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkWaterFlux {
    pub src_chunk: ChunkCoord,
    pub dest_chunk: ChunkCoord,
    pub dest_lx: u8,
    pub dest_ly: u8,
    pub water_bits: u32,
    pub path_bits: u32,
    pub temp_bits: u32,
    pub moist_bits: u32,
}

/// 32-byte aligned soa hot physics planes (32 kib contiguous)
#[repr(align(32))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotTilePlanes {
    #[serde(with = "arr1024")]
    pub water_depth_m: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub temperature_c: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub flora_kcal: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub pathogen_load: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub detritus_mass: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub moisture_delta: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub surface_roughness: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub compaction: [f32; CHUNK_TILES],
}

const _: () = assert!(core::mem::align_of::<HotTilePlanes>() == 32);
const _: () = assert!(core::mem::size_of::<HotTilePlanes>() == 32_768);

impl Default for HotTilePlanes {
    fn default() -> Self {
        Self {
            water_depth_m: [0.0; CHUNK_TILES],
            temperature_c: [0.0; CHUNK_TILES],
            flora_kcal: [0.0; CHUNK_TILES],
            pathogen_load: [0.0; CHUNK_TILES],
            detritus_mass: [0.0; CHUNK_TILES],
            moisture_delta: [0.0; CHUNK_TILES],
            surface_roughness: [0.0; CHUNK_TILES],
            compaction: [0.0; CHUNK_TILES],
        }
    }
}

/// lazily allocated cold planes (0 b until excavation/walls/wind/scent)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColdTilePlanes {
    #[serde(with = "arr1024")]
    pub elevation_delta_m: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub solid_wall_height: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub roof_occlusion: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub air_flow: [f32; CHUNK_TILES],
    #[serde(with = "arr1024")]
    pub scent_intensity: [f32; CHUNK_TILES],
    #[serde(with = "arr1024_u64")]
    pub scent_bits: [u64; CHUNK_TILES],
}

impl Default for ColdTilePlanes {
    fn default() -> Self {
        Self {
            elevation_delta_m: [0.0; CHUNK_TILES],
            solid_wall_height: [0.0; CHUNK_TILES],
            roof_occlusion: [0.0; CHUNK_TILES],
            air_flow: [0.0; CHUNK_TILES],
            scent_intensity: [0.0; CHUNK_TILES],
            scent_bits: [0; CHUNK_TILES],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveChunk {
    pub coord: ChunkCoord,
    pub dirty_ticks_remaining: u16,
    pub daily_steady: bool,
    pub hot: Box<HotTilePlanes>,
    pub cold: Option<Box<ColdTilePlanes>>,
}

impl ActiveChunk {
    pub fn new(coord: ChunkCoord) -> Self {
        Self {
            coord,
            dirty_ticks_remaining: 0,
            daily_steady: false,
            hot: Box::new(HotTilePlanes::default()),
            cold: None,
        }
    }

    pub fn idx(lx: usize, ly: usize) -> usize {
        ly * CHUNK_DIM + lx
    }

    pub fn cold_mut(&mut self) -> &mut ColdTilePlanes {
        self.cold.get_or_insert_with(|| Box::new(ColdTilePlanes::default()))
    }

    pub fn elev_delta(&self, li: usize) -> f32 {
        self.cold
            .as_ref()
            .map_or(0.0, |c| sanitize_f32(c.elevation_delta_m[li], 0.0))
    }

    pub fn wall_height(&self, li: usize) -> f32 {
        self.cold
            .as_ref()
            .map_or(0.0, |c| sanitize_f32(c.solid_wall_height[li], 0.0))
    }

    pub fn roof_occlusion(&self, li: usize) -> f32 {
        self.cold
            .as_ref()
            .map_or(0.0, |c| sanitize_f32(c.roof_occlusion[li], 0.0))
    }

    pub fn tile_view(&self, li: usize) -> DynamicTileState {
        let (elev_d, wall, roof, air, scent_b, scent_i) = if let Some(c) = &self.cold {
            (
                sanitize_f32(c.elevation_delta_m[li], 0.0),
                sanitize_f32(c.solid_wall_height[li], 0.0),
                sanitize_f32(c.roof_occlusion[li], 0.0),
                sanitize_f32(c.air_flow[li], 0.0),
                c.scent_bits[li],
                sanitize_f32(c.scent_intensity[li], 0.0),
            )
        } else {
            (0.0, 0.0, 0.0, 0.0, 0, 0.0)
        };
        DynamicTileState {
            water_depth_m: sanitize_f32(self.hot.water_depth_m[li], 0.0),
            temperature_c: sanitize_f32(self.hot.temperature_c[li], 0.0),
            air_flow: air,
            roof_occlusion: roof,
            solid_wall_height: wall,
            pathogen_load: sanitize_f32(self.hot.pathogen_load[li], 0.0),
            detritus_mass: sanitize_f32(self.hot.detritus_mass[li], 0.0),
            flora_kcal: sanitize_f32(self.hot.flora_kcal[li], 0.0),
            elevation_delta_m: elev_d,
            surface_roughness: sanitize_f32(self.hot.surface_roughness[li], 0.0),
            compaction: sanitize_f32(self.hot.compaction[li], 0.0),
            moisture_delta: sanitize_f32(self.hot.moisture_delta[li], 0.0),
            scent_bits: scent_b,
            scent_intensity: scent_i,
        }
    }
}

pub fn base_biome_roughness(biome_id: u8) -> f32 {
    match biome_id {
        0 => 0.05,
        1 => 0.20,
        2 => 0.30,
        3 => 0.45,
        4 => 0.55,
        5 => 0.65,
        6 => 0.75,
        7 => 0.40,
        8 => 0.85,
        _ => 0.35,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StepPhysicsPeaks {
    pub max_temp_c: f32,
    pub max_temp_pos: (u16, u16),
    pub peak_pathogen: f32,
    pub peak_pathogen_pos: (u16, u16),
    pub has_day_peaks: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirtySparseGrid {
    pub width: u16,
    pub height: u16,
    pub chunks_x: u16,
    pub chunks_y: u16,
    pub base: StaticBaseGrid,
    pub active_chunks: Vec<Option<ActiveChunk>>,
    pub active_physics_bitmask: Vec<u64>,
    pub loaded_bitmask: Vec<u64>,
    pub marks: BTreeMap<ChunkCoord, Vec<PhysicalMark>>,
}

impl DirtySparseGrid {
    pub fn try_new(width: u16, height: u16) -> Result<Self, GridError> {
        let dim = CHUNK_DIM as u16;
        if width == 0 || height == 0 || !width.is_multiple_of(dim) || !height.is_multiple_of(dim) {
            return Err(GridError::InvalidDimensions { width, height });
        }
        let chunks_x = width / dim;
        let chunks_y = height / dim;
        let n_chunks = (chunks_x as usize) * (chunks_y as usize);
        let words = n_chunks.div_ceil(64);
        Ok(Self {
            width,
            height,
            chunks_x,
            chunks_y,
            base: StaticBaseGrid::new(chunks_x, chunks_y),
            active_chunks: vec![None; n_chunks],
            active_physics_bitmask: vec![0u64; words],
            loaded_bitmask: vec![0u64; words],
            marks: BTreeMap::new(),
        })
    }

    pub fn validate(&self) -> Result<(), GridError> {
        let dim = CHUNK_DIM as u16;
        if self.width == 0
            || self.height == 0
            || !self.width.is_multiple_of(dim)
            || !self.height.is_multiple_of(dim)
        {
            return Err(GridError::InvalidDimensions {
                width: self.width,
                height: self.height,
            });
        }
        if self.chunks_x != self.width / dim || self.chunks_y != self.height / dim {
            return Err(GridError::InvalidState("chunks_x/y mismatch with width/height"));
        }
        let n_chunks = (self.chunks_x as usize) * (self.chunks_y as usize);
        if self.base.chunks_x != self.chunks_x || self.base.chunks_y != self.chunks_y {
            return Err(GridError::InvalidState("base grid dimensions mismatch"));
        }
        if self.base.chunks.len() != n_chunks {
            return Err(GridError::InvalidState("base.chunks length mismatch"));
        }
        if self.active_chunks.len() != n_chunks {
            return Err(GridError::InvalidState("active_chunks length mismatch"));
        }
        let words = n_chunks.div_ceil(64);
        if self.active_physics_bitmask.len() != words {
            return Err(GridError::InvalidState("active_physics_bitmask length mismatch"));
        }
        if self.loaded_bitmask.len() != words {
            return Err(GridError::InvalidState("loaded_bitmask length mismatch"));
        }
        for (&coord, list) in &self.marks {
            if coord.cx >= self.chunks_x || coord.cy >= self.chunks_y {
                return Err(GridError::ChunkOutOfBounds { coord });
            }
            for m in list {
                if m.x >= self.width || m.y >= self.height {
                    return Err(GridError::TileOutOfBounds { x: m.x, y: m.y });
                }
            }
        }
        Ok(())
    }

    pub fn chunk_index(&self, c: ChunkCoord) -> usize {
        (c.cy as usize) * (self.chunks_x as usize) + (c.cx as usize)
    }

    pub fn set_physics_bit(&mut self, idx: usize, active: bool) {
        let word = idx / 64;
        let bit = idx % 64;
        if let Some(w) = self.active_physics_bitmask.get_mut(word) {
            if active {
                *w |= 1u64 << bit;
            } else {
                *w &= !(1u64 << bit);
            }
        }
    }

    fn set_loaded_bit(&mut self, idx: usize, loaded: bool) {
        let word = idx / 64;
        let bit = idx % 64;
        if let Some(w) = self.loaded_bitmask.get_mut(word) {
            if loaded {
                *w |= 1u64 << bit;
            } else {
                *w &= !(1u64 << bit);
            }
        }
    }

    pub fn effective_elevation_m(&self, tx: usize, ty: usize) -> f32 {
        if tx >= self.width as usize || ty >= self.height as usize {
            return 0.0;
        }
        let base = self.base.get(tx, ty).elevation_m();
        let c = ChunkCoord {
            cx: (tx / CHUNK_DIM) as u16,
            cy: (ty / CHUNK_DIM) as u16,
        };
        let idx = self.chunk_index(c);
        let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
        let delta = self
            .active_chunks
            .get(idx)
            .and_then(|o| o.as_ref())
            .map_or(0.0, |ch| ch.elev_delta(li));
        sanitize_f32(base + delta, base)
    }

    pub fn water_depth_at(&self, tx: usize, ty: usize) -> f32 {
        if tx >= self.width as usize || ty >= self.height as usize {
            return 0.0;
        }
        let c = ChunkCoord {
            cx: (tx / CHUNK_DIM) as u16,
            cy: (ty / CHUNK_DIM) as u16,
        };
        let idx = self.chunk_index(c);
        let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
        self.active_chunks
            .get(idx)
            .and_then(|o| o.as_ref())
            .map_or(0.0, |ch| sanitize_f32(ch.hot.water_depth_m[li], 0.0))
    }

    pub fn wall_height_at(&self, tx: usize, ty: usize) -> f32 {
        if tx >= self.width as usize || ty >= self.height as usize {
            return 0.0;
        }
        let c = ChunkCoord {
            cx: (tx / CHUNK_DIM) as u16,
            cy: (ty / CHUNK_DIM) as u16,
        };
        let idx = self.chunk_index(c);
        let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
        self.active_chunks
            .get(idx)
            .and_then(|o| o.as_ref())
            .map_or(0.0, |ch| ch.wall_height(li))
    }

    pub fn ensure_chunk_loaded(&mut self, c: ChunkCoord) -> &mut ActiveChunk {
        self.ensure_chunk_loaded_with_season(c, 0.0)
    }

    pub fn ensure_chunk_loaded_with_season(
        &mut self,
        c: ChunkCoord,
        seasonal_temp_offset_c: f32,
    ) -> &mut ActiveChunk {
        let idx = self.chunk_index(c);
        let temp_off = clamp_finite(seasonal_temp_offset_c, -100.0, 100.0);
        if self.active_chunks[idx].is_none() {
            let mut ch = ActiveChunk::new(c);
            let bx = (c.cx as usize) * CHUNK_DIM;
            let by = (c.cy as usize) * CHUNK_DIM;
            for ly in 0..CHUNK_DIM {
                for lx in 0..CHUNK_DIM {
                    let li = ly * CHUNK_DIM + lx;
                    let bt = self.base.get(bx + lx, by + ly);
                    ch.hot.temperature_c[li] =
                        clamp_finite(bt.temperature_mean_c() + temp_off, -100.0, 200.0);
                    ch.hot.surface_roughness[li] = base_biome_roughness(bt.biome_id());
                    if bt.river_discharge() > 0.01 {
                        ch.hot.water_depth_m[li] =
                            clamp_finite(bt.river_discharge() * 0.25, 0.0, 5.0);
                    }
                }
            }
            self.active_chunks[idx] = Some(ch);
            self.set_loaded_bit(idx, true);
        }
        self.active_chunks[idx].as_mut().expect("chunk just loaded")
    }

    pub fn wake_chunk(&mut self, c: ChunkCoord) -> &mut ActiveChunk {
        self.wake_chunk_with_season(c, 0.0)
    }

    pub fn wake_chunk_with_season(
        &mut self,
        c: ChunkCoord,
        seasonal_temp_offset_c: f32,
    ) -> &mut ActiveChunk {
        let idx = self.chunk_index(c);
        self.ensure_chunk_loaded_with_season(c, seasonal_temp_offset_c);
        self.set_physics_bit(idx, true);
        let ch = self.active_chunks[idx].as_mut().expect("chunk loaded");
        ch.dirty_ticks_remaining = ch.dirty_ticks_remaining.max(144);
        ch.daily_steady = false;
        ch
    }

    pub fn excavate_tile(&mut self, pos: TilePos, depth_m: f32) -> Result<u8, GridError> {
        if pos.x >= self.width || pos.y >= self.height {
            return Err(GridError::TileOutOfBounds { x: pos.x, y: pos.y });
        }
        let d = clamp_finite(depth_m, 0.0, 100.0);
        let c = ChunkCoord::from_tile(pos);
        let li = (pos.y as usize % CHUNK_DIM) * CHUNK_DIM + (pos.x as usize % CHUNK_DIM);
        let base_tile = self.base.get(pos.x as usize, pos.y as usize);
        let ch = self.wake_chunk(c);
        let cold = ch.cold_mut();
        let next_delta = clamp_finite(cold.elevation_delta_m[li] - d, -200.0, 200.0);
        cold.elevation_delta_m[li] = next_delta;
        let depth_idx = ((-next_delta / 4.0).floor().clamp(0.0, 7.0)) as usize;
        Ok(base_tile.strata_layer(depth_idx))
    }

    pub fn compact_tile(&mut self, pos: TilePos, amount: f32) {
        if pos.x >= self.width || pos.y >= self.height {
            return;
        }
        let amt = clamp_finite(amount, 0.0, 1.0);
        let c = ChunkCoord::from_tile(pos);
        let li = (pos.y as usize % CHUNK_DIM) * CHUNK_DIM + (pos.x as usize % CHUNK_DIM);
        let ch = self.wake_chunk(c);
        ch.hot.compaction[li] = clamp_finite(ch.hot.compaction[li] + amt, 0.0, 1.0);
        ch.hot.surface_roughness[li] =
            clamp_finite(ch.hot.surface_roughness[li] - amt * 0.1, 0.01, 2.0);
    }

    pub fn deposit_scent(&mut self, pos: TilePos, scent_bits: u64, intensity: f32) {
        if pos.x >= self.width || pos.y >= self.height {
            return;
        }
        let inten = clamp_finite(intensity, 0.0, 1.0);
        let c = ChunkCoord::from_tile(pos);
        let li = (pos.y as usize % CHUNK_DIM) * CHUNK_DIM + (pos.x as usize % CHUNK_DIM);
        let ch = self.wake_chunk(c);
        let cold = ch.cold_mut();
        cold.scent_bits[li] |= scent_bits;
        cold.scent_intensity[li] = clamp_finite(cold.scent_intensity[li] + inten, 0.0, 1.0);
    }

    pub fn add_physical_mark(&mut self, mark: PhysicalMark) -> Result<(), GridError> {
        if mark.x >= self.width || mark.y >= self.height {
            return Err(GridError::TileOutOfBounds {
                x: mark.x,
                y: mark.y,
            });
        }
        let c = ChunkCoord::from_tile(TilePos {
            x: mark.x,
            y: mark.y,
        });
        let list = self.marks.entry(c).or_default();
        if list.len() >= MAX_CHUNK_MARKS {
            let mut min_idx = 0usize;
            let mut min_q = u16::MAX;
            for (i, m) in list.iter().enumerate() {
                if m.intensity_q < min_q {
                    min_q = m.intensity_q;
                    min_idx = i;
                }
            }
            list.remove(min_idx);
        }
        list.push(mark);
        Ok(())
    }

    pub fn step_active_physics(&mut self, tick: Tick, ablate_pathogens: bool) {
        let _ = self.step_active_physics_with_peaks(tick, ablate_pathogens, None, false, 0.0);
    }

    pub fn step_active_physics_with_density(
        &mut self,
        tick: Tick,
        ablate_pathogens: bool,
        chunk_pop_counts: Option<&[u32]>,
    ) {
        let _ = self.step_active_physics_with_peaks(
            tick,
            ablate_pathogens,
            chunk_pop_counts,
            false,
            0.0,
        );
    }

    pub fn step_active_physics_ex(
        &mut self,
        tick: Tick,
        ablate_pathogens: bool,
        chunk_pop_counts: Option<&[u32]>,
        force_parallel: bool,
        seasonal_temp_offset_c: f32,
    ) {
        let _ = self.step_active_physics_with_peaks(
            tick,
            ablate_pathogens,
            chunk_pop_counts,
            force_parallel,
            seasonal_temp_offset_c,
        );
    }

    pub fn step_active_physics_with_peaks(
        &mut self,
        tick: Tick,
        ablate_pathogens: bool,
        _chunk_pop_counts: Option<&[u32]>,
        _force_parallel: bool,
        seasonal_temp_offset_c: f32,
    ) -> StepPhysicsPeaks {
        let mut peaks = StepPhysicsPeaks::default();
        let is_hour = tick.is_hour_boundary();
        let is_day = tick.is_day_boundary();
        let temp_off = clamp_finite(seasonal_temp_offset_c, -100.0, 100.0);

        let mut active_indices = Vec::new();
        for (w_idx, &word) in self.active_physics_bitmask.iter().enumerate() {
            let mut w = word;
            while w != 0 {
                let tz = w.trailing_zeros() as usize;
                let idx = w_idx * 64 + tz;
                if idx < self.active_chunks.len() {
                    active_indices.push(idx);
                }
                w &= w - 1;
            }
        }

        if ablate_pathogens {
            for &idx in &active_indices {
                if let Some(ch) = self.active_chunks[idx].as_mut() {
                    ch.hot.pathogen_load = [0.0; CHUNK_TILES];
                }
            }
        }

        if is_hour {
            let mut seam_fluxes: Vec<ChunkWaterFlux> = Vec::new();
            let cx_count = self.chunks_x as usize;
            let cy_count = self.chunks_y as usize;

            for &idx in &active_indices {
                let cc = {
                    let Some(ch) = self.active_chunks[idx].as_ref() else {
                        continue;
                    };
                    ch.coord
                };
                let dest_east_loaded = (cc.cx as usize) + 1 < cx_count
                    && (cc.cy as usize) < cy_count
                    && self.active_chunks[self.chunk_index(ChunkCoord {
                        cx: cc.cx + 1,
                        cy: cc.cy,
                    })]
                    .is_some();
                let Some(ch) = self.active_chunks[idx].as_mut() else {
                    continue;
                };
                let bx = (cc.cx as usize) * CHUNK_DIM;
                let by = (cc.cy as usize) * CHUNK_DIM;

                for ly in 0..CHUNK_DIM {
                    for lx in 0..CHUNK_DIM {
                        let li = ly * CHUNK_DIM + lx;
                        let bt = self.base.get(bx + lx, by + ly);
                        let amb = clamp_finite(bt.temperature_mean_c() + temp_off, -100.0, 200.0);

                        let cur_t = sanitize_f32(ch.hot.temperature_c[li], amb);
                        ch.hot.temperature_c[li] =
                            clamp_finite(cur_t + (amb - cur_t) * 0.05, -100.0, 300.0);

                        let cur_w = sanitize_f32(ch.hot.water_depth_m[li], 0.0).max(0.0);
                        ch.hot.water_depth_m[li] = clamp_finite(cur_w, 0.0, 100.0);

                        let cur_p = if ablate_pathogens {
                            0.0
                        } else {
                            sanitize_f32(ch.hot.pathogen_load[li], 0.0).max(0.0)
                        };
                        ch.hot.pathogen_load[li] = if cur_t > 65.0 {
                            clamp_finite(cur_p * 0.5, 0.0, 10.0)
                        } else {
                            clamp_finite(cur_p * 0.997, 0.0, 10.0)
                        };

                        ch.hot.moisture_delta[li] =
                            clamp_finite(sanitize_f32(ch.hot.moisture_delta[li], 0.0) * 0.98, -1.0, 1.0);
                    }
                }

                // intra-chunk 4-neighbor lateral diffusion (conservative water, smooth heat/pathogen)
                let src_w = ch.hot.water_depth_m;
                let src_t = ch.hot.temperature_c;
                let src_p = ch.hot.pathogen_load;
                let mut dst_w = src_w;
                let mut dst_t = src_t;
                let mut dst_p = src_p;
                for ly in 0..CHUNK_DIM {
                    for lx in 0..CHUNK_DIM {
                        let li = ly * CHUNK_DIM + lx;
                        let mut sum_t = 0.0f32;
                        let mut sum_p = 0.0f32;
                        let mut cnt = 0.0f32;
                        let mut w_delta = 0.0f32;
                        if lx > 0 {
                            let ni = li - 1;
                            sum_t += src_t[ni];
                            sum_p += src_p[ni];
                            w_delta += (src_w[ni] - src_w[li]) * 0.05;
                            cnt += 1.0;
                        }
                        if lx + 1 < CHUNK_DIM {
                            let ni = li + 1;
                            sum_t += src_t[ni];
                            sum_p += src_p[ni];
                            w_delta += (src_w[ni] - src_w[li]) * 0.05;
                            cnt += 1.0;
                        }
                        if ly > 0 {
                            let ni = li - CHUNK_DIM;
                            sum_t += src_t[ni];
                            sum_p += src_p[ni];
                            w_delta += (src_w[ni] - src_w[li]) * 0.05;
                            cnt += 1.0;
                        }
                        if ly + 1 < CHUNK_DIM {
                            let ni = li + CHUNK_DIM;
                            sum_t += src_t[ni];
                            sum_p += src_p[ni];
                            w_delta += (src_w[ni] - src_w[li]) * 0.05;
                            cnt += 1.0;
                        }
                        if cnt > 0.0 {
                            dst_w[li] = clamp_finite(src_w[li] + w_delta, 0.0, 100.0);
                            dst_t[li] = clamp_finite(
                                src_t[li] + (sum_t / cnt - src_t[li]) * 0.08,
                                -100.0,
                                300.0,
                            );
                            if !ablate_pathogens {
                                dst_p[li] = clamp_finite(
                                    src_p[li] + (sum_p / cnt - src_p[li]) * 0.015,
                                    0.0,
                                    10.0,
                                );
                            }
                        }
                    }
                }
                ch.hot.water_depth_m = dst_w;
                ch.hot.temperature_c = dst_t;
                ch.hot.pathogen_load = dst_p;

                // queue small deterministic seam flux to east neighbor only when loaded
                if dest_east_loaded {
                    let dest = ChunkCoord {
                        cx: cc.cx + 1,
                        cy: cc.cy,
                    };
                    let li = CHUNK_DIM - 1;
                    let w_out = ch.hot.water_depth_m[li] * 0.05;
                    if w_out > 1e-4 {
                        ch.hot.water_depth_m[li] -= w_out;
                        seam_fluxes.push(ChunkWaterFlux {
                            src_chunk: cc,
                            dest_chunk: dest,
                            dest_lx: 0,
                            dest_ly: 0,
                            water_bits: w_out.to_bits(),
                            path_bits: 0,
                            temp_bits: ch.hot.temperature_c[li].to_bits(),
                            moist_bits: 0,
                        });
                    }
                }

                if let Some(cold) = ch.cold.as_mut() {
                    for li in 0..CHUNK_TILES {
                        let s = sanitize_f32(cold.scent_intensity[li], 0.0) * 0.85;
                        if s < 0.005 {
                            cold.scent_intensity[li] = 0.0;
                            cold.scent_bits[li] = 0;
                        } else {
                            cold.scent_intensity[li] = clamp_finite(s, 0.0, 1.0);
                        }
                    }
                }
            }

            // deterministic flux application order
            seam_fluxes.sort_by_key(|f| (f.dest_chunk, f.dest_ly, f.dest_lx, f.src_chunk));
            for f in seam_fluxes {
                let d_idx = self.chunk_index(f.dest_chunk);
                if let Some(d_ch) = self.active_chunks[d_idx].as_mut() {
                    let d_li = (f.dest_ly as usize) * CHUNK_DIM + (f.dest_lx as usize);
                    let dw = sanitize_f32(f32::from_bits(f.water_bits), 0.0).max(0.0);
                    let prev_w = sanitize_f32(d_ch.hot.water_depth_m[d_li], 0.0).max(0.0);
                    let new_w = clamp_finite(prev_w + dw, 0.0, 100.0);
                    if dw > 0.0 && new_w > 0.0 {
                        let in_t = sanitize_f32(f32::from_bits(f.temp_bits), 0.0);
                        let cur_t = sanitize_f32(d_ch.hot.temperature_c[d_li], in_t);
                        d_ch.hot.temperature_c[d_li] =
                            clamp_finite((cur_t * prev_w + in_t * dw) / (prev_w + dw), -100.0, 300.0);
                    }
                    d_ch.hot.water_depth_m[d_li] = new_w;
                }
            }
        }

        if is_day {
            peaks.has_day_peaks = true;
            peaks.max_temp_c = f32::NEG_INFINITY;
            let mut sleep_indices = Vec::new();
            for &idx in &active_indices {
                let Some(ch) = self.active_chunks[idx].as_mut() else {
                    continue;
                };
                let bx = (ch.coord.cx as usize) * CHUNK_DIM;
                let by = (ch.coord.cy as usize) * CHUNK_DIM;
                for ly in 0..CHUNK_DIM {
                    for lx in 0..CHUNK_DIM {
                        let li = ly * CHUNK_DIM + lx;
                        let bt = self.base.get(bx + lx, by + ly);
                        let base_r = base_biome_roughness(bt.biome_id());
                        ch.hot.detritus_mass[li] =
                            clamp_finite(sanitize_f32(ch.hot.detritus_mass[li], 0.0) * 0.9, 0.0, 100.0);
                        ch.hot.compaction[li] =
                            clamp_finite(sanitize_f32(ch.hot.compaction[li], 0.0) * 0.98, 0.0, 1.0);
                        let r = sanitize_f32(ch.hot.surface_roughness[li], base_r);
                        ch.hot.surface_roughness[li] =
                            clamp_finite(r + (base_r - r) * 0.05, 0.0, 2.0);

                        let cap_kcal = (bt.soil_npk() * bt.surface_moisture() * 4_800.0).max(0.0);
                        let f_cur = sanitize_f32(ch.hot.flora_kcal[li], 0.0).max(0.0);
                        ch.hot.flora_kcal[li] =
                            clamp_finite(f_cur + (cap_kcal - f_cur) * 0.08, 0.0, 10_000.0);

                        let t = sanitize_f32(ch.hot.temperature_c[li], 0.0);
                        if t > peaks.max_temp_c {
                            peaks.max_temp_c = t;
                            peaks.max_temp_pos = ((bx + lx) as u16, (by + ly) as u16);
                        }
                        let p = if ablate_pathogens {
                            0.0
                        } else {
                            sanitize_f32(ch.hot.pathogen_load[li], 0.0)
                        };
                        ch.hot.pathogen_load[li] = p;
                        if p > peaks.peak_pathogen {
                            peaks.peak_pathogen = p;
                            peaks.peak_pathogen_pos = ((bx + lx) as u16, (by + ly) as u16);
                        }
                    }
                }
                ch.dirty_ticks_remaining = ch.dirty_ticks_remaining.saturating_sub(1);
                if ch.dirty_ticks_remaining == 0 {
                    sleep_indices.push(idx);
                }
            }
            for idx in sleep_indices {
                self.set_physics_bit(idx, false);
            }
            if !peaks.max_temp_c.is_finite() {
                peaks.max_temp_c = 0.0;
            }

            let base_ref = &self.base;
            let w = self.width;
            let h = self.height;
            self.marks.retain(|_, list| {
                list.retain_mut(|m| {
                    if m.x >= w || m.y >= h {
                        return false;
                    }
                    let bt = base_ref.get(m.x as usize, m.y as usize);
                    m.step_weathering(bt.surface_moisture(), 1.0)
                });
                !list.is_empty()
            });
        }

        peaks
    }

    pub fn active_chunk_count(&self) -> usize {
        self.active_chunks.iter().filter(|c| c.is_some()).count()
    }
}
