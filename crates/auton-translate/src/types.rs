//! error type, serde helpers, and public dtos for `auton-translate`

use crate::cluster::{ClusterTransition, CommunityCluster};
use crate::store::RunSlot;
use auton_core::{AblationConfig, ProfileKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Debug)]
pub enum TranslateError {
    Io(std::io::Error),
    ArchiveNotFound(PathBuf),
    EmptyArchive(PathBuf),
    InvalidLayer(String),
    YearNotFound { slot: RunSlot, year: u32 },
    EntityNotFound { kind: &'static str, id: String, year: u32 },
    CoordinatesOutOfBounds { x: u16, y: u16, width: u32, height: u32 },
    TileOutOfBounds { z: u8, tx: u32, ty: u32 },
    InvalidQueryParam { name: &'static str, value: String },
    CompareUnavailable,
    Sqlite(String),
    Parquet(String),
    Snapshot(String),
    LockPoisoned(&'static str),
    Server(String),
}

impl core::fmt::Display for TranslateError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::ArchiveNotFound(p) => write!(f, "archive not found: {}", p.display()),
            Self::EmptyArchive(p) => write!(f, "empty archive: {}", p.display()),
            Self::InvalidLayer(layer) => write!(f, "invalid layer: {layer}"),
            Self::YearNotFound { slot, year } => {
                write!(f, "year {year} not found in slot {slot:?}")
            }
            Self::EntityNotFound { kind, id, year } => {
                write!(f, "{kind} {id} not found in year {year}")
            }
            Self::CoordinatesOutOfBounds { x, y, width, height } => {
                write!(f, "coordinates ({x}, {y}) out of bounds for {width}x{height}")
            }
            Self::TileOutOfBounds { z, tx, ty } => {
                write!(f, "tile ({z}/{tx}/{ty}) out of bounds")
            }
            Self::InvalidQueryParam { name, value } => {
                write!(f, "invalid query parameter {name}={value:?}")
            }
            Self::CompareUnavailable => write!(f, "compare archive is not configured"),
            Self::Sqlite(msg) => write!(f, "sqlite error: {msg}"),
            Self::Parquet(msg) => write!(f, "parquet error: {msg}"),
            Self::Snapshot(msg) => write!(f, "snapshot error: {msg}"),
            Self::LockPoisoned(what) => write!(f, "lock poisoned: {what}"),
            Self::Server(msg) => write!(f, "server error: {msg}"),
        }
    }
}

impl std::error::Error for TranslateError {}

pub(crate) mod serde_helpers {
    pub mod u8_64 {
        use serde::de::{self, SeqAccess, Visitor};
        use serde::ser::SerializeTuple;
        use serde::{Deserializer, Serializer};
        use std::fmt;

        pub fn serialize<S>(bytes: &[u8; 64], serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            let mut tup = serializer.serialize_tuple(64)?;
            for b in bytes {
                tup.serialize_element(b)?;
            }
            tup.end()
        }

        pub fn deserialize<'de, D>(deserializer: D) -> Result<[u8; 64], D::Error>
        where
            D: Deserializer<'de>,
        {
            struct U864Visitor;

            impl<'de> Visitor<'de> for U864Visitor {
                type Value = [u8; 64];

                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a sequence of 64 bytes")
                }

                fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
                where
                    A: SeqAccess<'de>,
                {
                    let mut arr = [0u8; 64];
                    for (i, slot) in arr.iter_mut().enumerate() {
                        *slot = seq
                            .next_element()?
                            .ok_or_else(|| de::Error::invalid_length(i, &self))?;
                    }
                    Ok(arr)
                }
            }

            deserializer.deserialize_tuple(64, U864Visitor)
        }
    }

    pub mod chapter_numeral {
        use serde::Serializer;

        pub fn serialize<S>(numeral: &&'static str, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            serializer.serialize_str(numeral)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClimateSummary {
    pub warm_edge_temp_c: f32,
    pub lat_temp_span_c: f32,
    pub wind_from_east: bool,
    pub axial_tilt_deg: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunMeta {
    pub schema_version: u32,
    pub world_seed: u64,
    pub grid_width: u32,
    pub grid_height: u32,
    pub tile_meters: f32,
    pub profile: ProfileKind,
    pub initial_agents: u64,
    pub climate: ClimateSummary,
    pub ablations: AblationConfig,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct YearSummary {
    pub year: u32,
    pub tick: u64,
    pub population: usize,
    pub total_births: u64,
    pub total_deaths: u64,
    pub total_migrations: u64,
    pub active_chunks: usize,
    pub mean_body_mass_kg: f32,
    pub mean_thermal_pref_c: f32,
    pub mean_homeothermy: f32,
    pub mean_affiliation_polarity: f32,
    pub mean_offspring_investment: f32,
    pub repro_counts: [u32; 4],
    pub loco_counts: [u32; 3],
    pub live_assemblies: usize,
    pub max_assembly_nodes: usize,
    pub max_temp_c: f32,
    pub max_current_a: f32,
    pub max_altitude_m: f32,
    pub peak_pathogen_load: f32,
    pub active_marks: usize,
    pub distinct_options_active: usize,
    pub mean_option_depth: f32,
    pub grammar_nodes_total: usize,
    pub lexicon_bindings_total: usize,
    pub mean_dialect_divergence: f32,
    pub mean_valence: f32,
    pub mean_attachment: f32,
    pub mean_fear: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct YearPeak {
    pub max_temp_c: f32,
    pub max_temp_x: u16,
    pub max_temp_y: u16,
    pub peak_pathogen: f32,
    pub peak_pathogen_x: u16,
    pub peak_pathogen_y: u16,
    pub max_current_a: f32,
    pub max_current_x: u16,
    pub max_current_y: u16,
    pub max_altitude_m: f32,
    pub max_altitude_x: u16,
    pub max_altitude_y: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ReproKind {
    AsexualFission = 0,
    Hermaphrodite = 1,
    MultiMatingType = 2,
    BinarySexual = 3,
}

impl ReproKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AsexualFission => "asexual_fission",
            Self::Hermaphrodite => "hermaphrodite",
            Self::MultiMatingType => "multi_mating_type",
            Self::BinarySexual => "binary_sexual",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum LocoKind {
    Terrestrial = 0,
    Amphibious = 1,
    Climbing = 2,
}

impl LocoKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Terrestrial => "terrestrial",
            Self::Amphibious => "amphibious",
            Self::Climbing => "climbing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum SignalKind {
    Acoustic = 0,
    Chemical = 1,
    VisualDisplay = 2,
    Tactile = 3,
    ElectroMagnetic = 4,
}

impl SignalKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Acoustic => "acoustic",
            Self::Chemical => "chemical",
            Self::VisualDisplay => "visual_display",
            Self::Tactile => "tactile",
            Self::ElectroMagnetic => "electro_magnetic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum BondKind {
    Metallic = 0,
    CovalentNetwork = 1,
    IonicBrine = 2,
    MolecularOrg = 3,
    Gas = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum JointKindDto {
    Rigid = 0,
    AxleHinge = 1,
    FlexibleTether = 2,
    SealedCavity = 3,
    ConductiveTouch = 4,
    CompliantGap = 5,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentYearRecord {
    pub id: u64,
    pub x: u16,
    pub y: u16,
    pub z: f32,
    pub age_ticks: u32,
    #[serde(with = "crate::types::serde_helpers::u8_64")]
    pub genome: [u8; 64],
    pub body_mass_kg: f32,
    pub thermal_pref_c: f32,
    pub homeothermy: f32,
    pub affiliation_polarity: f32,
    pub offspring_investment: f32,
    pub repro_mode: ReproKind,
    pub loco_mode: LocoKind,
    pub signal_channel: SignalKind,
    pub dialect_vec: [f32; 8],
    pub co_parent_id: Option<u64>,
    pub parent_a: Option<u64>,
    pub parent_b: Option<u64>,
    pub mounted_assembly: Option<u64>,
    pub energy_frac: f32,
    pub hydration: f32,
    pub tissue_integrity: f32,
    pub community_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyNodeDto {
    pub dominant_element_id: u8,
    pub bond: BondKind,
    pub mass_kg: f32,
    pub volume_m3: f32,
    pub eccentricity: f32,
    pub edge_radius_m: f32,
    pub hollowness: f32,
    pub porosity: f32,
    pub temp_k: f32,
    pub fluid_grams: f32,
    pub fluid_bond: BondKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyJointDto {
    pub a: u8,
    pub b: u8,
    pub kind: JointKindDto,
    pub snapped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyYearRecord {
    pub id: u64,
    pub x_m: f32,
    pub y_m: f32,
    pub z_m: f32,
    pub node_count: usize,
    pub total_mass_kg: f32,
    pub max_temp_c: f32,
    pub open_circuit_emf_v: f32,
    pub circuit_current_a: f32,
    pub angular_vel_rad_s: f32,
    pub effective_wing_area_m2: f32,
    pub has_conductive_loop: bool,
    pub has_axle: bool,
    pub has_hollow: bool,
    pub has_fluid: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunIndex {
    pub meta: RunMeta,
    pub years: Vec<u32>,
    pub has_exact_lineage: bool,
    pub has_localized_peaks: bool,
    pub summaries: BTreeMap<u32, YearSummary>,
    pub peaks: BTreeMap<u32, YearPeak>,
    pub birth_parents: BTreeMap<u64, (u64, Option<u64>)>,
    pub community_transitions: Vec<ClusterTransition>,
}

impl RunIndex {
    pub fn latest_year(&self) -> Option<u32> {
        self.years.last().copied()
    }
}

#[derive(Debug, Clone)]
pub struct TileSampleDto {
    pub elev_m: f32,
    pub water_m: f32,
    pub temp_c: f32,
    pub flora_kcal: f32,
    pub pathogen: f32,
    pub compaction: f32,
    pub scent: f32,
    pub biome_id: u8,
    pub has_mark: bool,
}

#[derive(Debug, Clone)]
pub struct TileGridDto {
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub samples: Vec<TileSampleDto>,
}

#[derive(Debug, Clone)]
pub struct HydratedYear {
    pub year: u32,
    pub width: u16,
    pub height: u16,
    pub agents: Vec<AgentYearRecord>,
    pub assemblies: Vec<AssemblyYearRecord>,
    pub tom_edges: Vec<(u64, u64, f32)>,
    pub lex_sets: BTreeMap<u64, BTreeSet<u64>>,
    pub communities: Vec<CommunityCluster>,
    pub tile_grid: Option<TileGridDto>,
}
