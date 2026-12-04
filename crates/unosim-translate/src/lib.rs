//! Read-only graphical & textual translation layer for `unosim` V5 (Mottos 1–6).
//! Strictly zero LLMs, zero outbound network/cloud calls, zero simulation state mutation.

pub mod cluster;
pub mod index;
pub mod store;
pub mod svg;
pub mod translate;

pub use cluster::{ClusterTransition, CommunityCluster, CommunityLayer};
pub use index::{AgentYearRecord, AssemblyYearRecord, RunIndex};
pub use store::{HydratedYear, RunSlot, WorldStore};
pub use svg::{render_assembly_svg, render_glyph_svg};
pub use translate::{
    ChronicleEntry, TranslatedBlock, TranslationMode, synthesize_chronicle, translate_agent,
    translate_assembly, translate_community, translate_grammar_expr, translate_option,
    translate_tile,
};
