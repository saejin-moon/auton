//! Typed CLI argument definitions, validated newtypes, and thread-pool policy.

use crate::error::CliError;
use auton_core::{AblationConfig, ProfileKind};
use auton_sim::ExecutionBackend;
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::PathBuf;

/// Validated square grid dimension (`32..=32_768`, multiple of `32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GridSize(u32);

impl GridSize {
    pub const MIN: u32 = 32;
    pub const MAX: u32 = 32_768;
    pub const STEP: u32 = 32;

    /// Validates that `size` is in `32..=32_768` and divisible by `32`.
    pub fn try_new(size: u32) -> Result<Self, CliError> {
        if !(Self::MIN..=Self::MAX).contains(&size) || !size.is_multiple_of(Self::STEP) {
            return Err(CliError::Usage(format!(
                "invalid --size {size}: must be in {}..={} and a multiple of {}",
                Self::MIN,
                Self::MAX,
                Self::STEP
            )));
        }
        Ok(Self(size))
    }

    pub fn get(self) -> u32 {
        self.0
    }

    pub fn as_u16(self) -> u16 {
        self.0 as u16
    }
}

/// Validated simulation profile selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ProfileArg {
    Research,
    Persistent,
}

impl ProfileArg {
    pub(crate) fn to_profile_kind(self) -> ProfileKind {
        match self {
            Self::Research => ProfileKind::ResearchSweep,
            Self::Persistent => ProfileKind::PersistentWorld,
        }
    }
}

/// Validated execution backend selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum BackendArg {
    Auto,
    Cpu,
    Gpu,
}

impl BackendArg {
    pub(crate) fn to_execution_backend(self) -> ExecutionBackend {
        match self {
            Self::Auto => ExecutionBackend::Auto,
            Self::Cpu => ExecutionBackend::Cpu,
            Self::Gpu => ExecutionBackend::Gpu,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
        }
    }
}

/// Canonical counterfactual ablation scenarios accepted by `batch --ablations`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ValueEnum)]
pub enum AblationScenario {
    Baseline,
    Empowerment,
    Curiosity,
    Grammar,
    Signals,
    Imitation,
    Tom,
    Affiliation,
    Pathogens,
    Passes,
    Beacon,
}

impl AblationScenario {
    /// All canonical scenarios in stable output order.
    pub const ALL: &'static [Self] = &[
        Self::Baseline,
        Self::Empowerment,
        Self::Curiosity,
        Self::Grammar,
        Self::Signals,
        Self::Imitation,
        Self::Tom,
        Self::Affiliation,
        Self::Pathogens,
        Self::Passes,
        Self::Beacon,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Empowerment => "empowerment",
            Self::Curiosity => "curiosity",
            Self::Grammar => "grammar",
            Self::Signals => "signals",
            Self::Imitation => "imitation",
            Self::Tom => "tom",
            Self::Affiliation => "affiliation",
            Self::Pathogens => "pathogens",
            Self::Passes => "passes",
            Self::Beacon => "beacon",
        }
    }

    fn parse_name(raw: &str) -> Option<Self> {
        match raw {
            "baseline" => Some(Self::Baseline),
            "empowerment" => Some(Self::Empowerment),
            "curiosity" => Some(Self::Curiosity),
            "grammar" => Some(Self::Grammar),
            "signals" => Some(Self::Signals),
            "imitation" => Some(Self::Imitation),
            "tom" => Some(Self::Tom),
            "affiliation" => Some(Self::Affiliation),
            "pathogens" => Some(Self::Pathogens),
            "passes" => Some(Self::Passes),
            "beacon" => Some(Self::Beacon),
            _ => None,
        }
    }
}

/// Thread-pool initialization policy derived from `--threads` and `RAYON_NUM_THREADS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadPolicy {
    /// `--threads 0` with `RAYON_NUM_THREADS` unset: auto-cap up to `max_threads` (12).
    Auto { max_threads: usize },
    /// `--threads 0` with `RAYON_NUM_THREADS` set: defer to Rayon environment configuration.
    EnvOverride,
    /// `--threads N` (`N > 0`): force exact worker count.
    Fixed(NonZeroUsize),
}

impl ThreadPolicy {
    pub const DEFAULT_AUTO_CAP: usize = 12;

    /// Resolves the policy from the `--threads` flag and environment.
    pub fn resolve(threads_flag: usize) -> Self {
        match NonZeroUsize::new(threads_flag) {
            Some(n) => Self::Fixed(n),
            None => {
                if std::env::var_os("RAYON_NUM_THREADS").is_some() {
                    Self::EnvOverride
                } else {
                    Self::Auto {
                        max_threads: Self::DEFAULT_AUTO_CAP,
                    }
                }
            }
        }
    }

    pub(crate) fn init_global(self) -> Result<(), CliError> {
        let target = match self {
            Self::EnvOverride => return Ok(()),
            Self::Fixed(n) => n.get(),
            Self::Auto { max_threads } => std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(8)
                .min(max_threads),
        };
        rayon::ThreadPoolBuilder::new()
            .num_threads(target)
            .build_global()
            .map_err(|e| CliError::ThreadPool(e.to_string()))
    }
}

/// Parsed and validated seed list for `batch --seeds`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedList(pub Vec<u64>);

impl SeedList {
    pub const MAX_RANGE_LEN: u64 = 1024;

    /// Parses `A..B`, `A..=B`, or comma-separated `u64` seeds.
    pub fn parse(spec: &str) -> Result<Self, CliError> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Err(CliError::Usage("invalid --seeds: value cannot be empty".into()));
        }

        if let Some((start_s, end_s)) = trimmed.split_once("..=") {
            let start = start_s.trim().parse::<u64>().map_err(|_| {
                CliError::Usage(format!("invalid --seeds range start in {spec:?}"))
            })?;
            let end = end_s.trim().parse::<u64>().map_err(|_| {
                CliError::Usage(format!("invalid --seeds range end in {spec:?}"))
            })?;
            if end < start {
                return Err(CliError::Usage(format!(
                    "invalid --seeds inclusive range {spec:?}: end must be >= start"
                )));
            }
            let len = end
                .checked_sub(start)
                .and_then(|d| d.checked_add(1))
                .ok_or_else(|| CliError::Usage(format!("--seeds range overflow in {spec:?}")))?;
            if len > Self::MAX_RANGE_LEN {
                return Err(CliError::Usage(format!(
                    "invalid --seeds range {spec:?}: length {len} exceeds maximum {}",
                    Self::MAX_RANGE_LEN
                )));
            }
            return Ok(Self((start..=end).collect()));
        }

        if let Some((start_s, end_s)) = trimmed.split_once("..") {
            let start = start_s.trim().parse::<u64>().map_err(|_| {
                CliError::Usage(format!("invalid --seeds range start in {spec:?}"))
            })?;
            let end = end_s.trim().parse::<u64>().map_err(|_| {
                CliError::Usage(format!("invalid --seeds range end in {spec:?}"))
            })?;
            if end <= start {
                return Err(CliError::Usage(format!(
                    "invalid --seeds half-open range {spec:?}: end must be > start"
                )));
            }
            let len = end - start;
            if len > Self::MAX_RANGE_LEN {
                return Err(CliError::Usage(format!(
                    "invalid --seeds range {spec:?}: length {len} exceeds maximum {}",
                    Self::MAX_RANGE_LEN
                )));
            }
            return Ok(Self((start..end).collect()));
        }

        let mut seeds = Vec::new();
        let mut seen = HashSet::new();
        for part in trimmed.split(',') {
            let token = part.trim();
            if token.is_empty() {
                return Err(CliError::Usage(format!(
                    "invalid --seeds {spec:?}: empty entry in comma-separated list"
                )));
            }
            let seed = token.parse::<u64>().map_err(|_| {
                CliError::Usage(format!("invalid --seeds entry {token:?}: expected u64"))
            })?;
            if !seen.insert(seed) {
                return Err(CliError::Usage(format!(
                    "invalid --seeds {spec:?}: duplicate seed {seed}"
                )));
            }
            if seeds.len() as u64 >= Self::MAX_RANGE_LEN {
                return Err(CliError::Usage(format!(
                    "invalid --seeds {spec:?}: count exceeds maximum {}",
                    Self::MAX_RANGE_LEN
                )));
            }
            seeds.push(seed);
        }
        if seeds.is_empty() {
            return Err(CliError::Usage("invalid --seeds: no seeds provided".into()));
        }
        Ok(Self(seeds))
    }
}

/// Parsed and validated scenario list for `batch --ablations`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AblationSelection(pub Vec<AblationScenario>);

impl AblationSelection {
    /// Parses comma-separated scenario names or `all`.
    pub fn parse(spec: &str) -> Result<Self, CliError> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Err(CliError::Usage(
                "invalid --ablations: value cannot be empty".into(),
            ));
        }

        let mut scenarios = Vec::new();
        let mut seen = HashSet::new();
        for part in trimmed.split(',') {
            let token = part.trim().to_ascii_lowercase();
            if token.is_empty() {
                return Err(CliError::Usage(format!(
                    "invalid --ablations {spec:?}: empty entry"
                )));
            }
            if token == "all" {
                for &s in AblationScenario::ALL {
                    if seen.insert(s) {
                        scenarios.push(s);
                    }
                }
            } else if let Some(s) = AblationScenario::parse_name(&token) {
                if seen.insert(s) {
                    scenarios.push(s);
                }
            } else {
                return Err(CliError::Usage(format!(
                    "unknown ablation scenario {token:?} in --ablations {spec:?}"
                )));
            }
        }
        if scenarios.is_empty() {
            return Err(CliError::Usage(
                "invalid --ablations: no scenarios selected".into(),
            ));
        }
        Ok(Self(scenarios))
    }
}

/// Top-level `auton` CLI parser.
#[derive(Debug, Parser)]
#[command(name = "auton", version, about = "auton headless emergent world simulator")]
pub struct Cli {
    #[command(flatten)]
    pub ablations: AblationFlags,

    /// Disable SQLite chronicle spill for maximum sweep throughput.
    #[arg(long, global = true)]
    pub no_chronicle_db: bool,

    /// Rayon worker threads (`0` = auto-cap up to 12 unless `RAYON_NUM_THREADS` is set).
    #[arg(long, global = true, default_value_t = 0)]
    pub threads: usize,

    #[command(subcommand)]
    pub command: Command,
}

/// Global counterfactual ablation toggle flags.
#[derive(Debug, Args, Clone, Copy, Default)]
pub struct AblationFlags {
    #[arg(long, global = true)]
    pub ablate_empowerment: bool,
    #[arg(long, global = true)]
    pub ablate_curiosity: bool,
    #[arg(long, global = true)]
    pub ablate_grammar: bool,
    #[arg(long, global = true)]
    pub ablate_signals: bool,
    #[arg(long, global = true)]
    pub ablate_imitation: bool,
    #[arg(long, global = true)]
    pub ablate_tom: bool,
    #[arg(long, global = true)]
    pub ablate_affiliation: bool,
    #[arg(long, global = true)]
    pub ablate_pathogens: bool,
    #[arg(long, global = true)]
    pub ablate_passes: bool,
    #[arg(long, global = true)]
    pub ablate_beacon: bool,
}

impl AblationFlags {
    /// Converts CLI ablation flags into `auton_core::AblationConfig`.
    pub fn to_ablation_config(self) -> AblationConfig {
        AblationConfig {
            ablate_empowerment: self.ablate_empowerment,
            ablate_curiosity: self.ablate_curiosity,
            ablate_grammar: self.ablate_grammar,
            ablate_signals: self.ablate_signals,
            ablate_imitation: self.ablate_imitation,
            ablate_tom: self.ablate_tom,
            ablate_affiliation: self.ablate_affiliation,
            ablate_pathogens: self.ablate_pathogens,
            ablate_passes: self.ablate_passes,
            ablate_beacon: self.ablate_beacon,
        }
    }

    /// Applies a [`AblationScenario`] override on top of these base flags.
    pub fn with_scenario(self, scenario: AblationScenario) -> AblationConfig {
        let mut cfg = self.to_ablation_config();
        match scenario {
            AblationScenario::Baseline => {}
            AblationScenario::Empowerment => cfg.ablate_empowerment = true,
            AblationScenario::Curiosity => cfg.ablate_curiosity = true,
            AblationScenario::Grammar => cfg.ablate_grammar = true,
            AblationScenario::Signals => cfg.ablate_signals = true,
            AblationScenario::Imitation => cfg.ablate_imitation = true,
            AblationScenario::Tom => cfg.ablate_tom = true,
            AblationScenario::Affiliation => cfg.ablate_affiliation = true,
            AblationScenario::Pathogens => cfg.ablate_pathogens = true,
            AblationScenario::Passes => cfg.ablate_passes = true,
            AblationScenario::Beacon => cfg.ablate_beacon = true,
        }
        cfg
    }
}

/// Subcommands exposed by the `auton` binary.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Print canonical clock, spatial invariants, and compiled struct sizes.
    Info,
    /// Run a headless geomorphology pass and print a geological summary.
    Worldgen(WorldgenArgs),
    /// Headless multi-year observation sweep (`--profile research|persistent`).
    Sweep(SweepArgs),
    /// Serve the read-only local web viewer for a SQLite archive or `.zst` directory.
    View(ViewArgs),
    /// Run per-mechanic soundness and structural invariant suite.
    Soundness(SoundnessArgs),
    /// Print a plain-English chaptered world story from a SQLite archive or `.zst` directory.
    Synopsis(SynopsisArgs),
    /// Run a per-phase wall-clock performance profile (read-only instrumentation).
    Profile(ProfileArgs),
    /// Export a SQLite archive or `.zst` folder to Zstd-compressed Apache Parquet tables.
    Export(ExportArgs),
    /// Run a multi-seed counterfactual ablation matrix saving `.sqlite` archives + `batch_summary.parquet`.
    Batch(BatchArgs),
}

#[derive(Debug, Args)]
pub struct WorldgenArgs {
    #[arg(long, default_value_t = 256)]
    pub size: u32,
    #[arg(long, default_value_t = 42)]
    pub seed: u64,
}

#[derive(Debug, Args)]
pub struct SweepArgs {
    #[arg(long, default_value_t = 10)]
    pub years: u32,
    #[arg(long, default_value_t = 500)]
    pub agents: u32,
    #[arg(long, default_value_t = 256)]
    pub size: u32,
    #[arg(long, value_enum, default_value_t = ProfileArg::Research)]
    pub profile: ProfileArg,
    #[arg(long, default_value_t = 42)]
    pub seed: u64,
    /// Print yearly telemetry summary lines.
    #[arg(long)]
    pub yearly: bool,
    /// Optional directory to write atomic Zstd yearly snapshots (`year_0000.zst`, ...).
    #[arg(long, conflicts_with = "archive")]
    pub snapshot_dir: Option<PathBuf>,
    /// Optional path to write a single self-contained SQLite world archive (`world.sqlite`).
    #[arg(long, conflicts_with = "snapshot_dir")]
    pub archive: Option<PathBuf>,
    /// Resume an existing SQLite archive from its latest saved checkpoint/keyframe.
    #[arg(long, requires = "archive")]
    pub resume: bool,
    /// Save resume checkpoint every N ticks (`0` = yearly keyframes only).
    #[arg(long, default_value_t = 0, requires = "archive")]
    pub checkpoint_every: u64,
    /// Execution backend (`auto`, `cpu`, or `gpu`).
    #[arg(long, value_enum, default_value_t = BackendArg::Auto)]
    pub backend: BackendArg,
}

#[derive(Debug, Args)]
pub struct ViewArgs {
    /// Path to a single-file SQLite world archive (`world.sqlite`) or legacy `.zst` snapshot folder.
    #[arg(long)]
    pub archive: PathBuf,
    /// Optional comparison archive or `.zst` folder for side-by-side counterfactual diffing.
    #[arg(long)]
    pub compare: Option<PathBuf>,
    /// TCP port to bind on the local interface.
    #[arg(long, default_value_t = 8080)]
    pub port: u16,
    /// Local bind address.
    #[arg(long, default_value = "127.0.0.1")]
    pub bind: String,
}

#[derive(Debug, Args)]
pub struct SoundnessArgs {
    #[arg(long, default_value_t = 128)]
    pub size: u32,
    #[arg(long, default_value_t = 120)]
    pub agents: u32,
}

#[derive(Debug, Args)]
pub struct SynopsisArgs {
    #[arg(long)]
    pub archive: PathBuf,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ProfileArgs {
    #[arg(long, default_value_t = 90)]
    pub days: u64,
    #[arg(long, default_value_t = 500)]
    pub agents: u32,
    #[arg(long, default_value_t = 1024)]
    pub size: u32,
    #[arg(long, default_value_t = 42)]
    pub seed: u64,
    /// Execution backend (`auto`, `cpu`, or `gpu`).
    #[arg(long, value_enum, default_value_t = BackendArg::Auto)]
    pub backend: BackendArg,
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    /// Path to SQLite archive (`world.sqlite`) or legacy `.zst` directory.
    #[arg(long)]
    pub archive: PathBuf,
    /// Output directory where `.parquet` tables will be written.
    #[arg(long)]
    pub out: PathBuf,
    /// Include full streaming `provenance_edges.parquet` causal event ledger.
    #[arg(long)]
    pub include_provenance: bool,
}

#[derive(Debug, Args)]
pub struct BatchArgs {
    #[arg(long)]
    pub out_dir: PathBuf,
    /// Seed range (`42..46` or `42..=45`) or comma-separated list (`42,43,44`).
    #[arg(long, default_value = "42..45")]
    pub seeds: String,
    /// Comma-separated counterfactual scenarios or `all`.
    #[arg(long, default_value = "baseline,imitation")]
    pub ablations: String,
    #[arg(long, default_value_t = 5)]
    pub years: u32,
    #[arg(long, default_value_t = 200)]
    pub agents: u32,
    #[arg(long, default_value_t = 256)]
    pub size: u32,
    #[arg(long, value_enum, default_value_t = ProfileArg::Research)]
    pub profile: ProfileArg,
    /// Also export each archive into per-run Apache Parquet folders.
    #[arg(long)]
    pub parquet: bool,
    /// Include `provenance_edges.parquet` when `--parquet` is enabled.
    #[arg(long, requires = "parquet")]
    pub include_provenance: bool,
}
