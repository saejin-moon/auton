//! Read-only graphical & textual translation layer for `unosim` V5 (Mottos 1–6).
//! Strictly zero LLMs, zero outbound network/cloud calls, zero simulation state mutation.

pub mod cluster;
pub mod index;
pub mod store;

pub use cluster::{ClusterTransition, CommunityCluster, CommunityLayer};
pub use index::{AgentYearRecord, AssemblyYearRecord, RunIndex};
pub use store::{HydratedYear, RunSlot, WorldStore};
