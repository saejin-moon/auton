//! Agent constellation and culture network graph builders.

use crate::cluster::cluster_color;
use crate::svg::render_glyph_svg;
use crate::translate::{format_agent_handle, format_symbol_hex};
use crate::types::{HydratedYear, RunIndex};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_NETWORK_NODES: usize = 8_000;
pub const TOM_EDGE_TOP_K_POS: usize = 6;
pub const TOM_EDGE_TOP_K_FEAR: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub group: String,
    pub color_hex: String,
    pub size: f32,
    pub detail: String,
    pub entity_url: Option<String>,
    pub x: f32,
    pub y: f32,
    pub generation: u32,
    pub symbol_bits: Option<u64>,
    pub symbol_bits_hex: Option<String>,
    pub is_multi_step: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphEdge {
    pub source: String,
    pub target: String,
    pub kind: String,
    pub weight: f32,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvolutionPoint {
    pub year: u32,
    pub population: usize,
    pub mean_mass_kg: f32,
    pub mean_thermal_pref_c: f32,
    pub mean_homeothermy: f32,
    pub mean_affiliation: f32,
    pub repro_counts: [u32; 4],
    pub dialect_divergence: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactionSummary {
    pub id: String,
    pub member_count: usize,
    pub color_hex: String,
    pub mean_mass_kg: f32,
    pub mean_affiliation: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentNetworkPayload {
    pub year: u32,
    pub lineage_mode: String,
    pub truncated: bool,
    pub total_agents: usize,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub factions: Vec<FactionSummary>,
    pub evolution_series: Vec<EvolutionPoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LexiconGlossaryItem {
    pub symbol_bits: u64,
    pub symbol_bits_hex: String,
    pub symbol_hex: String,
    pub glyph_svg: String,
    pub bearers: usize,
    pub translation: String,
    pub communities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HabitTraditionItem {
    pub sequence: String,
    pub step_len: usize,
    pub distinct_prims: usize,
    pub bearers: usize,
    pub total_uses: u32,
    pub mean_reward: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CultureNetworkPayload {
    pub year: u32,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub glossary: Vec<LexiconGlossaryItem>,
    pub top_habits: Vec<HabitTraditionItem>,
}

pub fn build_agent_network(
    index: &RunIndex,
    year_state: &HydratedYear,
    year: u32,
) -> AgentNetworkPayload {
    let total_agents = year_state.agents.len();
    let truncated = total_agents > MAX_NETWORK_NODES;
    let take_n = total_agents.min(MAX_NETWORK_NODES);

    let mut nodes = Vec::with_capacity(take_n);
    let mut included_ids: BTreeSet<u64> = BTreeSet::new();
    let mut group_counts: BTreeMap<String, (usize, f32, f32)> = BTreeMap::new();

    for agent in year_state.agents.iter().take(take_n) {
        let group = agent
            .community_ids
            .first()
            .cloned()
            .unwrap_or_else(|| "solitary".to_string());
        let color_hex = if group == "solitary" {
            "#6c7a89".to_string()
        } else {
            cluster_color(&group).1.to_string()
        };

        let entry = group_counts.entry(group.clone()).or_insert((0, 0.0, 0.0));
        entry.0 += 1;
        entry.1 += agent.body_mass_kg;
        entry.2 += agent.affiliation_polarity;

        let handle = format_agent_handle(agent.id);
        let generation = (agent.id >> 32) as u32;
        included_ids.insert(agent.id);

        nodes.push(GraphNode {
            id: format!("a:{}", agent.id),
            label: handle,
            kind: "agent".to_string(),
            group,
            color_hex,
            size: (agent.body_mass_kg / 15.0).clamp(2.5, 10.0),
            detail: format!("pos=({},{}) mass={:.1}kg", agent.x, agent.y, agent.body_mass_kg),
            entity_url: Some(format!("/api/agent/{}?year={year}", agent.id)),
            x: f32::from(agent.x),
            y: f32::from(agent.y),
            generation,
            symbol_bits: None,
            symbol_bits_hex: None,
            is_multi_step: false,
        });
    }

    let mut edges = Vec::new();
    let large_graph = take_n > 500;

    if large_graph {
        type EdgePair = (Vec<(u64, f32)>, Vec<(u64, f32)>);
        let mut by_src: BTreeMap<u64, EdgePair> = BTreeMap::new();
        for &(src, dst, val) in &year_state.tom_edges {
            if !included_ids.contains(&src) || !included_ids.contains(&dst) || src == dst {
                continue;
            }
            let buckets = by_src.entry(src).or_default();
            if val >= 0.0 {
                buckets.0.push((dst, val));
            } else {
                buckets.1.push((dst, val));
            }
        }
        for (src, (mut pos, mut fear)) in by_src {
            pos.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            fear.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            for (dst, val) in pos.into_iter().take(TOM_EDGE_TOP_K_POS) {
                edges.push(GraphEdge {
                    source: format!("a:{src}"),
                    target: format!("a:{dst}"),
                    kind: "tom_positive".to_string(),
                    weight: val,
                    reason: format!("valence={val:.2}"),
                });
            }
            for (dst, val) in fear.into_iter().take(TOM_EDGE_TOP_K_FEAR) {
                edges.push(GraphEdge {
                    source: format!("a:{src}"),
                    target: format!("a:{dst}"),
                    kind: "tom_fear".to_string(),
                    weight: val.abs(),
                    reason: format!("valence={val:.2}"),
                });
            }
        }
    } else {
        for &(src, dst, val) in &year_state.tom_edges {
            if !included_ids.contains(&src) || !included_ids.contains(&dst) || src == dst {
                continue;
            }
            edges.push(GraphEdge {
                source: format!("a:{src}"),
                target: format!("a:{dst}"),
                kind: if val >= 0.0 {
                    "tom_positive".to_string()
                } else {
                    "tom_fear".to_string()
                },
                weight: val.abs(),
                reason: format!("valence={val:.2}"),
            });
        }
    }

    let lineage_mode = if index.has_exact_lineage {
        "exact_provenance".to_string()
    } else {
        "genetic_similarity".to_string()
    };

    let factions: Vec<FactionSummary> = group_counts
        .into_iter()
        .map(|(id, (cnt, mass_sum, aff_sum))| {
            let color_hex = if id == "solitary" {
                "#6c7a89".to_string()
            } else {
                cluster_color(&id).1.to_string()
            };
            FactionSummary {
                id,
                member_count: cnt,
                color_hex,
                mean_mass_kg: mass_sum / cnt.max(1) as f32,
                mean_affiliation: aff_sum / cnt.max(1) as f32,
            }
        })
        .collect();

    let evolution_series: Vec<EvolutionPoint> = index
        .years
        .iter()
        .filter_map(|&yr| {
            let s = index.summaries.get(&yr)?;
            Some(EvolutionPoint {
                year: yr,
                population: s.population,
                mean_mass_kg: s.mean_body_mass_kg,
                mean_thermal_pref_c: s.mean_thermal_pref_c,
                mean_homeothermy: s.mean_homeothermy,
                mean_affiliation: s.mean_affiliation_polarity,
                repro_counts: s.repro_counts,
                dialect_divergence: s.mean_dialect_divergence,
            })
        })
        .collect();

    AgentNetworkPayload {
        year,
        lineage_mode,
        truncated,
        total_agents,
        nodes,
        edges,
        factions,
        evolution_series,
    }
}

pub fn build_culture_network(year_state: &HydratedYear, year: u32) -> CultureNetworkPayload {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    // Map agent -> community IDs
    let mut agent_comms: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    for c in &year_state.communities {
        let color_hex = cluster_color(&c.id).1.to_string();
        nodes.push(GraphNode {
            id: format!("c:{}", c.id),
            label: c.id.clone(),
            kind: "community".to_string(),
            group: c.layer.key().to_string(),
            color_hex,
            size: (c.members.len() as f32).sqrt().clamp(4.0, 18.0),
            detail: format!("{} ({} members)", c.layer.label(), c.members.len()),
            entity_url: Some(format!("/api/community/{}?year={year}", c.id)),
            x: c.centroid.0,
            y: c.centroid.1,
            generation: 0,
            symbol_bits: None,
            symbol_bits_hex: None,
            is_multi_step: false,
        });
        for &mid in &c.members {
            agent_comms.entry(mid).or_default().push(c.id.clone());
        }
    }

    // Aggregate symbol bearers & communities
    let mut sym_bearers: BTreeMap<u64, (usize, BTreeSet<String>)> = BTreeMap::new();
    for (&aid, syms) in &year_state.lex_sets {
        let comms = agent_comms.get(&aid);
        for &bits in syms {
            let entry = sym_bearers.entry(bits).or_default();
            entry.0 += 1;
            if let Some(cs) = comms {
                for cid in cs {
                    entry.1.insert(cid.clone());
                }
            }
        }
    }

    let allow_singletons = year_state.communities.is_empty();
    let mut ranked: Vec<(u64, usize, Vec<String>)> = sym_bearers
        .into_iter()
        .filter(|(_, (cnt, _))| *cnt >= 2 || allow_singletons)
        .map(|(bits, (cnt, cs))| (bits, cnt, cs.into_iter().collect()))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(40);

    let mut glossary = Vec::with_capacity(ranked.len());
    for (idx, (bits, bearers, comms)) in ranked.into_iter().enumerate() {
        let bits_hex = format!("{bits:016X}");
        let sym_hex = format_symbol_hex(bits);
        let glyph_svg = render_glyph_svg(bits, 32);

        nodes.push(GraphNode {
            id: format!("s:{bits_hex}"),
            label: format!("S-{sym_hex}"),
            kind: "symbol".to_string(),
            group: "lexicon".to_string(),
            color_hex: "#ffd166".to_string(),
            size: (bearers as f32).sqrt().clamp(3.0, 12.0),
            detail: format!("{bearers} bearers"),
            entity_url: None,
            x: (idx as f32 * 13.0) % 100.0,
            y: (idx as f32 * 7.0) % 100.0,
            generation: 0,
            symbol_bits: Some(bits),
            symbol_bits_hex: Some(bits_hex.clone()),
            is_multi_step: false,
        });

        for cid in &comms {
            edges.push(GraphEdge {
                source: format!("c:{cid}"),
                target: format!("s:{bits_hex}"),
                kind: "shared_symbol".to_string(),
                weight: bearers as f32,
                reason: format!("bearers={bearers}"),
            });
        }

        glossary.push(LexiconGlossaryItem {
            symbol_bits: bits,
            symbol_bits_hex: bits_hex,
            symbol_hex: sym_hex,
            glyph_svg,
            bearers,
            translation: format!("Recurring signal motif ({bearers} bearers)"),
            communities: comms,
        });
    }

    CultureNetworkPayload {
        year,
        nodes,
        edges,
        glossary,
        top_habits: Vec::new(),
    }
}
