//! Public configuration, diagnostic, enum, and error types for `auton-worldgen`.

use auton_ca::CHUNK_DIM;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Number of lithology classes.
pub const LITHOLOGY_COUNT: usize = 6;
/// Number of biome classes.
pub const BIOME_COUNT: usize = 8;
/// Number of stratum mineral classes.
pub const MINERAL_COUNT: usize = 24;
/// Number of vertical mineral strata layers per tile.
pub const STRATA_LAYER_COUNT: usize = 8;
/// Minimum allowed tectonic valley/basin count.
pub const MIN_VALLEY_COUNT: u8 = 2;
/// Maximum allowed tectonic valley/basin count.
pub const MAX_VALLEY_COUNT: u8 = 6;
/// Default safety cap for transient heap memory during world generation (4 GiB).
pub const DEFAULT_MAX_TRANSIENT_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Typed errors returned by `auton-worldgen` validation and generation boundaries.
#[derive(Debug, Clone, PartialEq)]
pub enum WorldgenError {
    /// Grid dimensions are zero, too small, or not aligned to `auton_ca::CHUNK_DIM`.
    InvalidDimensions {
        width: u16,
        height: u16,
        chunk_dim: usize,
    },
    /// `valley_count` lies outside `[MIN_VALLEY_COUNT, MAX_VALLEY_COUNT]`.
    InvalidValleyCount { count: u8 },
    /// A climate configuration parameter is non-finite or out of domain.
    InvalidClimateParameter { field: &'static str, value: f32 },
    /// Estimated transient RAM exceeds the configured [`WorldgenLimits::max_transient_bytes`].
    MemoryBudgetExceeded {
        estimated_bytes: u64,
        limit_bytes: u64,
    },
    /// Raw mineral identifier does not map to a valid `StratumMineral` (`0..=23`).
    InvalidMineralId { id: u8 },
    /// Requested mineral mass is non-finite or `<= 0.0`.
    InvalidGrams { grams: f32 },
    /// Non-finite floating-point value encountered during generation.
    NonFiniteState { stage: &'static str },
    /// Flat grid index calculation overflowed `u32` or `usize`.
    IndexOverflow { width: u16, height: u16 },
}

impl fmt::Display for WorldgenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions {
                width,
                height,
                chunk_dim,
            } => write!(
                f,
                "invalid world dimensions {width}x{height}: must be non-zero multiples of {chunk_dim}"
            ),
            Self::InvalidValleyCount { count } => write!(
                f,
                "invalid valley_count {count}: expected {MIN_VALLEY_COUNT}..={MAX_VALLEY_COUNT}"
            ),
            Self::InvalidClimateParameter { field, value } => {
                write!(f, "invalid climate parameter {field}: {value}")
            }
            Self::MemoryBudgetExceeded {
                estimated_bytes,
                limit_bytes,
            } => write!(
                f,
                "estimated transient memory {estimated_bytes} bytes exceeds limit {limit_bytes} bytes"
            ),
            Self::InvalidMineralId { id } => {
                write!(f, "invalid mineral id {id}: expected 0..={}", MINERAL_COUNT - 1)
            }
            Self::InvalidGrams { grams } => {
                write!(f, "invalid mineral mass {grams}: must be finite and > 0.0")
            }
            Self::NonFiniteState { stage } => {
                write!(f, "non-finite floating-point state encountered in stage {stage}")
            }
            Self::IndexOverflow { width, height } => {
                write!(f, "flat grid index overflow for dimensions {width}x{height}")
            }
        }
    }
}

impl std::error::Error for WorldgenError {}

/// Bedrock lithology controlling stream-power erodibility and mineral suites.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    /// Strict conversion from raw `u8`; returns `None` outside `0..=5`.
    pub fn try_from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Granite),
            1 => Some(Self::Basalt),
            2 => Some(Self::Metamorphic),
            3 => Some(Self::Limestone),
            4 => Some(Self::Sandstone),
            5 => Some(Self::Shale),
            _ => None,
        }
    }

    /// Stream-power erodibility coefficient for this lithology.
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

/// Surface biome derived from elevation, river discharge, temperature, and moisture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

impl Biome {
    /// Strict conversion from raw `u8`; returns `None` outside `0..=7`.
    pub fn try_from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::PelagicOcean),
            1 => Some(Self::WetlandBasin),
            2 => Some(Self::MesicGrassland),
            3 => Some(Self::DenseCanopy),
            4 => Some(Self::AridBarrens),
            5 => Some(Self::BorealTaiga),
            6 => Some(Self::Montane),
            7 => Some(Self::AlpineTundra),
            _ => None,
        }
    }
}

/// Climate parameters governing latitudinal temperature gradient and orographic winds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClimateConfig {
    pub warm_edge_temp_c: f32,
    pub lat_temp_span_c: f32,
    pub wind_from_east: bool,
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

impl ClimateConfig {
    /// Validates finiteness and domain bounds of climate parameters.
    pub fn validate(&self) -> Result<(), WorldgenError> {
        if !self.warm_edge_temp_c.is_finite() {
            return Err(WorldgenError::InvalidClimateParameter {
                field: "warm_edge_temp_c",
                value: self.warm_edge_temp_c,
            });
        }
        if !self.lat_temp_span_c.is_finite() || self.lat_temp_span_c < 0.0 {
            return Err(WorldgenError::InvalidClimateParameter {
                field: "lat_temp_span_c",
                value: self.lat_temp_span_c,
            });
        }
        if !self.axial_tilt_deg.is_finite() || !(0.0..=90.0).contains(&self.axial_tilt_deg) {
            return Err(WorldgenError::InvalidClimateParameter {
                field: "axial_tilt_deg",
                value: self.axial_tilt_deg,
            });
        }
        Ok(())
    }
}

/// Seed-deterministic world generation parameters.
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

impl WorldgenConfig {
    /// Validates grid dimensions, valley count, and climate parameters.
    pub fn validate(&self) -> Result<(), WorldgenError> {
        let w = self.width as usize;
        let h = self.height as usize;
        if self.width == 0
            || self.height == 0
            || !w.is_multiple_of(CHUNK_DIM)
            || !h.is_multiple_of(CHUNK_DIM)
        {
            return Err(WorldgenError::InvalidDimensions {
                width: self.width,
                height: self.height,
                chunk_dim: CHUNK_DIM,
            });
        }
        if !(MIN_VALLEY_COUNT..=MAX_VALLEY_COUNT).contains(&self.valley_count) {
            return Err(WorldgenError::InvalidValleyCount {
                count: self.valley_count,
            });
        }
        self.climate.validate()?;
        Ok(())
    }

    /// Validates configuration including transient RAM budget against `limits`.
    pub fn validate_with_limits(&self, limits: &WorldgenLimits) -> Result<(), WorldgenError> {
        self.validate()?;
        let estimated_bytes = estimate_transient_bytes(self.width, self.height);
        if estimated_bytes > limits.max_transient_bytes {
            return Err(WorldgenError::MemoryBudgetExceeded {
                estimated_bytes,
                limit_bytes: limits.max_transient_bytes,
            });
        }
        Ok(())
    }
}

/// Resource safety limits applied before allocating transient worldgen buffers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldgenLimits {
    pub max_transient_bytes: u64,
}

impl Default for WorldgenLimits {
    fn default() -> Self {
        Self {
            max_transient_bytes: DEFAULT_MAX_TRANSIENT_BYTES,
        }
    }
}

/// Estimates peak transient heap usage in bytes for a `width x height` generation run.
pub fn estimate_transient_bytes(width: u16, height: u16) -> u64 {
    let n = (width as u64).saturating_mul(height as u64);
    if n == 0 {
        return 0;
    }
    // Flat buffers: uplift(4) + elev(4) + prev_elev(4) + area(4) + order(4)
    //             + d8_dir(1) + indegree(1) + meta_bits(1) + heap reserve(4) = 27 B/cell
    // Plus visited_bits bitset (1 bit/cell).
    const PER_CELL_BYTES: u64 = 27;
    let flat = n.saturating_mul(PER_CELL_BYTES);
    let visited = n.div_ceil(8);
    flat.saturating_add(visited).min(u64::MAX - 1)
}

/// Aggregate diagnostics produced alongside a generated `auton_ca::DirtySparseGrid`.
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
