//! Clean-slate public contract facade for `auton-translate`.
//!
//! Read-only archive inspection, overlapping community clustering, lazy rasterization & XYZ tiles,
//! binary agent streaming, procedural SVG synthesis, deterministic de-biased prose translation,
//! 6-chapter `WORLD STORY` synthesis, counterfactual lab diffing, streaming 7-table Zstd Apache
//! Parquet export, and localhost-only `axum` HTTP server.

pub mod cluster;
pub mod compare;
pub mod export;
pub mod graphs;
pub mod raster;
pub mod server;
pub mod store;
pub mod svg;
pub mod synopsis;
pub mod translate;
pub mod types;

pub use cluster::{
    ATLAS_PALETTE, ClusterConfig, ClusterTransition, CommunityCluster, CommunityLayer,
    cluster_color, cluster_year, track_communities_across_years,
};
pub use compare::{
    AblationDiff, ComparePayload, CompareYearPoint, build_comparison, format_repro_command,
};
pub use export::{ExportConfig, ExportStats, PARQUET_TABLES, export_archive_to_parquet};
pub use graphs::{
    AgentNetworkPayload, CultureNetworkPayload, EvolutionPoint, FactionSummary, GraphEdge,
    GraphNode, HabitTraditionItem, LexiconGlossaryItem, build_agent_network, build_culture_network,
};
pub use raster::{
    AGENTS_BIN_RECORD_BYTES, MAX_AGENTS_BIN_RECORDS, MAX_OVERVIEW_DIM, MAX_XYZ_ZOOM,
    RasterLayer, RasterOutput, XYZ_TILE_PX, encode_agents_bin, render_culture_raster,
    render_raster, render_xyz_tile,
};
pub use server::{ServerConfig, build_router, serve};
pub use store::{RunSlot, StoreConfig, WorldStore};
pub use svg::{render_assembly_svg, render_glyph_svg};
pub use synopsis::{
    CHAPTER_COUNT, StoryChapter, StorySpot, StorySubchapter, WorldSynopsis,
    synthesize_world_story,
};
pub use translate::{
    ChronicleEntry, TranslatedBlock, TranslationMode, build_thermal_entry, format_agent_handle,
    format_symbol_hex, synthesize_chronicle, translate_community,
};
pub use types::{
    AgentYearRecord, AssemblyJointDto, AssemblyNodeDto, AssemblyYearRecord, BondKind,
    ClimateSummary, HydratedYear, JointKindDto, LocoKind, ReproKind, RunIndex, RunMeta,
    SignalKind, TranslateError, YearPeak, YearSummary,
};
