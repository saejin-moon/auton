//! V5 runtime ablation toggles, spatial scale invariants, and deployment profiles.

use serde::{Deserialize, Serialize};

/// Spatial and parallelism invariants for V5 4-color checkerboard + GlobalSync execution.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScaleConfig {
    /// Width/height of one logical CA tile in meters (`4.0 m`).
    pub tile_meters: f32,
    /// Super-chunk dimension in tiles (`32 x 32`).
    pub chunk_size: u16,
    /// Maximum single-tick local locomotion stride in tiles (`<= 16`, preserving
    /// 32x32 4-color checkerboard isolation; faster assemblies step in GlobalSync).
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

/// V5 built-in causal ablation flags (`--ablate-*`) for controlled A/B counterfactuals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AblationConfig {
    /// Disable information-theoretic Empowerment drive (`--ablate-empowerment`).
    pub ablate_empowerment: bool,
    /// Disable Compression-Progress curiosity drive (`--ablate-curiosity`).
    pub ablate_curiosity: bool,
    /// Disable recursive `GrammarExpr` & `ExpectOther` evaluation (`--ablate-grammar`).
    pub ablate_grammar: bool,
    /// Disable acoustic `EmitSignal` & `PhysicalMark` symbolic decoding (`--ablate-signals`).
    pub ablate_signals: bool,
    /// Disable external-trace observational imitation (`--ablate-imitation`).
    pub ablate_imitation: bool,
    /// Disable `TomModel` peer prediction (`--ablate-tom`).
    pub ablate_tom: bool,
    /// Disable biological `affiliation_stress` / social contact calming (`--ablate-affiliation`).
    pub ablate_affiliation: bool,
    /// Disable `pathogen_load` seeding and transmission (`--ablate-pathogens`).
    pub ablate_pathogens: bool,
    /// Physically seal mountain passes between valleys (`--ablate-passes`).
    pub ablate_passes: bool,
    /// Disable neutral single-tile physical Beacon artifact (`--ablate-beacon`).
    pub ablate_beacon: bool,
}

/// Deployment profile kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileKind {
    /// Headless research & ablation sweeps.
    ResearchSweep,
    /// Persistent long-horizon world.
    PersistentWorld,
}

/// Complete immutable run configuration.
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
}
