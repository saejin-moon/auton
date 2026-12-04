//! Deterministic, non-Westphalian overlapping communal clustering (`social`, `dialect`, `spatial`)
//! with padded soft contour hulls and cross-year community identity/split/merge tracking.

use crate::index::AgentYearRecord;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use unosim_core::TICKS_PER_YEAR;
use unosim_core::math::{cosf, sinf, sqrtf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CommunityLayer {
    Social,
    Dialect,
    Spatial,
}

impl CommunityLayer {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Social => "C-S",
            Self::Dialect => "C-D",
            Self::Spatial => "C-P",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Social => "social",
            Self::Dialect => "dialect",
            Self::Spatial => "spatial",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Social => "Social-Bond Cluster",
            Self::Dialect => "Dialect / Cultural Cluster",
            Self::Spatial => "Spatial Co-Habitation Cluster",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommunityCluster {
    pub id: String,
    pub layer: CommunityLayer,
    pub year: u32,
    pub members: Vec<u64>,
    pub centroid: (f32, f32),
    pub hull: Vec<(f32, f32)>,
    pub mean_mass_kg: f32,
    pub mean_homeothermy: f32,
    pub mean_affiliation: f32,
    pub repro_counts: [u32; 4],
    pub parent_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ClusterTransition {
    Split {
        year: u32,
        layer: CommunityLayer,
        parent_id: String,
        child_ids: Vec<String>,
    },
    Merge {
        year: u32,
        layer: CommunityLayer,
        parent_ids: Vec<String>,
        child_id: String,
    },
}

fn dialect_dist(a: &[f32; 8], b: &[f32; 8]) -> f32 {
    let mut sq = 0.0_f32;
    for k in 0..8 {
        let d = a[k] - b[k];
        sq += d * d;
    }
    sqrtf(sq)
}

fn lexicon_jaccard(a: Option<&BTreeSet<u64>>, b: Option<&BTreeSet<u64>>) -> f32 {
    let (Some(sa), Some(sb)) = (a, b) else {
        return 0.0;
    };
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    let inter = sa.intersection(sb).count() as f32;
    let uni = sa.union(sb).count() as f32;
    if uni > 0.0 { inter / uni } else { 0.0 }
}

fn compute_padded_hull(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if pts.is_empty() {
        return Vec::new();
    }
    let mut cx = 0.0_f32;
    let mut cy = 0.0_f32;
    for &(x, y) in pts {
        cx += x;
        cy += y;
    }
    cx /= pts.len() as f32;
    cy /= pts.len() as f32;

    let mut uniq: Vec<(i32, i32)> = pts
        .iter()
        .map(|&(x, y)| ((x * 10.0) as i32, (y * 10.0) as i32))
        .collect();
    uniq.sort();
    uniq.dedup();
    let fpts: Vec<(f32, f32)> = uniq.into_iter().map(|(x, y)| (x as f32 / 10.0, y as f32 / 10.0)).collect();

    if fpts.len() <= 2 {
        let r = if fpts.len() == 2 {
            let dx = fpts[1].0 - fpts[0].0;
            let dy = fpts[1].1 - fpts[0].1;
            (0.5 * sqrtf(dx * dx + dy * dy) + 3.0).clamp(3.0, 20.0)
        } else {
            3.0
        };
        let mut ring = Vec::with_capacity(8);
        for k in 0..8 {
            let ang = (k as f32) * std::f32::consts::TAU / 8.0;
            ring.push((cx + r * cosf(ang), cy + r * sinf(ang)));
        }
        return ring;
    }

    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| -> f32 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower: Vec<(f32, f32)> = Vec::new();
    for &p in &fpts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<(f32, f32)> = Vec::new();
    for &p in fpts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    let mut hull = lower;
    hull.extend(upper);

    if hull.len() < 3 {
        let mut ring = Vec::with_capacity(8);
        for k in 0..8 {
            let ang = (k as f32) * std::f32::consts::TAU / 8.0;
            ring.push((cx + 3.0 * cosf(ang), cy + 3.0 * sinf(ang)));
        }
        return ring;
    }

    // Pad outward by 2.5 tiles from centroid so overlapping contours stay soft & legible
    for p in &mut hull {
        let dx = p.0 - cx;
        let dy = p.1 - cy;
        let len = sqrtf(dx * dx + dy * dy);
        if len > 1e-4 {
            p.0 += (dx / len) * 2.5;
            p.1 += (dy / len) * 2.5;
        }
    }
    hull
}

fn finalize_cluster(
    layer: CommunityLayer,
    year: u32,
    mut members: Vec<u64>,
    by_id: &BTreeMap<u64, &AgentYearRecord>,
) -> CommunityCluster {
    members.sort_unstable();
    let n = members.len().max(1) as f32;
    let mut cx = 0.0_f32;
    let mut cy = 0.0_f32;
    let mut mass = 0.0_f32;
    let mut endo = 0.0_f32;
    let mut aff = 0.0_f32;
    let mut repro = [0u32; 4];
    let mut pts = Vec::with_capacity(members.len());
    for &id in &members {
        if let Some(a) = by_id.get(&id) {
            cx += a.x as f32;
            cy += a.y as f32;
            mass += a.body_mass_kg;
            endo += a.homeothermy;
            aff += a.affiliation_polarity;
            repro[(a.repro_mode as usize) % 4] += 1;
            pts.push((a.x as f32, a.y as f32));
        }
    }
    let centroid = (cx / n, cy / n);
    let hull = compute_padded_hull(&pts);
    CommunityCluster {
        id: String::new(),
        layer,
        year,
        members,
        centroid,
        hull,
        mean_mass_kg: mass / n,
        mean_homeothermy: endo / n,
        mean_affiliation: aff / n,
        repro_counts: repro,
        parent_ids: Vec::new(),
    }
}

/// Compute all three overlapping non-Westphalian community layers (`Social`, `Dialect`, `Spatial`)
/// for one year deterministically.
pub fn cluster_year(
    year: u32,
    agents: &[AgentYearRecord],
    tom_edges: &[(u64, u64, f32)],
    lexicon_sets: &BTreeMap<u64, BTreeSet<u64>>,
) -> Vec<CommunityCluster> {
    if agents.len() < 2 {
        return Vec::new();
    }
    let by_id: BTreeMap<u64, &AgentYearRecord> = agents.iter().map(|a| (a.id, a)).collect();
    let mut out = Vec::new();

    // 1. Social-Bond Clusters: damped synchronous weighted label propagation (16 iters, min_size >= 2)
    {
        let mut adj: BTreeMap<u64, Vec<(u64, f32)>> = BTreeMap::new();
        for &(a, b, w) in tom_edges {
            if w > 0.0 && by_id.contains_key(&a) && by_id.contains_key(&b) {
                adj.entry(a).or_default().push((b, w));
                adj.entry(b).or_default().push((a, w));
            }
        }
        let mut labels: BTreeMap<u64, u64> = adj.keys().map(|&id| (id, id)).collect();
        let ordered_nodes: Vec<u64> = adj.keys().copied().collect();
        for _ in 0..16 {
            let mut changed = false;
            for &u in &ordered_nodes {
                let nbrs = &adj[&u];
                let mut score: BTreeMap<u64, f32> = BTreeMap::new();
                *score.entry(labels[&u]).or_insert(0.0) += 0.25;
                for &(v, w) in nbrs {
                    *score.entry(labels[&v]).or_insert(0.0) += w;
                }
                let mut best_lbl = labels[&u];
                let mut best_w = -1.0_f32;
                for (lbl, w) in score {
                    if w > best_w + 1e-6 || ((w - best_w).abs() <= 1e-6 && lbl < best_lbl) {
                        best_w = w;
                        best_lbl = lbl;
                    }
                }
                if best_lbl != labels[&u] {
                    labels.insert(u, best_lbl);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut groups: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for (u, lbl) in labels {
            groups.entry(lbl).or_default().push(u);
        }
        for (_, members) in groups {
            if members.len() >= 2 {
                out.push(finalize_cluster(CommunityLayer::Social, year, members, &by_id));
            }
        }
    }

    // 2. Dialect / Cultural Clusters: adaptive relative threshold + centroid/average-linkage
    //    agglomerative clustering (scales cleanly to n > 512 without AgentId-window slicing and
    //    resolves converged late-year sub-dialects without single-linkage chaining).
    {
        let n = agents.len();
        let mut sample_dists = Vec::new();
        let stride = (n / 32).max(1);
        for i in (0..n).step_by(stride) {
            for j in ((i + 1)..n).step_by(stride) {
                sample_dists.push(dialect_dist(&agents[i].dialect_vec, &agents[j].dialect_vec));
                if sample_dists.len() >= 512 {
                    break;
                }
            }
            if sample_dists.len() >= 512 {
                break;
            }
        }
        sample_dists.sort_by(|a, b| a.total_cmp(b));
        let median = if sample_dists.is_empty() {
            0.20
        } else {
            sample_dists[sample_dists.len() / 2]
        };
        let tau = (0.65 * median).clamp(0.005, 0.35);
        let seed_r = (tau * 0.45).max(0.003);

        struct ProtoCluster {
            sum_vec: [f32; 8],
            members: Vec<u64>,
            syms: BTreeSet<u64>,
        }
        impl ProtoCluster {
            fn centroid(&self) -> [f32; 8] {
                let inv = 1.0 / (self.members.len().max(1) as f32);
                let mut c = [0.0_f32; 8];
                for k in 0..8 {
                    c[k] = self.sum_vec[k] * inv;
                }
                c
            }
            fn add_agent(&mut self, a: &AgentYearRecord, syms: Option<&BTreeSet<u64>>) {
                for k in 0..8 {
                    self.sum_vec[k] += a.dialect_vec[k];
                }
                self.members.push(a.id);
                if let Some(s) = syms {
                    for &sym in s.iter().take(16) {
                        self.syms.insert(sym);
                    }
                }
            }
        }

        // Phase A: deterministic leader/centroid seeding across all agents in ascending AgentId order
        let mut protos: Vec<ProtoCluster> = Vec::new();
        for a in agents {
            let a_syms = lexicon_sets.get(&a.id);
            let mut best_idx: Option<usize> = None;
            let mut best_d = f32::MAX;
            for (pi, p) in protos.iter().enumerate() {
                let c = p.centroid();
                let d_dial = dialect_dist(&a.dialect_vec, &c);
                let jacc = lexicon_jaccard(a_syms, Some(&p.syms));
                let d_eff = d_dial * (1.0 - 0.35 * jacc);
                if d_eff < best_d {
                    best_d = d_eff;
                    best_idx = Some(pi);
                }
            }
            if let Some(pi) = best_idx {
                if best_d <= seed_r || protos.len() >= 192 {
                    protos[pi].add_agent(a, a_syms);
                    continue;
                }
            }
            let mut p = ProtoCluster {
                sum_vec: [0.0; 8],
                members: Vec::new(),
                syms: BTreeSet::new(),
            };
            p.add_agent(a, a_syms);
            protos.push(p);
        }

        // Phase B: deterministic centroid/average-linkage agglomerative merging until min_dist > tau
        loop {
            let m = protos.len();
            if m <= 1 {
                break;
            }
            let centroids: Vec<[f32; 8]> = protos.iter().map(|p| p.centroid()).collect();
            let mut best_pair: Option<(usize, usize)> = None;
            let mut best_d = tau;
            for i in 0..m {
                for j in (i + 1)..m {
                    let d_dial = dialect_dist(&centroids[i], &centroids[j]);
                    if d_dial > tau * 1.6 {
                        continue;
                    }
                    let jacc = lexicon_jaccard(Some(&protos[i].syms), Some(&protos[j].syms));
                    let d_eff = d_dial * (1.0 - 0.35 * jacc);
                    if d_eff <= best_d {
                        if d_eff < best_d || best_pair.is_none() {
                            best_d = d_eff;
                            best_pair = Some((i, j));
                        }
                    }
                }
            }
            let Some((i, j)) = best_pair else {
                break;
            };
            let removed = protos.remove(j);
            let target = &mut protos[i];
            for k in 0..8 {
                target.sum_vec[k] += removed.sum_vec[k];
            }
            target.members.extend(removed.members);
            for sym in removed.syms {
                if target.syms.len() < 48 {
                    target.syms.insert(sym);
                }
            }
        }

        for mut p in protos {
            if p.members.len() >= 2 {
                p.members.sort_unstable();
                out.push(finalize_cluster(CommunityLayer::Dialect, year, p.members, &by_id));
            }
        }
    }

    // 3. Spatial Co-Habitation Hulls: deterministic DBSCAN (r <= 16 tiles, min_pts >= 2)
    {
        let n = agents.len();
        let r_sq = 16.0_f32 * 16.0_f32;
        let mut visited = vec![false; n];
        for i in 0..n {
            if visited[i] {
                continue;
            }
            let mut queue = vec![i];
            visited[i] = true;
            let mut comp = Vec::new();
            while let Some(u) = queue.pop() {
                comp.push(agents[u].id);
                let ux = agents[u].x as f32;
                let uy = agents[u].y as f32;
                for v in 0..n {
                    if visited[v] {
                        continue;
                    }
                    let dx = agents[v].x as f32 - ux;
                    let dy = agents[v].y as f32 - uy;
                    if dx * dx + dy * dy <= r_sq {
                        visited[v] = true;
                        queue.push(v);
                    }
                }
            }
            if comp.len() >= 2 {
                out.push(finalize_cluster(CommunityLayer::Spatial, year, comp, &by_id));
            }
        }
    }

    // Canonical ordering: by layer, then descending size, then lowest member ID
    out.sort_by(|a, b| {
        a.layer
            .cmp(&b.layer)
            .then_with(|| b.members.len().cmp(&a.members.len()))
            .then_with(|| a.members.first().cmp(&b.members.first()))
    });
    out
}

/// Match clusters across consecutive years by member Jaccard `>= 0.25` (with `<= 16`-tile centroid
/// fallback when `> 50%` of members are newly born `< 1 year`), assigning stable canonical IDs
/// (`C-S01`, `C-D01`, `C-P01`), building cross-year centroid paths, and emitting `Split`/`Merge` events.
pub fn track_communities_across_years(
    by_year: &mut BTreeMap<u32, Vec<CommunityCluster>>,
    agents_by_year: &BTreeMap<u32, Vec<AgentYearRecord>>,
) -> (BTreeMap<String, Vec<(u32, f32, f32, usize)>>, Vec<ClusterTransition>) {
    let mut next_seq: BTreeMap<CommunityLayer, u32> = BTreeMap::from([
        (CommunityLayer::Social, 1),
        (CommunityLayer::Dialect, 1),
        (CommunityLayer::Spatial, 1),
    ]);
    let mut paths: BTreeMap<String, Vec<(u32, f32, f32, usize)>> = BTreeMap::new();
    let mut transitions: Vec<ClusterTransition> = Vec::new();
    let mut prev_year_clusters: Vec<CommunityCluster> = Vec::new();

    let years: Vec<u32> = by_year.keys().copied().collect();
    for yr in years {
        let newborn_ids: BTreeSet<u64> = agents_by_year
            .get(&yr)
            .map(|list| {
                list.iter()
                    .filter(|a| (a.age_ticks as u64) < TICKS_PER_YEAR)
                    .map(|a| a.id)
                    .collect()
            })
            .unwrap_or_default();

        let clusters = by_year.get_mut(&yr).unwrap();
        let mut parent_to_children: BTreeMap<(CommunityLayer, String), Vec<String>> = BTreeMap::new();

        for c in clusters.iter_mut() {
            let cur_set: BTreeSet<u64> = c.members.iter().copied().collect();
            let newborn_frac = if c.members.is_empty() {
                0.0
            } else {
                c.members.iter().filter(|id| newborn_ids.contains(id)).count() as f32
                    / (c.members.len() as f32)
            };

            let mut matched_parents: Vec<(f32, String)> = Vec::new();
            for p in &prev_year_clusters {
                if p.layer != c.layer {
                    continue;
                }
                let p_set: BTreeSet<u64> = p.members.iter().copied().collect();
                let inter = cur_set.intersection(&p_set).count() as f32;
                let uni = cur_set.union(&p_set).count() as f32;
                let jacc = if uni > 0.0 { inter / uni } else { 0.0 };
                let dx = c.centroid.0 - p.centroid.0;
                let dy = c.centroid.1 - p.centroid.1;
                let dist = sqrtf(dx * dx + dy * dy);
                if jacc >= 0.25 {
                    matched_parents.push((jacc, p.id.clone()));
                } else if newborn_frac > 0.50 && dist <= 16.0 {
                    matched_parents.push((0.25 + (16.0 - dist) * 0.01, p.id.clone()));
                }
            }
            matched_parents.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            c.parent_ids = matched_parents.iter().map(|(_, id)| id.clone()).collect();
        }

        // First assign inherited IDs (if a parent maps to multiple children, largest child inherits ID;
        // others get fresh IDs and record a Split!)
        let mut claimed_parents: BTreeSet<String> = BTreeSet::new();
        for c in clusters.iter_mut() {
            let best_parent = c.parent_ids.first().cloned();
            if let Some(pid) = best_parent {
                if claimed_parents.insert(pid.clone()) {
                    c.id = pid;
                } else {
                    let seq = next_seq.get_mut(&c.layer).unwrap();
                    c.id = format!("{}{:02}", c.layer.prefix(), *seq);
                    *seq += 1;
                }
            } else {
                let seq = next_seq.get_mut(&c.layer).unwrap();
                c.id = format!("{}{:02}", c.layer.prefix(), *seq);
                *seq += 1;
            }

            for pid in &c.parent_ids {
                parent_to_children
                    .entry((c.layer, pid.clone()))
                    .or_default()
                    .push(c.id.clone());
            }
            if c.parent_ids.len() >= 2 {
                transitions.push(ClusterTransition::Merge {
                    year: yr,
                    layer: c.layer,
                    parent_ids: c.parent_ids.clone(),
                    child_id: c.id.clone(),
                });
            }
            paths
                .entry(c.id.clone())
                .or_default()
                .push((yr, c.centroid.0, c.centroid.1, c.members.len()));
        }

        for ((layer, pid), mut children) in parent_to_children {
            children.sort();
            children.dedup();
            if children.len() >= 2 {
                transitions.push(ClusterTransition::Split {
                    year: yr,
                    layer,
                    parent_id: pid,
                    child_ids: children,
                });
            }
        }

        prev_year_clusters = clusters.clone();
    }

    (paths, transitions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unosim_mind::{Genome64, LocomotionMode, ReproMode, SignalChannel};

    fn make_test_agent(id: u64, x: u16, y: u16, dialect_vec: [f32; 8]) -> AgentYearRecord {
        AgentYearRecord {
            id,
            x,
            y,
            z: 10.0,
            age_ticks: 100_000,
            genome: Genome64::default(),
            body_mass_kg: 50.0,
            thermal_pref_c: 22.0,
            homeothermy: 0.5,
            affiliation_polarity: 0.2,
            offspring_investment: 0.5,
            repro_mode: ReproMode::BinarySexual,
            loco_mode: LocomotionMode::Terrestrial,
            signal_channel: SignalChannel::Acoustic,
            dialect_vec,
            co_parent_id: None,
            parent_a: None,
            parent_b: None,
            mounted_assembly: None,
            energy_frac: 0.8,
            hydration: 0.8,
            tissue_integrity: 0.95,
            community_ids: Vec::new(),
        }
    }

    fn make_cluster(id: &str, layer: CommunityLayer, year: u32, members: Vec<u64>, centroid: (f32, f32)) -> CommunityCluster {
        CommunityCluster {
            id: id.to_string(),
            layer,
            year,
            members,
            centroid,
            hull: Vec::new(),
            mean_mass_kg: 50.0,
            mean_homeothermy: 0.5,
            mean_affiliation: 0.2,
            repro_counts: [0, 0, 0, 2],
            parent_ids: Vec::new(),
        }
    }

    #[test]
    fn sympatric_groups_on_same_tiles_produce_overlapping_non_westphalian_clusters() {
        let agents = vec![
            make_test_agent(1, 50, 50, [0.00, 0.00, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            make_test_agent(2, 51, 50, [0.01, 0.00, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            make_test_agent(3, 50, 51, [0.05, 0.05, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            make_test_agent(4, 51, 51, [0.06, 0.05, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            make_test_agent(5, 200, 200, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ];
        let tom_edges = vec![(1, 2, 0.5), (3, 4, 0.5)];
        let lex: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
        let clusters = cluster_year(1, &agents, &tom_edges, &lex);
        let social: Vec<_> = clusters.iter().filter(|c| c.layer == CommunityLayer::Social).collect();
        let dialect: Vec<_> = clusters.iter().filter(|c| c.layer == CommunityLayer::Dialect).collect();
        let spatial: Vec<_> = clusters.iter().filter(|c| c.layer == CommunityLayer::Spatial).collect();
        assert_eq!(social.len(), 2, "two sympatric social groups must stay distinct");
        assert!(dialect.len() >= 2, "adaptive dialect threshold must resolve converged 0.05-separated clusters");
        assert_eq!(spatial.len(), 1, "all 4 valley agents share one spatial co-habitation hull");
        assert!(!social.iter().any(|c| c.members.contains(&5)), "solitary agent #5 must remain unclustered");
    }

    #[test]
    fn empty_extinct_year_and_cross_year_split_are_deterministic() {
        assert!(cluster_year(5, &[], &[], &BTreeMap::new()).is_empty());
        let y1 = vec![make_cluster("tmp", CommunityLayer::Social, 1, vec![1, 2, 3, 4], (10.0, 10.0))];
        let y2 = vec![
            make_cluster("tmp", CommunityLayer::Social, 2, vec![1, 2], (8.0, 10.0)),
            make_cluster("tmp", CommunityLayer::Social, 2, vec![3, 4], (20.0, 10.0)),
        ];
        let mut map_a = BTreeMap::from([(1, y1.clone()), (2, y2.clone())]);
        let mut map_b = BTreeMap::from([(1, y1), (2, y2)]);
        let agents_empty = BTreeMap::new();
        let (paths_a, trans_a) = track_communities_across_years(&mut map_a, &agents_empty);
        let (paths_b, trans_b) = track_communities_across_years(&mut map_b, &agents_empty);
        assert_eq!(paths_a, paths_b);
        assert_eq!(trans_a.len(), 1);
        assert!(matches!(trans_a[0], ClusterTransition::Split { .. }));
        assert_eq!(trans_a.len(), trans_b.len());
    }

    #[test]
    fn converged_dialect_subgroups_and_large_n_do_not_collapse_or_fragment_by_id() {
        // 600 agents (> 512) interleaved across 3 tight converged sub-dialects separated by 0.03
        // (well below old tau floor 0.04) plus a few intermediate bridge agents.
        let centers = [
            [0.10_f32, 0.10, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            [0.13_f32, 0.10, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            [0.10_f32, 0.13, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        ];
        let mut agents = Vec::with_capacity(600);
        for i in 0..594_usize {
            let g = i % 3;
            let mut dv = centers[g];
            let jitter = ((i / 3) % 5) as f32 * 0.0005;
            dv[2] = jitter;
            agents.push(make_test_agent((i + 1) as u64, 50, 50, dv));
        }
        // Add 6 sparse bridge agents between group 0 and group 1 (single-linkage would chain them)
        for k in 0..6_usize {
            let t = (k as f32 + 1.0) / 7.0;
            let dv = [0.10 + 0.03 * t, 0.10, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            agents.push(make_test_agent((595 + k) as u64, 50, 50, dv));
        }
        let clusters = cluster_year(10, &agents, &[], &BTreeMap::new());
        let dialect: Vec<_> = clusters
            .iter()
            .filter(|c| c.layer == CommunityLayer::Dialect)
            .collect();
        // Expect 3 major sub-dialect clusters (not collapsed into 1 blob, not shattered by AgentId order)
        let major: Vec<_> = dialect.iter().filter(|c| c.members.len() >= 150).collect();
        assert_eq!(
            major.len(),
            3,
            "expected 3 coherent converged sub-dialects across 600 interleaved agents, got {:?}",
            dialect.iter().map(|c| c.members.len()).collect::<Vec<_>>()
        );
    }
}
