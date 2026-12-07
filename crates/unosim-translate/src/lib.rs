//! Read-only graphical & textual translation layer for `unosim` V5 (Mottos 1–6).
//! Strictly zero LLMs, zero outbound network/cloud calls, zero simulation state mutation.

pub mod cluster;
pub mod compare;
pub mod graphs;
pub mod index;
pub mod raster;
pub mod server;
pub mod store;
pub mod svg;
pub mod translate;
pub mod views;

pub use cluster::{ATLAS_PALETTE, ClusterTransition, CommunityCluster, CommunityLayer, cluster_color};
pub use compare::{ComparePayload, CompareYearPoint, build_comparison, format_repro_command};
pub use graphs::{
    AgentNetworkPayload, CultureNetworkPayload, EvolutionPoint, FactionSummary, GraphEdge,
    GraphNode, HabitTraditionItem, LexiconGlossaryItem, build_agent_network, build_culture_network,
};
pub use index::{AgentYearRecord, AssemblyYearRecord, RunIndex};
pub use raster::{RasterLayer, RasterOutput, render_culture_raster, render_raster};
pub use server::{build_router, serve};
pub use store::{HydratedYear, RunSlot, WorldStore};
pub use svg::{render_assembly_svg, render_glyph_svg};
pub use translate::{
    ChronicleEntry, TranslatedBlock, TranslationMode, format_agent_handle, format_symbol_hex,
    synthesize_chronicle, translate_agent, translate_assembly, translate_community,
    translate_grammar_expr, translate_option, translate_tile,
};
