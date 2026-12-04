//! Deterministic Agent Network (`TomModel` + Lineage / Genetic Similarity + Dialect)
//! and Culture & Mind Network builders (`BTreeMap`-only).

use crate::index::RunIndex;
use crate::store::HydratedYear;
use crate::svg::render_glyph_svg;
use crate::translate::{motor_name, repro_label, translate_grammar_expr};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use unosim_core::math::sqrtf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub group: String,
    pub size: f32,
    pub detail: String,
    pub entity_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdge {
    pub source: String,
    pub target: String,
    pub kind: String,
    pub weight: f32,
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
pub struct AgentNetworkPayload {
    pub year: u32,
    pub lineage_mode: &'static str,
    pub truncated: bool,
    pub total_agents: usize,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub evolution_series: Vec<EvolutionPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LexiconGlossaryItem {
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
    let max_nodes = 400usize;
    let truncated = total_agents > max_nodes;
    let slice = &agents[..total_agents.min(max_nodes)];
    let kept: BTreeSet<u64> = slice.iter().map(|a| a.id).collect();

    let mut nodes = Vec::with_capacity(slice.len());
    for a in slice {
        let group = a
            .community_ids
            .first()
            .cloned()
            .unwrap_or_else(|| "solitary".to_string());
        nodes.push(GraphNode {
            id: format!("a:{}", a.id),
            label: format!("#{}", a.id),
            kind: repro_label(a.repro_mode).to_string(),
            group,
            size: (a.body_mass_kg / 20.0).clamp(2.5, 8.0),
            detail: format!(
                "{:.1}kg endo={:.2} aff={:+.2} ({},{})",
                a.body_mass_kg, a.homeothermy, a.affiliation_polarity, a.x, a.y
            ),
            entity_url: Some(format!("/partial/agent/{}?year={}", a.id, year)),
        });
    }

    let mut edges = Vec::new();
    // 1. TomModel positive & fear edges from hydrated year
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
                            edges.push(GraphEdge {
                                source: format!("a:{lo}"),
                                target: format!("a:{hi}"),
                                kind: "tom_positive".to_string(),
                                weight: (tm.valence_ema.max(0.0) + tm.attachment).clamp(0.1, 2.0),
                            });
                        }
                    } else if tm.fear > 0.15 && seen_tom.insert((lo, hi, 2)) {
                        edges.push(GraphEdge {
                            source: format!("a:{lo}"),
                            target: format!("a:{hi}"),
                            kind: "tom_fear".to_string(),
                            weight: tm.fear.clamp(0.1, 1.5),
                        });
                    }
                }
            }
        }
    }

    // 2. Lineage (exact from `provenance_edges` when present) OR honest `Genome64` genetic similarity
    let lineage_mode = if index.has_exact_lineage {
        for a in slice {
            if let Some(pa) = a.parent_a {
                if kept.contains(&pa) {
                    edges.push(GraphEdge {
                        source: format!("a:{pa}"),
                        target: format!("a:{}", a.id),
                        kind: "lineage".to_string(),
                        weight: 1.0,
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
                    });
                }
            }
        }
        "exact_provenance"
    } else {
        let mut seen_gen: BTreeSet<(u64, u64)> = BTreeSet::new();
        for (idx_a, a) in slice.iter().enumerate() {
            let mut nearest: Vec<(f32, u64)> = Vec::new();
            for (idx_b, b) in slice.iter().enumerate() {
                if idx_a == idx_b {
                    continue;
                }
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
                    edges.push(GraphEdge {
                        source: format!("a:{lo}"),
                        target: format!("a:{hi}"),
                        kind: "genetic_similarity".to_string(),
                        weight: (1.0 - d).clamp(0.2, 1.0),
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
                        });
                    }
                }
            }
        }
        "genetic_similarity"
    };

    // 3. Shared-dialect links (top-2 closest dialect neighbors per agent within <= 0.12)
    let mut seen_dial: BTreeSet<(u64, u64)> = BTreeSet::new();
    for (ia, a) in slice.iter().enumerate() {
        let mut best: Vec<(f32, u64)> = Vec::new();
        for (ib, b) in slice.iter().enumerate() {
            if ia == ib {
                continue;
            }
            let d = dialect_dist(&a.dialect_vec, &b.dialect_vec);
            if d <= 0.12 {
                best.push((d, b.id));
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

    AgentNetworkPayload {
        year,
        lineage_mode,
        truncated,
        total_agents,
        nodes,
        edges,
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
    // (step_len, bearers, slot_count, total_uses, sum_reward, communities)
    let mut habit_map: BTreeMap<String, (usize, usize, usize, u32, f32, BTreeSet<String>)> =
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
                let seq = o.steps[..len]
                    .iter()
                    .map(|s| motor_name(s.prim))
                    .collect::<Vec<_>>()
                    .join(" → ");
                let entry = habit_map.entry(seq).or_insert((len, 0, 0, 0, 0.0, BTreeSet::new()));
                if seen_hab_agent.insert(o.steps[..len].iter().map(|s| s.prim as u8).collect::<Vec<_>>()) {
                    entry.1 += 1;
                }
                entry.2 += 1;
                entry.3 = entry.3.saturating_add(o.uses as u32);
                entry.4 += o.mean_reward;
                if let Some(cs) = comms {
                    for c in cs {
                        entry.5.insert(c.clone());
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

    let mut hab_vec: Vec<(String, usize, usize, usize, u32, f32, BTreeSet<String>)> = habit_map
        .into_iter()
        .map(|(seq, (len, bearers, slots, uses, rsum, cs))| (seq, len, bearers, slots, uses, rsum, cs))
        .collect();
    hab_vec.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.4.cmp(&a.4)).then_with(|| a.0.cmp(&b.0)));
    hab_vec.truncate(30);

    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    for c in clusters {
        nodes.push(GraphNode {
            id: format!("c:{}", c.id),
            label: format!("{} ({})", c.id, c.members.len()),
            kind: "community".to_string(),
            group: c.layer.key().to_string(),
            size: (3.5 + (c.members.len() as f32) * 0.25).min(12.0),
            detail: format!("{} · {} members", c.layer.label(), c.members.len()),
            entity_url: Some(format!("/partial/community/{}?year={}", c.id, year)),
        });
    }

    let mut glossary = Vec::new();
    for (bits, bearers, tr, cs) in sym_vec {
        let hex = format!("{:04X}", bits & 0xFFFF);
        let nid = format!("s:{bits:016X}");
        if bearers >= 2 || clusters.is_empty() {
            nodes.push(GraphNode {
                id: nid.clone(),
                label: format!("◈{hex}"),
                kind: "symbol".to_string(),
                group: "lexicon".to_string(),
                size: (2.5 + (bearers as f32) * 0.3).min(8.5),
                detail: format!("{} ({} bearers)", tr, bearers),
                entity_url: None,
            });
            for cid in &cs {
                edges.push(GraphEdge {
                    source: format!("c:{cid}"),
                    target: nid.clone(),
                    kind: "uses_symbol".to_string(),
                    weight: (bearers as f32).min(10.0),
                });
            }
        }
        glossary.push(LexiconGlossaryItem {
            symbol_hex: hex,
            glyph_svg: render_glyph_svg(bits, 26),
            bearers,
            translation: tr,
            communities: cs.into_iter().collect(),
        });
    }

    let mut top_habits = Vec::new();
    for (idx_h, (seq, step_len, bearers, slot_count, total_uses, rsum, cs)) in hab_vec.into_iter().enumerate() {
        let mean_reward = if slot_count > 0 { rsum / slot_count as f32 } else { 0.0 };
        let nid = format!("h:{idx_h}");
        nodes.push(GraphNode {
            id: nid.clone(),
            label: seq.clone(),
            kind: "habit".to_string(),
            group: "tradition".to_string(),
            size: (2.5 + (bearers as f32) * 0.35).min(9.0),
            detail: format!("{} bearers · {} uses", bearers, total_uses),
            entity_url: None,
        });
        for cid in cs {
            edges.push(GraphEdge {
                source: format!("c:{cid}"),
                target: nid.clone(),
                kind: "practices_habit".to_string(),
                weight: (bearers as f32).min(10.0),
            });
        }
        top_habits.push(HabitTraditionItem {
            sequence: seq,
            step_len,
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
    }
}
