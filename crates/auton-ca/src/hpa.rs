use crate::grid::{CHUNK_DIM, ChunkCoord, DirtySparseGrid};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fmt;

const DIR_E: usize = 0;
const DIR_W: usize = 1;
const DIR_S: usize = 2;
const DIR_N: usize = 3;
const L1_SHIFT: usize = 3; // 8x8 chunks per L1 cluster

/// Errors returned by fallible HPA* portal graph operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortalError {
    InvalidGridDimensions,
    ChunkOutOfBounds { coord: ChunkCoord },
    InvalidPassabilitySpec,
}

impl fmt::Display for PortalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGridDimensions => {
                f.write_str("grid must have non-zero chunk dimensions")
            }
            Self::ChunkOutOfBounds { coord } => {
                write!(f, "chunk ({}, {}) is out of portal graph bounds", coord.cx, coord.cy)
            }
            Self::InvalidPassabilitySpec => {
                f.write_str("passability spec contains non-finite or inverted bounds")
            }
        }
    }
}

impl std::error::Error for PortalError {}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PassabilitySpec {
    pub min_elev_m: f32,
    pub max_elev_m: f32,
    pub max_water_depth_m: f32,
    pub max_wall_height_m: f32,
    pub max_border_step_m: f32,
}

impl Default for PassabilitySpec {
    fn default() -> Self {
        Self {
            min_elev_m: 0.0,
            max_elev_m: 175.0,
            max_water_depth_m: 1.2,
            max_wall_height_m: 1.5,
            max_border_step_m: 24.0,
        }
    }
}

impl PassabilitySpec {
    fn is_valid(self) -> bool {
        self.min_elev_m.is_finite()
            && self.max_elev_m.is_finite()
            && self.max_water_depth_m.is_finite()
            && self.max_wall_height_m.is_finite()
            && self.max_border_step_m.is_finite()
            && self.min_elev_m <= self.max_elev_m
            && self.max_water_depth_m >= 0.0
            && self.max_wall_height_m >= 0.0
            && self.max_border_step_m >= 0.0
    }
}

const SCRATCH_CAP: usize = 4096;
const SCRATCH_MASK: usize = SCRATCH_CAP - 1;
const EMPTY_KEY: u32 = u32::MAX;

/// Bounded open-addressed A* scratch space (no global mutable state).
#[derive(Debug, Clone)]
pub struct AStarScratch {
    keys: Vec<u32>,
    g_scores: Vec<u32>,
    parents: Vec<u32>,
    epochs: Vec<u32>,
    epoch: u32,
}

impl Default for AStarScratch {
    fn default() -> Self {
        Self {
            keys: vec![EMPTY_KEY; SCRATCH_CAP],
            g_scores: vec![u32::MAX; SCRATCH_CAP],
            parents: vec![EMPTY_KEY; SCRATCH_CAP],
            epochs: vec![0; SCRATCH_CAP],
            epoch: 0,
        }
    }
}

impl AStarScratch {
    fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.epochs.fill(0);
            self.epoch = 1;
        }
    }

    fn hash_key(k: u32) -> usize {
        (k.wrapping_mul(0x9E37_79B1) as usize) & SCRATCH_MASK
    }

    fn get_g(&self, k: u32) -> u32 {
        let mut slot = Self::hash_key(k);
        for _ in 0..32 {
            if self.epochs[slot] != self.epoch {
                return u32::MAX;
            }
            if self.keys[slot] == k {
                return self.g_scores[slot];
            }
            slot = (slot + 1) & SCRATCH_MASK;
        }
        u32::MAX
    }

    fn get_parent(&self, k: u32) -> Option<u32> {
        let mut slot = Self::hash_key(k);
        for _ in 0..32 {
            if self.epochs[slot] != self.epoch {
                return None;
            }
            if self.keys[slot] == k {
                let p = self.parents[slot];
                return if p == EMPTY_KEY { None } else { Some(p) };
            }
            slot = (slot + 1) & SCRATCH_MASK;
        }
        None
    }

    fn upsert(&mut self, k: u32, g: u32, parent: u32) -> bool {
        let mut slot = Self::hash_key(k);
        for _ in 0..32 {
            if self.epochs[slot] != self.epoch || self.keys[slot] == k {
                self.epochs[slot] = self.epoch;
                self.keys[slot] = k;
                self.g_scores[slot] = g;
                self.parents[slot] = parent;
                return true;
            }
            slot = (slot + 1) & SCRATCH_MASK;
        }
        false
    }
}

fn tile_passable(grid: &DirtySparseGrid, spec: PassabilitySpec, tx: usize, ty: usize) -> bool {
    let elev = grid.effective_elevation_m(tx, ty);
    if elev < spec.min_elev_m || elev > spec.max_elev_m {
        return false;
    }
    if grid.water_depth_at(tx, ty) > spec.max_water_depth_m {
        return false;
    }
    if grid.wall_height_at(tx, ty) > spec.max_wall_height_m {
        return false;
    }
    true
}

fn compute_border_portals(
    grid: &DirtySparseGrid,
    spec: PassabilitySpec,
    a: ChunkCoord,
    b: ChunkCoord,
    dir_a_to_b: usize,
) -> u16 {
    let mut count = 0u16;
    match dir_a_to_b {
        DIR_E => {
            let ax = (a.cx as usize) * CHUNK_DIM + (CHUNK_DIM - 1);
            let bx = (b.cx as usize) * CHUNK_DIM;
            let by = (a.cy as usize) * CHUNK_DIM;
            for ly in 0..CHUNK_DIM {
                let ty = by + ly;
                if tile_passable(grid, spec, ax, ty) && tile_passable(grid, spec, bx, ty) {
                    let ea = grid.effective_elevation_m(ax, ty);
                    let eb = grid.effective_elevation_m(bx, ty);
                    if (ea - eb).abs() <= spec.max_border_step_m {
                        count += 1;
                    }
                }
            }
        }
        DIR_S => {
            let ay = (a.cy as usize) * CHUNK_DIM + (CHUNK_DIM - 1);
            let by = (b.cy as usize) * CHUNK_DIM;
            let bx = (a.cx as usize) * CHUNK_DIM;
            for lx in 0..CHUNK_DIM {
                let tx = bx + lx;
                if tile_passable(grid, spec, tx, ay) && tile_passable(grid, spec, tx, by) {
                    let ea = grid.effective_elevation_m(tx, ay);
                    let eb = grid.effective_elevation_m(tx, by);
                    if (ea - eb).abs() <= spec.max_border_step_m {
                        count += 1;
                    }
                }
            }
        }
        _ => {}
    }
    count
}

fn compute_internal_conn(grid: &DirtySparseGrid, spec: PassabilitySpec, c: ChunkCoord) -> u16 {
    // Compute 4-connected border reachability bitmask between sides (E=0, W=1, S=2, N=3)
    let bx = (c.cx as usize) * CHUNK_DIM;
    let by = (c.cy as usize) * CHUNK_DIM;
    let mut mask = 0u16;
    let mut any_e = false;
    let mut any_w = false;
    let mut any_s = false;
    let mut any_n = false;
    for k in 0..CHUNK_DIM {
        if tile_passable(grid, spec, bx + CHUNK_DIM - 1, by + k) {
            any_e = true;
        }
        if tile_passable(grid, spec, bx, by + k) {
            any_w = true;
        }
        if tile_passable(grid, spec, bx + k, by + CHUNK_DIM - 1) {
            any_s = true;
        }
        if tile_passable(grid, spec, bx + k, by) {
            any_n = true;
        }
    }
    let sides = [any_e, any_w, any_s, any_n];
    for (i, &si) in sides.iter().enumerate() {
        for (j, &sj) in sides.iter().enumerate() {
            if si && sj {
                mask |= 1u16 << (i * 4 + j);
            }
        }
    }
    mask
}

/// 2-level hierarchical HPA* portal graph (chunk edges + `8x8` L1 super-cluster bridges).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortalGraph {
    pub chunks_x: u16,
    pub chunks_y: u16,
    pub spec: PassabilitySpec,
    pub adj: Vec<[u16; 4]>,
    pub internal_conn: Vec<u16>,
    pub l1_x: u16,
    pub l1_y: u16,
    pub l1_adj: Vec<[u16; 4]>,
    pub dirty_chunks: Vec<ChunkCoord>,
    #[serde(skip)]
    pub runtime_uid: u64,
    #[serde(skip)]
    pub version: u64,
    #[serde(skip)]
    pub cluster_versions: Vec<u32>,
}

impl PortalGraph {
    fn c_idx(&self, c: ChunkCoord) -> Option<usize> {
        if c.cx < self.chunks_x && c.cy < self.chunks_y {
            Some((c.cy as usize) * (self.chunks_x as usize) + (c.cx as usize))
        } else {
            None
        }
    }

    fn rebuild_l1(&mut self) {
        let lx = self.chunks_x.div_ceil(1 << L1_SHIFT);
        let ly = self.chunks_y.div_ceil(1 << L1_SHIFT);
        self.l1_x = lx;
        self.l1_y = ly;
        let n_l1 = (lx as usize) * (ly as usize);
        self.l1_adj = vec![[0u16; 4]; n_l1];
        for cy in 0..self.chunks_y {
            for cx in 0..self.chunks_x {
                let c = ChunkCoord { cx, cy };
                let idx = (cy as usize) * (self.chunks_x as usize) + (cx as usize);
                let l1_cx = cx >> L1_SHIFT;
                let l1_cy = cy >> L1_SHIFT;
                let l1_i = (l1_cy as usize) * (lx as usize) + (l1_cx as usize);
                if cx + 1 < self.chunks_x && ((cx + 1) >> L1_SHIFT) != l1_cx {
                    let p = self.adj[idx][DIR_E];
                    if p > 0 {
                        self.l1_adj[l1_i][DIR_E] = self.l1_adj[l1_i][DIR_E].saturating_add(p);
                        let nb_i = (l1_cy as usize) * (lx as usize) + ((l1_cx + 1) as usize);
                        self.l1_adj[nb_i][DIR_W] = self.l1_adj[nb_i][DIR_W].saturating_add(p);
                    }
                }
                if cy + 1 < self.chunks_y && ((cy + 1) >> L1_SHIFT) != l1_cy {
                    let p = self.adj[idx][DIR_S];
                    if p > 0 {
                        self.l1_adj[l1_i][DIR_S] = self.l1_adj[l1_i][DIR_S].saturating_add(p);
                        let nb_i = ((l1_cy + 1) as usize) * (lx as usize) + (l1_cx as usize);
                        self.l1_adj[nb_i][DIR_N] = self.l1_adj[nb_i][DIR_N].saturating_add(p);
                    }
                }
                let _ = c;
            }
        }
    }

    pub fn build_from_grid(
        grid: &DirtySparseGrid,
        max_passable_elev_m: f32,
    ) -> Result<Self, PortalError> {
        let spec = PassabilitySpec {
            max_elev_m: max_passable_elev_m,
            ..PassabilitySpec::default()
        };
        Self::build_with_spec(grid, spec, 0)
    }

    pub fn build_with_spec(
        grid: &DirtySparseGrid,
        spec: PassabilitySpec,
        graph_uid: u64,
    ) -> Result<Self, PortalError> {
        if grid.chunks_x == 0 || grid.chunks_y == 0 {
            return Err(PortalError::InvalidGridDimensions);
        }
        if !spec.is_valid() {
            return Err(PortalError::InvalidPassabilitySpec);
        }
        let cx_n = grid.chunks_x as usize;
        let cy_n = grid.chunks_y as usize;
        let n = cx_n * cy_n;
        let mut graph = Self {
            chunks_x: grid.chunks_x,
            chunks_y: grid.chunks_y,
            spec,
            adj: vec![[0u16; 4]; n],
            internal_conn: vec![0u16; n],
            l1_x: 0,
            l1_y: 0,
            l1_adj: Vec::new(),
            dirty_chunks: Vec::new(),
            runtime_uid: graph_uid,
            version: 1,
            cluster_versions: vec![1u32; cx_n.div_ceil(1 << L1_SHIFT) * cy_n.div_ceil(1 << L1_SHIFT)],
        };
        for cy in 0..grid.chunks_y {
            for cx in 0..grid.chunks_x {
                let c = ChunkCoord { cx, cy };
                let idx = (cy as usize) * cx_n + (cx as usize);
                graph.internal_conn[idx] = compute_internal_conn(grid, spec, c);
                if cx + 1 < grid.chunks_x {
                    let e = ChunkCoord { cx: cx + 1, cy };
                    let p = compute_border_portals(grid, spec, c, e, DIR_E);
                    graph.adj[idx][DIR_E] = p;
                    graph.adj[idx + 1][DIR_W] = p;
                }
                if cy + 1 < grid.chunks_y {
                    let s = ChunkCoord { cx, cy: cy + 1 };
                    let p = compute_border_portals(grid, spec, c, s, DIR_S);
                    graph.adj[idx][DIR_S] = p;
                    graph.adj[idx + cx_n][DIR_N] = p;
                }
            }
        }
        graph.rebuild_l1();
        Ok(graph)
    }

    pub fn mark_dirty(&mut self, c: ChunkCoord) {
        if c.cx < self.chunks_x && c.cy < self.chunks_y && !self.dirty_chunks.contains(&c) {
            self.dirty_chunks.push(c);
        }
    }

    pub fn flush_dirty(&mut self, grid: &DirtySparseGrid) {
        if self.dirty_chunks.is_empty() {
            return;
        }
        let spec = self.spec;
        let cx_n = self.chunks_x as usize;
        let pending = std::mem::take(&mut self.dirty_chunks);
        for c in pending {
            let Some(idx) = self.c_idx(c) else {
                continue;
            };
            self.internal_conn[idx] = compute_internal_conn(grid, spec, c);
            if c.cx + 1 < self.chunks_x {
                let p = compute_border_portals(
                    grid,
                    spec,
                    c,
                    ChunkCoord { cx: c.cx + 1, cy: c.cy },
                    DIR_E,
                );
                self.adj[idx][DIR_E] = p;
                self.adj[idx + 1][DIR_W] = p;
            }
            if c.cx > 0 {
                let w = ChunkCoord { cx: c.cx - 1, cy: c.cy };
                let p = compute_border_portals(grid, spec, w, c, DIR_E);
                self.adj[idx][DIR_W] = p;
                self.adj[idx - 1][DIR_E] = p;
            }
            if c.cy + 1 < self.chunks_y {
                let p = compute_border_portals(
                    grid,
                    spec,
                    c,
                    ChunkCoord { cx: c.cx, cy: c.cy + 1 },
                    DIR_S,
                );
                self.adj[idx][DIR_S] = p;
                self.adj[idx + cx_n][DIR_N] = p;
            }
            if c.cy > 0 {
                let n = ChunkCoord { cx: c.cx, cy: c.cy - 1 };
                let p = compute_border_portals(grid, spec, n, c, DIR_S);
                self.adj[idx][DIR_N] = p;
                self.adj[idx - cx_n][DIR_S] = p;
            }
        }
        self.rebuild_l1();
        self.version = self.version.wrapping_add(1);
        for v in &mut self.cluster_versions {
            *v = v.wrapping_add(1);
        }
    }

    pub fn has_direct_portal(&self, from: ChunkCoord, to: ChunkCoord) -> bool {
        let Some(fi) = self.c_idx(from) else {
            return false;
        };
        if self.c_idx(to).is_none() {
            return false;
        }
        let dx = to.cx as i32 - from.cx as i32;
        let dy = to.cy as i32 - from.cy as i32;
        match (dx, dy) {
            (1, 0) => self.adj[fi][DIR_E] > 0,
            (-1, 0) => self.adj[fi][DIR_W] > 0,
            (0, 1) => self.adj[fi][DIR_S] > 0,
            (0, -1) => self.adj[fi][DIR_N] > 0,
            _ => false,
        }
    }

    pub fn next_chunk_step(
        &self,
        start: ChunkCoord,
        goal: ChunkCoord,
    ) -> Result<Option<ChunkCoord>, PortalError> {
        let mut scratch = AStarScratch::default();
        self.next_chunk_step_with_scratch(start, goal, &mut scratch)
    }

    pub fn next_chunk_step_with_scratch(
        &self,
        start: ChunkCoord,
        goal: ChunkCoord,
        scratch: &mut AStarScratch,
    ) -> Result<Option<ChunkCoord>, PortalError> {
        let start_i = self
            .c_idx(start)
            .ok_or(PortalError::ChunkOutOfBounds { coord: start })? as u32;
        let goal_i = self
            .c_idx(goal)
            .ok_or(PortalError::ChunkOutOfBounds { coord: goal })? as u32;
        if start_i == goal_i {
            return Ok(Some(start));
        }

        scratch.reset();
        let mut open = BinaryHeap::<Reverse<(u32, u32)>>::new();
        let h0 = start.cx.abs_diff(goal.cx) as u32 + start.cy.abs_diff(goal.cy) as u32;
        scratch.upsert(start_i, 0, EMPTY_KEY);
        open.push(Reverse((h0, start_i)));

        let cx_n = self.chunks_x as u32;
        let mut found = false;

        while let Some(Reverse((_f, cur))) = open.pop() {
            if cur == goal_i {
                found = true;
                break;
            }
            let cur_g = scratch.get_g(cur);
            if cur_g == u32::MAX {
                continue;
            }
            let cur_cx = cur % cx_n;
            let cur_cy = cur / cx_n;
            let edges = self.adj[cur as usize];

            let neighbors = [
                (DIR_E, cur_cx + 1 < cx_n, cur + 1, cur_cx + 1, cur_cy),
                (DIR_W, cur_cx > 0, cur.wrapping_sub(1), cur_cx.wrapping_sub(1), cur_cy),
                (DIR_S, cur_cy + 1 < self.chunks_y as u32, cur + cx_n, cur_cx, cur_cy + 1),
                (DIR_N, cur_cy > 0, cur.wrapping_sub(cx_n), cur_cx, cur_cy.wrapping_sub(1)),
            ];

            for (dir, in_bounds, nb, nbx, nby) in neighbors {
                if !in_bounds || edges[dir] == 0 {
                    continue;
                }
                let tentative_g = cur_g.saturating_add(1);
                if tentative_g < scratch.get_g(nb) && scratch.upsert(nb, tentative_g, cur) {
                    let h = nbx.abs_diff(goal.cx as u32) + nby.abs_diff(goal.cy as u32);
                    open.push(Reverse((tentative_g.saturating_add(h), nb)));
                }
            }
        }

        if !found {
            return Ok(None);
        }

        // Walk parent chain back from goal to the immediate neighbor of start
        let mut cur = goal_i;
        while let Some(p) = scratch.get_parent(cur) {
            if p == start_i {
                let nx = (cur % cx_n) as u16;
                let ny = (cur / cx_n) as u16;
                return Ok(Some(ChunkCoord { cx: nx, cy: ny }));
            }
            cur = p;
        }
        Ok(None)
    }
}
