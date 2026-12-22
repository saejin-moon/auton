//! Overlapping non-Westphalian community clustering: deterministic Louvain modularity,
//! adaptive leader + agglomerative + Ward dialect consolidation, and core-point DBSCAN.

use crate::types::AgentYearRecord;
use auton_core::TICKS_PER_YEAR;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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
            Self::Social => "Social Association",
            Self::Dialect => "Dialect Zone",
            Self::Spatial => "Spatial Settlement",
        }
    }
}

/// High-contrast 12-hue cultural atlas palette.
pub const ATLAS_PALETTE: [([u8; 3], &str); 12] = [
    ([255, 190, 59], "#ffbe3b"),
    ([56, 217, 245], "#38d9f5"),
    ([255, 107, 107], "#ff6b6b"),
    ([105, 232, 107], "#69e86b"),
    ([206, 130, 255], "#ce82ff"),
    ([255, 153, 85], "#ff9955"),
    ([68, 229, 181], "#44e5b5"),
    ([255, 119, 187], "#ff77bb"),
    ([255, 230, 102], "#ffe666"),
    ([102, 163, 255], "#66a3ff"),
    ([184, 224, 75], "#b8e04b"),
    ([245, 110, 255], "#f56eff"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClusterConfig {
    pub social_gamma: f32,
    pub social_sub_gamma: f32,
    pub social_sub_threshold: usize,
    pub dialect_max_protos: usize,
    pub spatial_eps_dense: f32,
    pub spatial_min_pts_dense: usize,
    pub spatial_eps_sparse: f32,
    pub spatial_min_pts_sparse: usize,
    pub track_min_jaccard: f32,
    pub track_newborn_centroid_dist: f32,
}

impl Default for ClusterConfig {
    fn default() -> Self {
        Self {
            social_gamma: 1.15,
            social_sub_gamma: 1.85,
            social_sub_threshold: 80,
            dialect_max_protos: 192,
            spatial_eps_dense: 11.0,
            spatial_min_pts_dense: 4,
            spatial_eps_sparse: 16.0,
            spatial_min_pts_sparse: 2,
            track_min_jaccard: 0.25,
            track_newborn_centroid_dist: 16.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommunityCluster {
    pub id: String,
    pub layer: CommunityLayer,
    pub year: u32,
    pub members: Vec<u64>,
    pub centroid: (f32, f32),
    pub core_point: (f32, f32),
    pub hull: Vec<(f32, f32)>,
    pub mean_mass_kg: f32,
    pub mean_homeothermy: f32,
    pub mean_affiliation: f32,
    pub repro_counts: [u32; 4],
    pub parent_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Deterministic FNV-1a color mapping into `ATLAS_PALETTE`.
pub fn cluster_color(id: &str) -> ([u8; 3], &'static str) {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let idx = (hash as usize) % ATLAS_PALETTE.len();
    ATLAS_PALETTE[idx]
}

pub fn cluster_year(
    year: u32,
    agents: &[AgentYearRecord],
    tom_edges: &[(u64, u64, f32)],
    lexicon_sets: &BTreeMap<u64, BTreeSet<u64>>,
) -> Vec<CommunityCluster> {
    if agents.is_empty() {
        return Vec::new();
    }

    let cfg = ClusterConfig::default();
    let mut sorted_agents: Vec<&AgentYearRecord> = agents.iter().collect();
    sorted_agents.sort_by_key(|a| a.id);

    let agent_index: BTreeMap<u64, usize> = sorted_agents
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id, i))
        .collect();

    let mut out = Vec::new();

    // 1. Social communities (Louvain Phase 1 greedy modularity)
    let social_groups = cluster_social(&sorted_agents, &agent_index, tom_edges, &cfg);
    for (seq, members) in social_groups.into_iter().enumerate() {
        let id = format!("{}{:02}", CommunityLayer::Social.prefix(), seq + 1);
        out.push(build_cluster(
            id,
            CommunityLayer::Social,
            year,
            members,
            &sorted_agents,
            &agent_index,
        ));
    }

    // 2. Dialect zones (adaptive leader + agglomerative + Ward consolidation)
    let dialect_groups = cluster_dialect(&sorted_agents, lexicon_sets, &cfg);
    for (seq, members) in dialect_groups.into_iter().enumerate() {
        let id = format!("{}{:02}", CommunityLayer::Dialect.prefix(), seq + 1);
        out.push(build_cluster(
            id,
            CommunityLayer::Dialect,
            year,
            members,
            &sorted_agents,
            &agent_index,
        ));
    }

    // 3. Spatial settlements (grid-accelerated core-point DBSCAN)
    let spatial_groups = cluster_spatial(&sorted_agents, &cfg);
    for (seq, members) in spatial_groups.into_iter().enumerate() {
        let id = format!("{}{:02}", CommunityLayer::Spatial.prefix(), seq + 1);
        out.push(build_cluster(
            id,
            CommunityLayer::Spatial,
            year,
            members,
            &sorted_agents,
            &agent_index,
        ));
    }

    // Canonical ordering: layer ASC, member_count DESC, first_member_id ASC
    out.sort_by(|a, b| {
        a.layer
            .cmp(&b.layer)
            .then_with(|| b.members.len().cmp(&a.members.len()))
            .then_with(|| a.members.first().cmp(&b.members.first()))
    });

    out
}

fn build_cluster(
    id: String,
    layer: CommunityLayer,
    year: u32,
    mut members: Vec<u64>,
    sorted_agents: &[&AgentYearRecord],
    agent_index: &BTreeMap<u64, usize>,
) -> CommunityCluster {
    members.sort_unstable();
    members.dedup();

    let count = members.len().max(1) as f32;
    let mut sum_x = 0.0f32;
    let mut sum_y = 0.0f32;
    let mut sum_mass = 0.0f32;
    let mut sum_homeo = 0.0f32;
    let mut sum_aff = 0.0f32;
    let mut repro_counts = [0u32; 4];
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(members.len());

    for &mid in &members {
        if let Some(&idx) = agent_index.get(&mid) {
            let a = sorted_agents[idx];
            let px = f32::from(a.x);
            let py = f32::from(a.y);
            pts.push((px, py));
            sum_x += px;
            sum_y += py;
            sum_mass += a.body_mass_kg;
            sum_homeo += a.homeothermy;
            sum_aff += a.affiliation_polarity;
            let ridx = (a.repro_mode as usize).min(3);
            repro_counts[ridx] += 1;
        }
    }

    let centroid = (sum_x / count, sum_y / count);
    let core_point = find_medoid(&pts, centroid);
    let hull = padded_convex_hull(&pts, centroid, 2.5);

    CommunityCluster {
        id,
        layer,
        year,
        members,
        centroid,
        core_point,
        hull,
        mean_mass_kg: sum_mass / count,
        mean_homeothermy: sum_homeo / count,
        mean_affiliation: sum_aff / count,
        repro_counts,
        parent_ids: Vec::new(),
    }
}

fn find_medoid(pts: &[(f32, f32)], fallback: (f32, f32)) -> (f32, f32) {
    if pts.is_empty() {
        return fallback;
    }
    if pts.len() == 1 {
        return pts[0];
    }
    // Sample evenly if very large so medoid stays fast.
    let step = (pts.len() / 64).max(1);
    let mut best = pts[0];
    let mut best_dist = f32::INFINITY;
    for &(px, py) in pts.iter().step_by(step) {
        let mut total = 0.0f32;
        for &(qx, qy) in pts.iter().step_by(step) {
            let dx = px - qx;
            let dy = py - qy;
            total += (dx * dx + dy * dy).sqrt();
        }
        if total < best_dist {
            best_dist = total;
            best = (px, py);
        }
    }
    best
}

fn padded_convex_hull(pts: &[(f32, f32)], centroid: (f32, f32), pad: f32) -> Vec<(f32, f32)> {
    let mut unique: Vec<(f32, f32)> = Vec::new();
    for &p in pts {
        if !unique
            .iter()
            .any(|q| (p.0 - q.0).abs() < 1e-3 && (p.1 - q.1).abs() < 1e-3)
        {
            unique.push(p);
        }
    }

    if unique.len() <= 2 {
        let mut ring = Vec::with_capacity(8);
        for i in 0..8 {
            let angle = (i as f32) * core::f32::consts::TAU / 8.0;
            ring.push((centroid.0 + angle.cos() * pad, centroid.1 + angle.sin() * pad));
        }
        return ring;
    }

    unique.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));

    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| -> f32 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };

    let mut lower: Vec<(f32, f32)> = Vec::new();
    for &p in &unique {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }

    let mut upper: Vec<(f32, f32)> = Vec::new();
    for &p in unique.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }

    lower.pop();
    upper.pop();
    lower.extend(upper);

    if lower.len() < 3 {
        let mut ring = Vec::with_capacity(8);
        for i in 0..8 {
            let angle = (i as f32) * core::f32::consts::TAU / 8.0;
            ring.push((centroid.0 + angle.cos() * pad, centroid.1 + angle.sin() * pad));
        }
        return ring;
    }

    lower
        .into_iter()
        .map(|(px, py)| {
            let dx = px - centroid.0;
            let dy = py - centroid.1;
            let len = (dx * dx + dy * dy).sqrt();
            if len > 1e-4 {
                (px + dx / len * pad, py + dy / len * pad)
            } else {
                (px + pad, py)
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 1. Social clustering (deterministic Louvain Phase 1)
// ---------------------------------------------------------------------------

fn cluster_social(
    sorted_agents: &[&AgentYearRecord],
    agent_index: &BTreeMap<u64, usize>,
    tom_edges: &[(u64, u64, f32)],
    cfg: &ClusterConfig,
) -> Vec<Vec<u64>> {
    let n = sorted_agents.len();
    if n < 2 || tom_edges.is_empty() {
        return Vec::new();
    }

    // Symmetrize positive edges (valence > 0.05)
    let mut adj: Vec<BTreeMap<usize, f32>> = vec![BTreeMap::new(); n];
    for &(u, v, val) in tom_edges {
        if val <= 0.05 || u == v {
            continue;
        }
        if let (Some(&iu), Some(&iv)) = (agent_index.get(&u), agent_index.get(&v)) {
            let w = val.max(0.05);
            *adj[iu].entry(iv).or_insert(0.0) += w;
            *adj[iv].entry(iu).or_insert(0.0) += w;
        }
    }

    let nodes: Vec<usize> = (0..n).collect();
    let initial = louvain_phase1(&nodes, &adj, cfg.social_gamma);

    let mut result: Vec<Vec<u64>> = Vec::new();
    for comm in initial {
        if comm.len() < 2 {
            continue;
        }
        if n >= 100 && comm.len() > cfg.social_sub_threshold {
            let sub = louvain_phase1(&comm, &adj, cfg.social_sub_gamma);
            for sc in sub {
                if sc.len() >= 2 {
                    result.push(sc.into_iter().map(|i| sorted_agents[i].id).collect());
                }
            }
        } else {
            result.push(comm.into_iter().map(|i| sorted_agents[i].id).collect());
        }
    }

    // When a single small dense clique leaves every node a singleton under gamma > 1.0,
    // emit each connected component with at least 2 members so dense cliques are not dropped.
    if result.is_empty() {
        let mut visited = vec![false; n];
        for start in 0..n {
            if visited[start] || adj[start].is_empty() {
                continue;
            }
            let mut comp = Vec::new();
            let mut stack = vec![start];
            visited[start] = true;
            while let Some(u) = stack.pop() {
                comp.push(sorted_agents[u].id);
                for &v in adj[u].keys() {
                    if !visited[v] {
                        visited[v] = true;
                        stack.push(v);
                    }
                }
            }
            if comp.len() >= 2 {
                comp.sort_unstable();
                result.push(comp);
            }
        }
    }

    result.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.first().cmp(&b.first())));
    result
}

fn louvain_phase1(
    subset: &[usize],
    adj: &[BTreeMap<usize, f32>],
    gamma: f32,
) -> Vec<Vec<usize>> {
    let subset_set: BTreeSet<usize> = subset.iter().copied().collect();
    let mut deg: BTreeMap<usize, f32> = BTreeMap::new();
    let mut total_w = 0.0f32;
    for &u in subset {
        let mut d = 0.0f32;
        for (&v, &w) in &adj[u] {
            if subset_set.contains(&v) {
                d += w;
            }
        }
        deg.insert(u, d);
        total_w += d;
    }

    if total_w <= 1e-6 {
        return Vec::new();
    }

    let m2 = total_w; // sum of degrees = 2 * m
    let mut comm: BTreeMap<usize, usize> = subset.iter().map(|&u| (u, u)).collect();
    let mut comm_tot: BTreeMap<usize, f32> = deg.clone();

    for _iter in 0..16 {
        let mut moved = false;
        for &u in subset {
            let du = *deg.get(&u).unwrap_or(&0.0);
            if du <= 1e-6 {
                continue;
            }
            let cur_c = comm[&u];
            let mut k_in: BTreeMap<usize, f32> = BTreeMap::new();
            for (&v, &w) in &adj[u] {
                if subset_set.contains(&v) && v != u {
                    *k_in.entry(comm[&v]).or_insert(0.0) += w;
                }
            }
            if k_in.is_empty() {
                continue;
            }

            if let Some(tot) = comm_tot.get_mut(&cur_c) {
                *tot -= du;
            }

            let cur_in = *k_in.get(&cur_c).unwrap_or(&0.0);
            let cur_tot = *comm_tot.get(&cur_c).unwrap_or(&0.0);
            let mut best_c = cur_c;
            let mut best_gain = cur_in - gamma * (cur_tot * du) / m2;

            for (&cand_c, &cand_in) in &k_in {
                let cand_tot = *comm_tot.get(&cand_c).unwrap_or(&0.0);
                let gain = cand_in - gamma * (cand_tot * du) / m2;
                if gain > best_gain + 1e-6 || ((gain - best_gain).abs() <= 1e-6 && cand_c < best_c) {
                    best_gain = gain;
                    best_c = cand_c;
                }
            }

            comm.insert(u, best_c);
            *comm_tot.entry(best_c).or_insert(0.0) += du;
            if best_c != cur_c {
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }

    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &u in subset {
        groups.entry(comm[&u]).or_default().push(u);
    }
    let mut out: Vec<Vec<usize>> = groups.into_values().collect();
    for g in &mut out {
        g.sort_unstable();
    }
    out.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.first().cmp(&b.first())));
    out
}

// ---------------------------------------------------------------------------
// 2. Dialect clustering (adaptive leader + agglomerative + Ward)
// ---------------------------------------------------------------------------

fn dialect_dist(a: &[f32; 8], b: &[f32; 8]) -> f32 {
    let mut sum = 0.0f32;
    for i in 0..8 {
        let d = a[i] - b[i];
        sum += d * d;
    }
    sum.sqrt()
}

fn lex_jaccard(lex: &BTreeMap<u64, BTreeSet<u64>>, a: u64, b: u64) -> f32 {
    match (lex.get(&a), lex.get(&b)) {
        (Some(sa), Some(sb)) if !sa.is_empty() || !sb.is_empty() => {
            let inter = sa.intersection(sb).count() as f32;
            let union = sa.union(sb).count() as f32;
            if union > 0.0 { inter / union } else { 0.0 }
        }
        _ => 0.0,
    }
}

struct ProtoCluster {
    centroid: [f32; 8],
    members: Vec<usize>,
    rep_id: u64,
}

fn cluster_dialect(
    sorted_agents: &[&AgentYearRecord],
    lexicon_sets: &BTreeMap<u64, BTreeSet<u64>>,
    cfg: &ClusterConfig,
) -> Vec<Vec<u64>> {
    let n = sorted_agents.len();
    let min_size = if n >= 40 { 4 } else { 2 };
    if n < min_size {
        return Vec::new();
    }

    // Estimate median pairwise distance deterministically
    let sample_step = (n / 48).max(1);
    let sample: Vec<usize> = (0..n).step_by(sample_step).take(48).collect();
    let mut dists = Vec::with_capacity(sample.len() * sample.len() / 2);
    for i in 0..sample.len() {
        for j in (i + 1)..sample.len() {
            dists.push(dialect_dist(
                &sorted_agents[sample[i]].dialect_vec,
                &sorted_agents[sample[j]].dialect_vec,
            ));
        }
    }
    dists.sort_by(|a, b| a.total_cmp(b));
    let median = if dists.is_empty() {
        0.0
    } else {
        dists[dists.len() / 2]
    };

    let tau = (0.65 * median).clamp(0.005, 0.35);
    let seed_r = (tau * 0.45).max(0.003);

    // Phase A: deterministic leader seeding
    let mut protos: Vec<ProtoCluster> = Vec::new();
    for (idx, a) in sorted_agents.iter().enumerate() {
        let mut best_p: Option<(usize, f32)> = None;
        for (pi, p) in protos.iter().enumerate() {
            let d = dialect_dist(&a.dialect_vec, &p.centroid);
            let j = lex_jaccard(lexicon_sets, a.id, p.rep_id);
            let d_eff = d * (1.0 - 0.35 * j);
            if best_p.is_none_or(|(_, bd)| d_eff < bd) {
                best_p = Some((pi, d_eff));
            }
        }
        match best_p {
            Some((pi, d_eff)) if d_eff <= seed_r || protos.len() >= cfg.dialect_max_protos => {
                let p = &mut protos[pi];
                let old_n = p.members.len() as f32;
                let new_n = old_n + 1.0;
                for k in 0..8 {
                    p.centroid[k] = (p.centroid[k] * old_n + a.dialect_vec[k]) / new_n;
                }
                p.members.push(idx);
            }
            _ => {
                protos.push(ProtoCluster {
                    centroid: a.dialect_vec,
                    members: vec![idx],
                    rep_id: a.id,
                });
            }
        }
    }

    // Phase B: centroid agglomerative merging until min d_eff > tau
    while protos.len() > 1 {
        let mut best: Option<(usize, usize, f32)> = None;
        for i in 0..protos.len() {
            for j in (i + 1)..protos.len() {
                let d = dialect_dist(&protos[i].centroid, &protos[j].centroid);
                let jac = lex_jaccard(lexicon_sets, protos[i].rep_id, protos[j].rep_id);
                let d_eff = d * (1.0 - 0.35 * jac);
                if best.is_none_or(|(_, _, bd)| d_eff < bd) {
                    best = Some((i, j, d_eff));
                }
            }
        }
        if let Some((i, j, d_eff)) = best {
            if d_eff > tau {
                break;
            }
            merge_protos(&mut protos, i, j);
        } else {
            break;
        }
    }

    // Phase C: Ward minimum-variance consolidation for larger runs
    if n >= 40 {
        let target_k = if n >= 160 { 8 } else { 6 };
        let max_ward_dist = (median * 2.4).max(0.22);
        while protos.len() > target_k {
            let mut best: Option<(usize, usize, f32, f32)> = None;
            for i in 0..protos.len() {
                for j in (i + 1)..protos.len() {
                    let d = dialect_dist(&protos[i].centroid, &protos[j].centroid);
                    if d > max_ward_dist {
                        continue;
                    }
                    let ni = protos[i].members.len() as f32;
                    let nj = protos[j].members.len() as f32;
                    let ward = d * d * (ni * nj) / (ni + nj);
                    if best.is_none_or(|(_, _, bw, _)| ward < bw) {
                        best = Some((i, j, ward, d));
                    }
                }
            }
            if let Some((i, j, _, _)) = best {
                merge_protos(&mut protos, i, j);
            } else {
                break;
            }
        }
    }

    let mut out: Vec<Vec<u64>> = protos
        .into_iter()
        .filter(|p| p.members.len() >= min_size)
        .map(|p| p.members.into_iter().map(|i| sorted_agents[i].id).collect())
        .collect();
    for g in &mut out {
        g.sort_unstable();
    }
    out.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.first().cmp(&b.first())));
    out
}

fn merge_protos(protos: &mut Vec<ProtoCluster>, i: usize, j: usize) {
    let right = protos.remove(j);
    let left = &mut protos[i];
    let ni = left.members.len() as f32;
    let nj = right.members.len() as f32;
    let total = ni + nj;
    for k in 0..8 {
        left.centroid[k] = (left.centroid[k] * ni + right.centroid[k] * nj) / total;
    }
    left.members.extend(right.members);
    left.rep_id = left.rep_id.min(right.rep_id);
}

// ---------------------------------------------------------------------------
// 3. Spatial clustering (grid-accelerated core-point DBSCAN)
// ---------------------------------------------------------------------------

fn cluster_spatial(sorted_agents: &[&AgentYearRecord], cfg: &ClusterConfig) -> Vec<Vec<u64>> {
    let n = sorted_agents.len();
    if n < 2 {
        return Vec::new();
    }

    let (eps, min_pts) = if n >= 25 {
        (cfg.spatial_eps_dense, cfg.spatial_min_pts_dense)
    } else {
        (cfg.spatial_eps_sparse, cfg.spatial_min_pts_sparse)
    };
    let eps2 = eps * eps;
    let cell_size = eps.max(1.0);

    let mut grid: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
    for (i, a) in sorted_agents.iter().enumerate() {
        let gx = (f32::from(a.x) / cell_size).floor() as i32;
        let gy = (f32::from(a.y) / cell_size).floor() as i32;
        grid.entry((gx, gy)).or_default().push(i);
    }

    let neighbors = |idx: usize| -> Vec<usize> {
        let a = sorted_agents[idx];
        let ax = f32::from(a.x);
        let ay = f32::from(a.y);
        let gx = (ax / cell_size).floor() as i32;
        let gy = (ay / cell_size).floor() as i32;
        let mut out = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(bucket) = grid.get(&(gx + dx, gy + dy)) {
                    for &j in bucket {
                        let b = sorted_agents[j];
                        let ddx = ax - f32::from(b.x);
                        let ddy = ay - f32::from(b.y);
                        if ddx * ddx + ddy * ddy <= eps2 {
                            out.push(j);
                        }
                    }
                }
            }
        }
        out
    };

    let mut is_core = vec![false; n];
    let mut nbr_cache: Vec<Vec<usize>> = Vec::with_capacity(n);
    for (i, core_flag) in is_core.iter_mut().enumerate() {
        let nb = neighbors(i);
        if nb.len() >= min_pts {
            *core_flag = true;
        }
        nbr_cache.push(nb);
    }

    let mut visited = vec![false; n];
    let mut clusters: Vec<Vec<u64>> = Vec::new();

    for i in 0..n {
        if visited[i] || !is_core[i] {
            continue;
        }
        let mut stack = vec![i];
        visited[i] = true;
        let mut members = Vec::new();

        while let Some(u) = stack.pop() {
            members.push(sorted_agents[u].id);
            if !is_core[u] {
                continue;
            }
            for &v in &nbr_cache[u] {
                if !visited[v] {
                    visited[v] = true;
                    stack.push(v);
                }
            }
        }

        if members.len() >= 2 {
            members.sort_unstable();
            clusters.push(members);
        }
    }

    clusters.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.first().cmp(&b.first())));
    clusters
}

// ---------------------------------------------------------------------------
// Cross-year community tracking
// ---------------------------------------------------------------------------

type TrajectoryMap = BTreeMap<String, Vec<(u32, f32, f32, usize)>>;
type LayerSnapshot = BTreeMap<CommunityLayer, Vec<(String, BTreeSet<u64>, (f32, f32))>>;

#[allow(clippy::type_complexity)]
pub fn track_communities_across_years(
    by_year: &mut BTreeMap<u32, Vec<CommunityCluster>>,
    agents_by_year: &BTreeMap<u32, Vec<AgentYearRecord>>,
) -> (TrajectoryMap, Vec<ClusterTransition>) {
    let cfg = ClusterConfig::default();
    let years: Vec<u32> = by_year.keys().copied().collect();
    let mut next_seq: BTreeMap<CommunityLayer, usize> = BTreeMap::new();
    let mut trajectories: TrajectoryMap = BTreeMap::new();
    let mut transitions: Vec<ClusterTransition> = Vec::new();

    let mut prev_by_layer: LayerSnapshot = BTreeMap::new();

    for yr in years {
        let newborn_ids: BTreeSet<u64> = agents_by_year
            .get(&yr)
            .map(|list| {
                list.iter()
                    .filter(|a| u64::from(a.age_ticks) < TICKS_PER_YEAR)
                    .map(|a| a.id)
                    .collect()
            })
            .unwrap_or_default();

        let Some(clusters) = by_year.get_mut(&yr) else {
            continue;
        };

        let mut curr_by_layer: LayerSnapshot = BTreeMap::new();
        let mut parent_to_children: BTreeMap<(CommunityLayer, String), Vec<String>> =
            BTreeMap::new();

        for c in clusters.iter_mut() {
            let member_set: BTreeSet<u64> = c.members.iter().copied().collect();
            let newborn_frac = if member_set.is_empty() {
                0.0
            } else {
                member_set.intersection(&newborn_ids).count() as f32 / member_set.len() as f32
            };

            let mut matched_parents: Vec<(String, f32)> = Vec::new();
            if let Some(prevs) = prev_by_layer.get(&c.layer) {
                for (pid, pset, pcent) in prevs {
                    let inter = member_set.intersection(pset).count() as f32;
                    let union = member_set.union(pset).count() as f32;
                    let jaccard = if union > 0.0 { inter / union } else { 0.0 };
                    let dist = ((c.centroid.0 - pcent.0).powi(2) + (c.centroid.1 - pcent.1).powi(2))
                        .sqrt();

                    let matches = jaccard >= cfg.track_min_jaccard
                        || (newborn_frac > 0.5 && dist <= cfg.track_newborn_centroid_dist);
                    if matches {
                        let score = if jaccard >= cfg.track_min_jaccard {
                            jaccard
                        } else {
                            1.0 / (1.0 + dist)
                        };
                        matched_parents.push((pid.clone(), score));
                    }
                }
            }

            matched_parents.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

            let assigned_id = if let Some((best_pid, _)) = matched_parents.first() {
                c.parent_ids = matched_parents.iter().map(|(pid, _)| pid.clone()).collect();
                for (pid, _) in &matched_parents {
                    parent_to_children
                        .entry((c.layer, pid.clone()))
                        .or_default()
                        .push(best_pid.clone());
                }
                if matched_parents.len() > 1 {
                    transitions.push(ClusterTransition::Merge {
                        year: yr,
                        layer: c.layer,
                        parent_ids: c.parent_ids.clone(),
                        child_id: best_pid.clone(),
                    });
                }
                best_pid.clone()
            } else {
                let seq = next_seq.entry(c.layer).or_insert(0);
                *seq += 1;
                c.parent_ids.clear();
                format!("{}{:02}", c.layer.prefix(), *seq)
            };

            c.id = assigned_id.clone();
            trajectories.entry(assigned_id.clone()).or_default().push((
                yr,
                c.centroid.0,
                c.centroid.1,
                c.members.len(),
            ));
            curr_by_layer
                .entry(c.layer)
                .or_default()
                .push((assigned_id, member_set, c.centroid));
        }

        // Emit Split transitions when one parent feeds >= 2 distinct child clusters.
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

        prev_by_layer = curr_by_layer;
    }

    (trajectories, transitions)
}
