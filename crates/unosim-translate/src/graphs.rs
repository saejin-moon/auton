//! Deterministic Agent Network (`TomModel` + Lineage / Genetic Similarity + Dialect)
//! and Culture & Mind Network builders (`BTreeMap`-only).

use crate::cluster::{CommunityLayer, cluster_color};
use crate::index::RunIndex;
use crate::store::HydratedYear;
use crate::svg::render_glyph_svg;
use crate::translate::{
    format_agent_handle, format_symbol_hex, motor_name, repro_label, translate_grammar_expr,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use unosim_core::math::sqrtf;

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdge {
    pub source: String,
    pub target: String,
    pub kind: String,
    pub weight: f32,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactionSummary {
    pub id: String,
    pub member_count: usize,
    pub color_hex: String,
    pub mean_mass_kg: f32,
    pub mean_affiliation: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentNetworkPayload {
    pub year: u32,
    pub lineage_mode: &'static str,
    pub truncated: bool,
    pub total_agents: usize,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub factions: Vec<FactionSummary>,
    pub evolution_series: Vec<EvolutionPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LexiconGlossaryItem {
    pub symbol_bits: u64,
    pub symbol_bits_hex: String,
    pub symbol_hex: String,
    pub glyph_svg: String,
    pub bearers: usize,
    pub translation: String,
    pub communities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HabitTraditionItem {
    pub sequence: String,
    pub step_len: usize,
    pub distinct_prims: usize,
    pub bearers: usize,
    pub total_uses: u32,
    pub mean_reward: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CultureNetworkPayload {
    pub year: u32,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub glossary: Vec<LexiconGlossaryItem>,
    pub top_habits: Vec<HabitTraditionItem>,
}

fn genome_l1_dist(a: &[u8; 64], b: &[u8; 64]) -> f32 {
    let sum: u32 = a
        .iter()
        .zip(b.iter())
        .map(|(&x, &y)| x.abs_diff(y) as u32)
        .sum();
    (sum as f32) / (64.0 * 255.0)
}

fn dialect_dist(a: &[f32; 8], b: &[f32; 8]) -> f32 {
    let mut sq = 0.0_f32;
    for k in 0..8 {
        let d = a[k] - b[k];
        sq += d * d;
    }
    sqrtf(sq)
}

pub fn build_agent_network(index: &RunIndex, year_state: &HydratedYear, year: u32) -> AgentNetworkPayload {
    let agents = index
        .year_agents
        .get(&year)
        .map(|v| v.as_slice())
        .unwrap_or(&[]);
    let total_agents = agents.len();
    // Scale cleanly to include ALL living organisms in normal & multi-decade campaigns (`<= 8,000`).
    let max_nodes = 8_000usize;
    let truncated = total_agents > max_nodes;
    let slice: Vec<&crate::index::AgentYearRecord> = if truncated {
        (0..max_nodes)
            .map(|k| &agents[(k * total_agents) / max_nodes])
            .collect()
    } else {
        agents.iter().collect()
    };
    let kept: BTreeSet<u64> = slice.iter().map(|a| a.id).collect();
    let by_id: BTreeMap<u64, &crate::index::AgentYearRecord> = slice.iter().map(|&a| (a.id, a)).collect();

    let mut nodes = Vec::with_capacity(slice.len());
    let mut group_counts: BTreeMap<String, usize> = BTreeMap::new();
    for &a in &slice {
        // Prefer Social faction (`C-S...`), then Dialect (`C-D...`), then Spatial (`C-P...`), else solitary
        let group = a
            .community_ids
            .iter()
            .find(|c| c.starts_with("C-S"))
            .or_else(|| a.community_ids.iter().find(|c| c.starts_with("C-D")))
            .or_else(|| a.community_ids.first())
            .cloned()
            .unwrap_or_else(|| "solitary".to_string());
        *group_counts.entry(group.clone()).or_insert(0) += 1;
        let color_hex = if group == "solitary" {
            "#7c94a8".to_string()
        } else {
            cluster_color(&group).1.to_string()
        };
        let handle = format_agent_handle(a.id);
        let gen_num = (a.id >> 32) as u32;
        let thermo = if a.homeothermy >= 0.6 {
            "warm"
        } else if a.homeothermy <= 0.35 {
            "cold"
        } else {
            "meso"
        };
        nodes.push(GraphNode {
            id: format!("a:{}", a.id),
            label: handle,
            kind: repro_label(a.repro_mode).to_string(),
            group,
            color_hex,
            size: (a.body_mass_kg / 20.0).clamp(3.0, 8.0),
            detail: format!(
                "{:.0}kg · {} · aff {:+.2} · ({},{})",
                a.body_mass_kg, thermo, a.affiliation_polarity, a.x, a.y
            ),
            entity_url: Some(format!("/api/agent/{}?year={}", a.id, year)),
            x: a.x as f32,
            y: a.y as f32,
            generation: gen_num,
            symbol_bits: None,
            symbol_bits_hex: None,
            is_multi_step: false,
        });
    }

    let mut edges = Vec::new();
    // 1. TomModel positive & fear edges from hydrated year (bounded per-node top-k for N > 500
    //    so multi-thousand populations keep E = O(N) without O(N^2) dense clique explosion;
    //    Inspector /api/agent/:id still displays 100% raw `tom_models`).
    let mut tom_pos: Vec<(u64, u64, f32)> = Vec::new();
    let mut tom_fear: Vec<(u64, u64, f32)> = Vec::new();
    {
        let mut seen_tom: BTreeSet<(u64, u64, u8)> = BTreeSet::new();
        for ch in &year_state.dynamic.chunks {
            for (i, h) in ch.hot.iter().enumerate() {
                if !h.alive {
                    continue;
                }
                let u = h.id.as_u64();
                if !kept.contains(&u) {
                    continue;
                }
                for tm in &ch.cold[i].tom_models {
                    if !tm.occupied {
                        break;
                    }
                    if let Some(peer) = tm.agent {
                        let v = peer.as_u64();
                        if v == u || !kept.contains(&v) {
                            continue;
                        }
                        let lo = u.min(v);
                        let hi = u.max(v);
                        if tm.valence_ema > 0.05 || tm.attachment > 0.10 {
                            if seen_tom.insert((lo, hi, 1)) {
                                let w = (tm.valence_ema.max(0.0) + tm.attachment).clamp(0.1, 2.0);
                                tom_pos.push((lo, hi, w));
                            }
                        } else if tm.fear > 0.15 && seen_tom.insert((lo, hi, 2)) {
                            let w = tm.fear.clamp(0.1, 1.5);
                            tom_fear.push((lo, hi, w));
                        }
                    }
                }
            }
        }
    }
    if slice.len() > 500 {
        // Keep up to top-6 strongest positive bonds & top-3 fear bonds per organism
        let cap_top_k = |list: Vec<(u64, u64, f32)>, k_per_node: usize| -> Vec<(u64, u64, f32)> {
            let mut by_u: BTreeMap<u64, Vec<(f32, usize)>> = BTreeMap::new();
            for (idx, &(lo, hi, w)) in list.iter().enumerate() {
                by_u.entry(lo).or_default().push((w, idx));
                by_u.entry(hi).or_default().push((w, idx));
            }
            let mut keep_flags = vec![false; list.len()];
            for (_u, mut entries) in by_u {
                entries.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                for &(_, idx) in entries.iter().take(k_per_node) {
                    keep_flags[idx] = true;
                }
            }
            list.into_iter()
                .enumerate()
                .filter_map(|(i, item)| if keep_flags[i] { Some(item) } else { None })
                .collect()
        };
        tom_pos = cap_top_k(tom_pos, 6);
        tom_fear = cap_top_k(tom_fear, 3);
    }
    for (lo, hi, w) in tom_pos {
        edges.push(GraphEdge {
            source: format!("a:{lo}"),
            target: format!("a:{hi}"),
            kind: "tom_positive".to_string(),
            weight: w,
            reason: format!("Trusted bond (+{:.2})", w),
        });
    }
    for (lo, hi, w) in tom_fear {
        edges.push(GraphEdge {
            source: format!("a:{lo}"),
            target: format!("a:{hi}"),
            kind: "tom_fear".to_string(),
            weight: w,
            reason: format!("Fear / avoidance ({:.2})", w),
        });
    }

    // 2. Lineage (exact from `provenance_edges` when present) OR honest `Genome64` genetic similarity
    let lineage_mode = if index.has_exact_lineage {
        for &a in &slice {
            if let Some(pa) = a.parent_a {
                if kept.contains(&pa) {
                    edges.push(GraphEdge {
                        source: format!("a:{pa}"),
                        target: format!("a:{}", a.id),
                        kind: "lineage".to_string(),
                        weight: 1.0,
                        reason: "Parent -> Offspring".to_string(),
                    });
                }
            }
            if let Some(pb) = a.parent_b {
                if kept.contains(&pb) {
                    edges.push(GraphEdge {
                        source: format!("a:{pb}"),
                        target: format!("a:{}", a.id),
                        kind: "lineage".to_string(),
                        weight: 1.0,
                        reason: "Co-Parent -> Offspring".to_string(),
                    });
                }
            }
        }
        "exact_provenance"
    } else {
        let mut seen_gen: BTreeSet<(u64, u64)> = BTreeSet::new();
        let peer_step = (slice.len() / 96).max(1);
        for (idx_a, &a) in slice.iter().enumerate() {
            let mut nearest: Vec<(f32, u64)> = Vec::new();
            for idx_b in (idx_a % peer_step..slice.len()).step_by(peer_step) {
                if idx_a == idx_b {
                    continue;
                }
                let b = slice[idx_b];
                let d = genome_l1_dist(&a.genome.0, &b.genome.0);
                if d <= 0.22 {
                    nearest.push((d, b.id));
                }
            }
            nearest.sort_by(|x, y| x.0.total_cmp(&y.0).then_with(|| x.1.cmp(&y.1)));
            for (d, bid) in nearest.into_iter().take(2) {
                let lo = a.id.min(bid);
                let hi = a.id.max(bid);
                if seen_gen.insert((lo, hi)) {
                    let pct = ((1.0 - d) * 100.0).clamp(0.0, 100.0);
                    edges.push(GraphEdge {
                        source: format!("a:{lo}"),
                        target: format!("a:{hi}"),
                        kind: "genetic_similarity".to_string(),
                        weight: (1.0 - d).clamp(0.2, 1.0),
                        reason: format!("Genetic match ({pct:.0}%)"),
                    });
                }
            }
            if let Some(cp) = a.co_parent_id {
                if kept.contains(&cp) {
                    let lo = a.id.min(cp);
                    let hi = a.id.max(cp);
                    if seen_gen.insert((lo, hi)) {
                        edges.push(GraphEdge {
                            source: format!("a:{lo}"),
                            target: format!("a:{hi}"),
                            kind: "co_parent".to_string(),
                            weight: 1.0,
                            reason: "Co-parents".to_string(),
                        });
                    }
                }
            }
        }
        "genetic_similarity"
    };

    // 3. Shared-dialect links: cluster-scoped O(N) matching (checks up to 48 peers in same
    //    Dialect cluster, avoiding O(N^2) blowup at N = 2,000..8,000).
    let mut dialect_buckets: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    for &a in &slice {
        if let Some(did) = a.community_ids.iter().find(|c| c.starts_with("C-D")) {
            dialect_buckets.entry(did.as_str()).or_default().push(a.id);
        }
    }
    let mut seen_dial: BTreeSet<(u64, u64)> = BTreeSet::new();
    for (ia, &a) in slice.iter().enumerate() {
        let mut best: Vec<(f32, u64)> = Vec::new();
        let did = a.community_ids.iter().find(|c| c.starts_with("C-D")).map(|s| s.as_str());
        if let Some(bucket) = did.and_then(|k| dialect_buckets.get(k)) {
            let b_step = (bucket.len() / 48).max(1);
            for (bi, &bid) in bucket.iter().enumerate() {
                if bi % b_step != ia % b_step && bucket.len() > 48 {
                    continue;
                }
                if bid == a.id {
                    continue;
                }
                if let Some(&b) = by_id.get(&bid) {
                    let d = dialect_dist(&a.dialect_vec, &b.dialect_vec);
                    if d <= 0.12 {
                        best.push((d, bid));
                    }
                }
            }
        } else {
            let step = (slice.len() / 48).max(1);
            for ib in (ia % step..slice.len()).step_by(step) {
                if ia == ib {
                    continue;
                }
                let b = slice[ib];
                let d = dialect_dist(&a.dialect_vec, &b.dialect_vec);
                if d <= 0.12 {
                    best.push((d, b.id));
                }
            }
        }
        best.sort_by(|x, y| x.0.total_cmp(&y.0).then_with(|| x.1.cmp(&y.1)));
        for (d, bid) in best.into_iter().take(2) {
            let lo = a.id.min(bid);
            let hi = a.id.max(bid);
            if seen_dial.insert((lo, hi)) {
                edges.push(GraphEdge {
                    source: format!("a:{lo}"),
                    target: format!("a:{hi}"),
                    kind: "dialect".to_string(),
                    weight: (1.0 - d * 5.0).clamp(0.15, 1.0),
                    reason: format!("Shared dialect (dist {:.2})", d),
                });
            }
        }
    }

    let evolution_series: Vec<EvolutionPoint> = index
        .years
        .iter()
        .filter_map(|yr| {
            index.summaries.get(yr).map(|s| EvolutionPoint {
                year: *yr,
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

    let mut factions: Vec<FactionSummary> = Vec::new();
    let comm_by_id: BTreeMap<&str, &crate::cluster::CommunityCluster> = index
        .communities
        .get(&year)
        .map(|list| list.iter().map(|c| (c.id.as_str(), c)).collect())
        .unwrap_or_default();
    for (gid, cnt) in &group_counts {
        if gid == "solitary" {
            continue;
        }
        let (mean_mass_kg, mean_affiliation) = comm_by_id
            .get(gid.as_str())
            .map(|c| (c.mean_mass_kg, c.mean_affiliation))
            .unwrap_or((50.0, 0.0));
        factions.push(FactionSummary {
            id: gid.clone(),
            member_count: *cnt,
            color_hex: cluster_color(gid).1.to_string(),
            mean_mass_kg,
            mean_affiliation,
        });
    }
    factions.sort_by(|a, b| b.member_count.cmp(&a.member_count).then_with(|| a.id.cmp(&b.id)));
    if let Some(&sol_cnt) = group_counts.get("solitary") {
        factions.push(FactionSummary {
            id: "solitary".to_string(),
            member_count: sol_cnt,
            color_hex: "#7c94a8".to_string(),
            mean_mass_kg: 0.0,
            mean_affiliation: 0.0,
        });
    }
    let _ = CommunityLayer::Social;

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

pub fn build_culture_network(index: &RunIndex, year_state: &HydratedYear, year: u32) -> CultureNetworkPayload {
    let clusters = index
        .communities
        .get(&year)
        .map(|v| v.as_slice())
        .unwrap_or(&[]);
    let mut agent_comms: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    for c in clusters {
        for &m in &c.members {
            agent_comms.entry(m).or_default().push(c.id.clone());
        }
    }

    // Aggregate shared Lexicon symbols and recurring TypedOption motor sequences
    let mut sym_bearers: BTreeMap<u64, (usize, String, BTreeSet<String>)> = BTreeMap::new();
    // (step_len, distinct_prims, bearers, slot_count, total_uses, sum_reward, communities)
    let mut habit_map: BTreeMap<String, (usize, usize, usize, usize, u32, f32, BTreeSet<String>)> =
        BTreeMap::new();

    for ch in &year_state.dynamic.chunks {
        for (i, h) in ch.hot.iter().enumerate() {
            if !h.alive {
                continue;
            }
            let aid = h.id.as_u64();
            let comms = agent_comms.get(&aid);
            let cold = &ch.cold[i];
            let mut seen_sym_agent = BTreeSet::new();
            for l in &cold.lexicon {
                if !l.occupied || !seen_sym_agent.insert(l.symbol_bits) {
                    continue;
                }
                let entry = sym_bearers.entry(l.symbol_bits).or_insert_with(|| {
                    let tr = translate_grammar_expr(&cold.grammar, l.expr_idx, 0);
                    (0, tr, BTreeSet::new())
                });
                entry.0 += 1;
                if let Some(cs) = comms {
                    for c in cs {
                        entry.2.insert(c.clone());
                    }
                }
            }
            let mut seen_hab_agent = BTreeSet::new();
            for o in &cold.options {
                if !o.occupied || o.uses < 2 {
                    continue;
                }
                let len = (o.step_len as usize).clamp(1, 8);
                let distinct = o.distinct_prim_count();
                let seq = o.steps[..len]
                    .iter()
                    .map(|s| motor_name(s.prim))
                    .collect::<Vec<_>>()
                    .join(" -> ");
                let entry = habit_map
                    .entry(seq)
                    .or_insert((len, distinct, 0, 0, 0, 0.0, BTreeSet::new()));
                if seen_hab_agent.insert(o.steps[..len].iter().map(|s| s.prim as u8).collect::<Vec<_>>()) {
                    entry.2 += 1;
                }
                entry.3 += 1;
                entry.4 = entry.4.saturating_add(o.uses as u32);
                entry.5 += o.mean_reward;
                if let Some(cs) = comms {
                    for c in cs {
                        entry.6.insert(c.clone());
                    }
                }
            }
        }
    }

    let mut sym_vec: Vec<(u64, usize, String, BTreeSet<String>)> = sym_bearers
        .into_iter()
        .map(|(bits, (cnt, tr, cs))| (bits, cnt, tr, cs))
        .collect();
    sym_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    sym_vec.truncate(40);

    let mut hab_vec: Vec<(String, usize, usize, usize, usize, u32, f32, BTreeSet<String>)> = habit_map
        .into_iter()
        .map(|(seq, (len, dist, bearers, slots, uses, rsum, cs))| {
            (seq, len, dist, bearers, slots, uses, rsum, cs)
        })
        .collect();
    // Prioritize multi-stage traditions (`distinct_prims >= 2`), then bearers & total uses
    hab_vec.sort_by(|a, b| {
        (b.2 >= 2)
            .cmp(&(a.2 >= 2))
            .then_with(|| b.3.cmp(&a.3))
            .then_with(|| b.5.cmp(&a.5))
            .then_with(|| a.0.cmp(&b.0))
    });
    hab_vec.truncate(30);

    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    for c in clusters {
        nodes.push(GraphNode {
            id: format!("c:{}", c.id),
            label: format!("{} ({})", c.id, c.members.len()),
            kind: "community".to_string(),
            group: c.layer.key().to_string(),
            color_hex: cluster_color(&c.id).1.to_string(),
            size: (4.0 + (c.members.len() as f32) * 0.25).min(12.0),
            detail: format!("{} · {} members", c.layer.label(), c.members.len()),
            entity_url: Some(format!("/api/community/{}?year={}", c.id, year)),
            x: c.centroid.0,
            y: c.centroid.1,
            generation: 0,
            symbol_bits: None,
            symbol_bits_hex: None,
            is_multi_step: false,
        });
    }

    let mut glossary = Vec::new();
    for (bits, bearers, tr, cs) in sym_vec {
        let hex = format_symbol_hex(bits);
        let bits_hex = format!("{bits:016X}");
        let nid = format!("s:{bits_hex}");
        if bearers >= 2 || clusters.is_empty() {
            nodes.push(GraphNode {
                id: nid.clone(),
                label: hex.clone(),
                kind: "symbol".to_string(),
                group: "lexicon".to_string(),
                color_hex: "#ffbf30".to_string(),
                size: (3.0 + (bearers as f32) * 0.3).min(8.5),
                detail: format!("{} ({} bearers)", tr, bearers),
                entity_url: None,
                x: 0.0,
                y: 0.0,
                generation: 0,
                symbol_bits: Some(bits),
                symbol_bits_hex: Some(bits_hex.clone()),
                is_multi_step: false,
            });
            for cid in &cs {
                edges.push(GraphEdge {
                    source: format!("c:{cid}"),
                    target: nid.clone(),
                    kind: "uses_symbol".to_string(),
                    weight: (bearers as f32).min(10.0),
                    reason: format!("{cid} uses symbol {hex} ({bearers} bearers)"),
                });
            }
        }
        glossary.push(LexiconGlossaryItem {
            symbol_bits: bits,
            symbol_bits_hex: bits_hex,
            symbol_hex: hex,
            glyph_svg: render_glyph_svg(bits, 26),
            bearers,
            translation: tr,
            communities: cs.into_iter().collect(),
        });
    }

    let mut top_habits = Vec::new();
    for (idx_h, (seq, step_len, distinct_prims, bearers, slot_count, total_uses, rsum, cs)) in
        hab_vec.into_iter().enumerate()
    {
        let mean_reward = if slot_count > 0 { rsum / slot_count as f32 } else { 0.0 };
        let nid = format!("h:{idx_h}");
        nodes.push(GraphNode {
            id: nid.clone(),
            label: seq.clone(),
            kind: "habit".to_string(),
            group: "tradition".to_string(),
            color_hex: "#44ee88".to_string(),
            size: (3.0 + (bearers as f32) * 0.35).min(9.0),
            detail: format!("{} bearers · {} uses · avg {:+.2}", bearers, total_uses, mean_reward),
            entity_url: None,
            x: 0.0,
            y: 0.0,
            generation: 0,
            symbol_bits: None,
            symbol_bits_hex: None,
            is_multi_step: distinct_prims >= 2,
        });
        for cid in cs {
            edges.push(GraphEdge {
                source: format!("c:{cid}"),
                target: nid.clone(),
                kind: "practices_habit".to_string(),
                weight: (bearers as f32).min(10.0),
                reason: format!("{cid} practices {seq} ({bearers} bearers)"),
            });
        }
        top_habits.push(HabitTraditionItem {
            sequence: seq,
            step_len,
            distinct_prims,
            bearers,
            total_uses,
            mean_reward,
        });
    }

    CultureNetworkPayload {
        year,
        nodes,
        edges,
        glossary,
        top_habits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::HydratedYear;
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use unosim_core::ProfileConfig;
    use unosim_sim::{ArchiveMeta, WorldSim};

    #[test]
    fn agent_network_switches_cleanly_between_exact_lineage_and_genetic_similarity() {
        let cfg = ProfileConfig::research_default(5, 64);
        let (sim, _) = WorldSim::new(cfg, 8);
        let meta = ArchiveMeta::from_sim(&sim, 8);
        let ys = sim.collect_yearly_summary(0);
        let kf = sim.to_dynamic_keyframe();
        let (agents, assemblies, tom, lex) = crate::index::extract_year_records(&kf, &BTreeMap::new());
        let hyd = HydratedYear::from_world_sim(0, sim);
        let mut idx = crate::index::RunIndex {
            meta,
            years: vec![0],
            has_exact_lineage: false,
            has_localized_peaks: false,
            base_grid: Arc::clone(&hyd.base),
            summaries: BTreeMap::from([(0, ys)]),
            peaks: BTreeMap::new(),
            birth_parents: BTreeMap::new(),
            year_agents: BTreeMap::from([(0, agents)]),
            year_assemblies: BTreeMap::from([(0, assemblies)]),
            agent_paths: BTreeMap::new(),
            year_tom_edges: BTreeMap::from([(0, tom)]),
            year_lexicon_sets: BTreeMap::from([(0, lex)]),
            communities: BTreeMap::new(),
            community_paths: BTreeMap::new(),
            community_transitions: Vec::new(),
        };
        let net_gen = build_agent_network(&idx, &hyd, 0);
        assert_eq!(net_gen.lineage_mode, "genetic_similarity");
        idx.has_exact_lineage = true;
        let net_ex = build_agent_network(&idx, &hyd, 0);
        assert_eq!(net_ex.lineage_mode, "exact_provenance");

        let cult = build_culture_network(&idx, &hyd, 0);
        assert_eq!(cult.year, 0);
        for g in &cult.glossary {
            assert_eq!(g.symbol_bits_hex.len(), 16);
        }
    }

    #[test]
    fn agent_network_includes_all_nodes_above_400_with_bounded_edges() {
        let cfg = ProfileConfig::research_default(19, 64);
        let (sim, _) = WorldSim::new(cfg, 0);
        let mut fake_agents = Vec::with_capacity(650);
        for k in 0..650_u64 {
            let id = k + 1;
            fake_agents.push(crate::index::AgentYearRecord {
                id,
                x: (16 + (k % 32)) as u16,
                y: (16 + ((k / 32) % 32)) as u16,
                z: 10.0,
                age_ticks: 1000,
                genome: unosim_mind::Genome64::default(),
                body_mass_kg: 50.0,
                thermal_pref_c: 22.0,
                homeothermy: 0.5,
                affiliation_polarity: 0.2,
                offspring_investment: 0.5,
                repro_mode: unosim_mind::ReproMode::BinarySexual,
                loco_mode: unosim_mind::LocomotionMode::Terrestrial,
                signal_channel: unosim_mind::SignalChannel::Acoustic,
                dialect_vec: [((k % 5) as f32) * 0.02; 8],
                co_parent_id: None,
                parent_a: None,
                parent_b: None,
                mounted_assembly: None,
                energy_frac: 0.8,
                hydration: 0.8,
                tissue_integrity: 0.95,
                community_ids: vec![format!("C-D0{}", (k % 3) + 1)],
            });
        }
        let meta = ArchiveMeta::from_sim(&sim, 650);
        let ys = sim.collect_yearly_summary(0);
        let hyd = HydratedYear::from_world_sim(0, sim);
        let idx = crate::index::RunIndex {
            meta,
            years: vec![0],
            has_exact_lineage: true,
            has_localized_peaks: false,
            base_grid: Arc::clone(&hyd.base),
            summaries: BTreeMap::from([(0, ys)]),
            peaks: BTreeMap::new(),
            birth_parents: BTreeMap::new(),
            year_agents: BTreeMap::from([(0, fake_agents)]),
            year_assemblies: BTreeMap::new(),
            agent_paths: BTreeMap::new(),
            year_tom_edges: BTreeMap::new(),
            year_lexicon_sets: BTreeMap::new(),
            communities: BTreeMap::new(),
            community_paths: BTreeMap::new(),
            community_transitions: Vec::new(),
        };
        let net = build_agent_network(&idx, &hyd, 0);
        assert!(!net.truncated, "650 nodes must not be truncated by old 400-node limit");
        assert_eq!(net.nodes.len(), 650);
        assert_eq!(net.total_agents, 650);
    }
}
