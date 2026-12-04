//! Cross-year timeline index structures for `unosim-translate` (`BTreeMap`-only for determinism).

use crate::cluster::{ClusterTransition, CommunityCluster, cluster_year, track_communities_across_years};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use unosim_ca::{BaseTileStrata, CHUNK_DIM, DynamicTileState};
use unosim_mind::{Genome64, LocomotionMode, ReproMode, SignalChannel};
use unosim_sim::{ArchiveMeta, DynamicWorldKeyframe, YearlyPeakTelemetry, YearlySummary};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentYearRecord {
    pub id: u64,
    pub x: u16,
    pub y: u16,
    pub z: f32,
    pub age_ticks: u32,
    pub genome: Genome64,
    pub body_mass_kg: f32,
    pub thermal_pref_c: f32,
    pub homeothermy: f32,
    pub affiliation_polarity: f32,
    pub offspring_investment: f32,
    pub repro_mode: ReproMode,
    pub loco_mode: LocomotionMode,
    pub signal_channel: SignalChannel,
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
pub struct AssemblyYearRecord {
    pub id: u64,
    pub x_m: f32,
    pub y_m: f32,
    pub z_m: f32,
    pub node_count: usize,
    pub total_mass_kg: f32,
    pub max_temp_c: f32,
    pub open_circuit_emf_v: f32,
    pub has_hollow: bool,
    pub has_fluid: bool,
}

#[derive(Debug, Clone)]
pub struct RunIndex {
    pub meta: ArchiveMeta,
    pub years: Vec<u32>,
    pub has_exact_lineage: bool,
    pub has_localized_peaks: bool,
    pub base_grid: Arc<Vec<BaseTileStrata>>,
    pub summaries: BTreeMap<u32, YearlySummary>,
    pub peaks: BTreeMap<u32, YearlyPeakTelemetry>,
    pub birth_parents: BTreeMap<u64, (u64, Option<u64>)>,
    pub year_agents: BTreeMap<u32, Vec<AgentYearRecord>>,
    pub year_assemblies: BTreeMap<u32, Vec<AssemblyYearRecord>>,
    pub agent_paths: BTreeMap<u64, Vec<(u32, u16, u16)>>,
    pub year_tom_edges: BTreeMap<u32, Vec<(u64, u64, f32)>>,
    pub year_lexicon_sets: BTreeMap<u32, BTreeMap<u64, BTreeSet<u64>>>,
    pub communities: BTreeMap<u32, Vec<CommunityCluster>>,
    pub community_paths: BTreeMap<String, Vec<(u32, f32, f32, usize)>>,
    pub community_transitions: Vec<ClusterTransition>,
}

impl RunIndex {
    pub fn compute_communities(&mut self) {
        let mut by_year: BTreeMap<u32, Vec<CommunityCluster>> = BTreeMap::new();
        let empty_edges: Vec<(u64, u64, f32)> = Vec::new();
        let empty_lex: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
        for &yr in &self.years {
            let agents = self.year_agents.get(&yr).map(|v| v.as_slice()).unwrap_or(&[]);
            let edges = self.year_tom_edges.get(&yr).unwrap_or(&empty_edges);
            let lex = self.year_lexicon_sets.get(&yr).unwrap_or(&empty_lex);
            by_year.insert(yr, cluster_year(yr, agents, edges, lex));
        }
        let (paths, transitions) = track_communities_across_years(&mut by_year, &self.year_agents);
        // Back-populate assigned community IDs onto each `AgentYearRecord`
        for (&yr, clusters) in &by_year {
            if let Some(agents) = self.year_agents.get_mut(&yr) {
                let mut membership: BTreeMap<u64, Vec<String>> = BTreeMap::new();
                for c in clusters {
                    for &mid in &c.members {
                        membership.entry(mid).or_default().push(c.id.clone());
                    }
                }
                for a in agents.iter_mut() {
                    a.community_ids = membership.remove(&a.id).unwrap_or_default();
                }
            }
        }
        self.communities = by_year;
        self.community_paths = paths;
        self.community_transitions = transitions;
    }
    pub fn latest_year(&self) -> u32 {
        self.years.last().copied().unwrap_or(0)
    }

    pub fn dynamic_tile<'a>(
        active_chunks: &'a [Option<unosim_ca::ActiveChunk>],
        width: u16,
        x: u16,
        y: u16,
    ) -> Option<&'a DynamicTileState> {
        let chunks_x = (width as usize) / CHUNK_DIM;
        let cx = (x as usize) / CHUNK_DIM;
        let cy = (y as usize) / CHUNK_DIM;
        let c_idx = cy * chunks_x + cx;
        let li = ((y as usize) % CHUNK_DIM) * CHUNK_DIM + ((x as usize) % CHUNK_DIM);
        active_chunks.get(c_idx).and_then(|o| o.as_ref()).map(|ch| &ch.tiles[li])
    }
}

/// Extract deterministic, sorted per-year lightweight records from a `DynamicWorldKeyframe`.
pub fn extract_year_records(
    kf: &DynamicWorldKeyframe,
    birth_parents: &BTreeMap<u64, (u64, Option<u64>)>,
) -> (
    Vec<AgentYearRecord>,
    Vec<AssemblyYearRecord>,
    Vec<(u64, u64, f32)>,
    BTreeMap<u64, BTreeSet<u64>>,
) {
    let mut agents = Vec::new();
    let mut tom_map: BTreeMap<(u64, u64), f32> = BTreeMap::new();
    let mut lex_sets: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();

    for ch in &kf.chunks {
        for (i, h) in ch.hot.iter().enumerate() {
            if !h.alive {
                continue;
            }
            let c = &ch.cold[i];
            let g = &c.genome;
            let id = h.id.as_u64();
            let (parent_a, parent_b) = birth_parents
                .get(&id)
                .map(|&(pa, pb)| (Some(pa), pb))
                .unwrap_or((None, None));
            let cap = g.energy_capacity_kcal().max(1.0);
            agents.push(AgentYearRecord {
                id,
                x: h.x,
                y: h.y,
                z: h.z,
                age_ticks: h.age_ticks,
                genome: *g,
                body_mass_kg: g.body_mass_kg(),
                thermal_pref_c: g.thermal_pref_c(),
                homeothermy: g.thermoregulation_homeothermy(),
                affiliation_polarity: g.affiliation_polarity(),
                offspring_investment: g.offspring_investment(),
                repro_mode: g.repro_mode(),
                loco_mode: g.locomotion_mode(),
                signal_channel: g.preferred_signal_channel(),
                dialect_vec: c.dialect_vec,
                co_parent_id: c.co_parent_id.map(|p| p.as_u64()),
                parent_a,
                parent_b,
                mounted_assembly: h.mounted_assembly.map(|a| a.as_u64()),
                energy_frac: (h.energy_kcal / cap).clamp(0.0, 1.5),
                hydration: h.hydration,
                tissue_integrity: h.tissue_integrity,
                community_ids: Vec::new(),
            });
            for tm in &c.tom_models {
                if !tm.occupied {
                    break;
                }
                if let Some(peer) = tm.agent {
                    if tm.valence_ema > 0.05 || tm.attachment > 0.10 {
                        let pid = peer.as_u64();
                        if pid != id {
                            let key = if id < pid { (id, pid) } else { (pid, id) };
                            let w = tm.valence_ema.max(0.0) + tm.attachment;
                            let e = tom_map.entry(key).or_insert(0.0);
                            if w > *e {
                                *e = w;
                            }
                        }
                    }
                }
            }
            let mut lset = BTreeSet::new();
            for l in &c.lexicon {
                if l.occupied {
                    lset.insert(l.symbol_bits);
                }
            }
            if !lset.is_empty() {
                lex_sets.insert(id, lset);
            }
        }
    }
    agents.sort_by_key(|a| a.id);

    let alive_ids: BTreeSet<u64> = agents.iter().map(|a| a.id).collect();
    let tom_edges: Vec<(u64, u64, f32)> = tom_map
        .into_iter()
        .filter(|((a, b), _)| alive_ids.contains(a) && alive_ids.contains(b))
        .map(|((a, b), w)| (a, b, w))
        .collect();

    let mut assemblies = Vec::new();
    for (aid, asm) in kf.assemblies.iter() {
        let max_t = asm
            .nodes
            .iter()
            .map(|n| n.temp_k - 273.15)
            .fold(f32::NEG_INFINITY, f32::max);
        let has_hollow = asm
            .nodes
            .iter()
            .any(|n| n.geom.hollowness > 0.35 && n.geom.porosity < 0.15);
        let has_fluid = asm.nodes.iter().any(|n| n.cavity_fluid.total_grams() > 1.0);
        assemblies.push(AssemblyYearRecord {
            id: aid.as_u64(),
            x_m: asm.x_m,
            y_m: asm.y_m,
            z_m: asm.z_m,
            node_count: asm.nodes.len(),
            total_mass_kg: asm.cache.total_mass_kg,
            max_temp_c: if max_t.is_finite() { max_t } else { 20.0 },
            open_circuit_emf_v: asm.cache.open_circuit_emf_v,
            has_hollow,
            has_fluid,
        });
    }
    assemblies.sort_by_key(|a| a.id);

    (agents, assemblies, tom_edges, lex_sets)
}
