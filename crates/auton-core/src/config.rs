//! scale, ablation, and profile config

use core::fmt;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigError {
    /// `tile_meters` must be finite and > 0
    InvalidTileMeters(f32),
    InvalidChunkSize(u16),
    /// `max_move_tiles_per_tick` exceeded chunk-halo isolation limit
    MoveExceedsHaloLimit { max_move: u16, limit: u16 },
    InvalidGridDimensions { width: u32, height: u32 },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTileMeters(v) => {
                write!(f, "tile_meters must be finite and > 0.0, got {v}")
            }
            Self::InvalidChunkSize(v) => write!(f, "chunk_size must be > 0, got {v}"),
            Self::MoveExceedsHaloLimit { max_move, limit } => {
                write!(
                    f,
                    "max_move_tiles_per_tick ({max_move}) exceeds halo limit ({limit})"
                )
            }
            Self::InvalidGridDimensions { width, height } => {
                write!(f, "grid dimensions must be non-zero, got {width}x{height}")
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// invariants: `chunk_size >= 2`, `max_move_tiles_per_tick <= 16.min(chunk_size / 2)`
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScaleConfig {
    pub tile_meters: f32,
    pub chunk_size: u16,
    pub max_move_tiles_per_tick: u16,
}

impl Default for ScaleConfig {
    fn default() -> Self {
        Self {
            tile_meters: 4.0,
            chunk_size: 32,
            max_move_tiles_per_tick: 16,
        }
    }
}

impl ScaleConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !self.tile_meters.is_finite() || self.tile_meters <= 0.0 {
            return Err(ConfigError::InvalidTileMeters(self.tile_meters));
        }
        if self.chunk_size < 2 {
            return Err(ConfigError::InvalidChunkSize(self.chunk_size));
        }
        let limit = 16u16.min(self.chunk_size / 2);
        if self.max_move_tiles_per_tick > limit {
            return Err(ConfigError::MoveExceedsHaloLimit {
                max_move: self.max_move_tiles_per_tick,
                limit,
            });
        }
        Ok(())
    }
}

/// counterfactual ablation toggles (`--ablate-*`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AblationConfig {
    pub ablate_empowerment: bool,
    pub ablate_curiosity: bool,
    pub ablate_grammar: bool,
    pub ablate_signals: bool,
    pub ablate_imitation: bool,
    pub ablate_tom: bool,
    pub ablate_affiliation: bool,
    pub ablate_pathogens: bool,
    pub ablate_passes: bool,
    pub ablate_beacon: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileKind {
    ResearchSweep,
    PersistentWorld,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileConfig {
    pub profile: ProfileKind,
    pub world_seed: u64,
    pub grid_width: u32,
    pub grid_height: u32,
    pub disable_chronicle_db: bool,
    pub scale: ScaleConfig,
    pub ablations: AblationConfig,
}

impl ProfileConfig {
    pub fn research_default(world_seed: u64, size: u32) -> Self {
        Self {
            profile: ProfileKind::ResearchSweep,
            world_seed,
            grid_width: size,
            grid_height: size,
            disable_chronicle_db: true,
            scale: ScaleConfig::default(),
            ablations: AblationConfig::default(),
        }
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.grid_width == 0 || self.grid_height == 0 {
            return Err(ConfigError::InvalidGridDimensions {
                width: self.grid_width,
                height: self.grid_height,
            });
        }
        self.scale.validate()
    }
}
