//! HPA* hierarchical chunk-portal pathfinding over the $32 \times 32$ chunk grid
//! with O(1) 4-direction per-chunk adjacency, intra-chunk BFS connectivity checking,
//! and morphology-parameterized passability.

use crate::grid::{CHUNK_DIM, CHUNK_TILES, ChunkCoord, DirtySparseGrid};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Physical passability thresholds (parameterizable per organism morphology, avoiding
/// hardcoded human-only wading/climbing limits).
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

/// Direction indices: `0 = East (+x)`, `1 = West (-x)`, `2 = South (+y)`, `3 = North (-y)`.
const DIR_E: usize = 0;
const DIR_W: usize = 1;
const DIR_S: usize = 2;
const DIR_N: usize = 3;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
struct AStarNode {
    f_score: u32,
    g_score: u32,
    coord: ChunkCoord,
    /// Border side through which we entered this chunk (`4` = start node, unconstrained).
    entry_side: u8,
}

impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_score
            .cmp(&self.f_score)
            .then_with(|| self.coord.cmp(&other.coord))
            .then_with(|| self.entry_side.cmp(&other.entry_side))
    }
}

impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Reusable zero-allocation A* scratch buffer using an O(1) generation stamp
/// (eliminates per-move `vec![u32::MAX; total_chunks * 5]` allocations).
#[derive(Debug, Clone, Default)]
pub struct AStarScratch {
    epoch: u32,
    seen_epoch: Vec<u32>,
    g_score: Vec<u32>,
    first_step: Vec<Option<ChunkCoord>>,
    open: BinaryHeap<AStarNode>,
}

impl AStarScratch {
    #[inline]
    fn prepare(&mut self, states: usize) {
        if self.seen_epoch.len() != states {
            self.seen_epoch.resize(states, 0);
            self.g_score.resize(states, u32::MAX);
            self.first_step.resize(states, None);
            self.epoch = 1;
        } else {
            self.epoch = self.epoch.wrapping_add(1);
            if self.epoch == 0 {
                self.seen_epoch.fill(0);
                self.epoch = 1;
            }
        }
        self.open.clear();
    }
}

/// Cached chunk-level portal graph rebuilt incrementally when chunks dirty.
/// Uses O(1) fixed 4-direction adjacency (`adj[c_idx][dir]`) plus a 16-bit intra-chunk
/// border-to-border reachability matrix (`internal_conn[c_idx]`) so bisecting ridges
/// inside a single chunk cannot falsely appear passable.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortalGraph {
    pub chunks_x: u16,
    pub chunks_y: u16,
    /// Per-chunk 4-way edge costs (`0` = closed, `> 0` = cost_tiles) indexed `[E, W, S, N]`.
    pub adj: Vec<[u16; 4]>,
    /// Bit `(a * 4 + b)` set iff border side `a` can physically reach border side `b`
    /// through passable tiles inside chunk `c_idx`.
    pub internal_conn: Vec<u16>,
    pub dirty_chunks: Vec<ChunkCoord>,
}

impl PortalGraph {
    /// Build the full chunk-portal graph from a `DirtySparseGrid` using `max_passable_elev_m`.
    pub fn build_from_grid(grid: &DirtySparseGrid, max_passable_elev_m: f32) -> Self {
        let spec = PassabilitySpec {
            max_elev_m: max_passable_elev_m,
            ..Default::default()
        };
        Self::build_with_spec(grid, spec)
    }

    pub fn build_with_spec(grid: &DirtySparseGrid, spec: PassabilitySpec) -> Self {
        let total = (grid.chunks_x as usize) * (grid.chunks_y as usize);
        let mut graph = Self {
            chunks_x: grid.chunks_x,
            chunks_y: grid.chunks_y,
            adj: vec![[0; 4]; total],
            internal_conn: vec![0; total],
            dirty_chunks: Vec::new(),
        };
        for cy in 0..grid.chunks_y {
            for cx in 0..grid.chunks_x {
                graph.rebuild_chunk_edges(grid, ChunkCoord { cx, cy }, spec);
            }
        }
        graph
    }

    #[inline]
    fn c_idx(&self, c: ChunkCoord) -> usize {
        (c.cy as usize) * (self.chunks_x as usize) + (c.cx as usize)
    }

    pub fn mark_dirty(&mut self, c: ChunkCoord) {
        if !self.dirty_chunks.contains(&c) {
            self.dirty_chunks.push(c);
        }
    }

    /// Incrementally rebuild portal edges for dirty chunks AND their 4 orthogonal
    /// neighbors so reverse border edges never become stale after digging or flooding.
    pub fn flush_dirty(&mut self, grid: &DirtySparseGrid, max_passable_elev_m: f32) {
        let spec = PassabilitySpec {
            max_elev_m: max_passable_elev_m,
            ..Default::default()
        };
        let dirty = std::mem::take(&mut self.dirty_chunks);
        let mut affected: Vec<ChunkCoord> = Vec::with_capacity(dirty.len() * 5);
        for c in dirty {
            affected.push(c);
            if c.cx + 1 < self.chunks_x {
                affected.push(ChunkCoord { cx: c.cx + 1, cy: c.cy });
            }
            if c.cx > 0 {
                affected.push(ChunkCoord { cx: c.cx - 1, cy: c.cy });
            }
            if c.cy + 1 < self.chunks_y {
                affected.push(ChunkCoord { cx: c.cx, cy: c.cy + 1 });
            }
            if c.cy > 0 {
                affected.push(ChunkCoord { cx: c.cx, cy: c.cy - 1 });
            }
        }
        affected.sort();
        affected.dedup();
        for c in affected {
            self.rebuild_chunk_edges(grid, c, spec);
        }
    }

    fn rebuild_chunk_edges(&mut self, grid: &DirtySparseGrid, c: ChunkCoord, spec: PassabilitySpec) {
        let x0 = (c.cx as usize) * CHUNK_DIM;
        let y0 = (c.cy as usize) * CHUNK_DIM;
        let ci = self.c_idx(c);
        self.adj[ci] = [0; 4];

        let is_passable_tile = |tx: usize, ty: usize| -> Option<f32> {
            let eff_elev = grid.effective_elevation_m(tx, ty);
            if eff_elev <= spec.min_elev_m || eff_elev > spec.max_elev_m {
                return None;
            }
            if grid.wall_height_at(tx, ty) >= spec.max_wall_height_m
                || grid.water_depth_at(tx, ty) >= spec.max_water_depth_m
            {
                return None;
            }
            Some(eff_elev)
        };

        let border_open = |ax: usize, ay: usize, bx: usize, by: usize| -> bool {
            match (is_passable_tile(ax, ay), is_passable_tile(bx, by)) {
                (Some(ea), Some(eb)) => (ea - eb).abs() <= spec.max_border_step_m,
                _ => false,
            }
        };

        // Build local passability mask and compute connected components across the 4 borders
        let mut passable = [false; CHUNK_TILES];
        for ly in 0..CHUNK_DIM {
            for lx in 0..CHUNK_DIM {
                passable[ly * CHUNK_DIM + lx] = is_passable_tile(x0 + lx, y0 + ly).is_some();
            }
        }
        let mut comp_id = [0u16; CHUNK_TILES];
        let mut next_comp = 1u16;
        let mut stack = [0usize; CHUNK_TILES];
        for start in 0..CHUNK_TILES {
            if !passable[start] || comp_id[start] != 0 {
                continue;
            }
            let cid = next_comp;
            next_comp += 1;
            let mut sp = 0usize;
            comp_id[start] = cid;
            stack[sp] = start;
            sp += 1;
            while sp > 0 {
                sp -= 1;
                let u = stack[sp];
                let ux = u % CHUNK_DIM;
                let uy = u / CHUNK_DIM;
                if ux > 0 && passable[u - 1] && comp_id[u - 1] == 0 {
                    comp_id[u - 1] = cid;
                    stack[sp] = u - 1;
                    sp += 1;
                }
                if ux + 1 < CHUNK_DIM && passable[u + 1] && comp_id[u + 1] == 0 {
                    comp_id[u + 1] = cid;
                    stack[sp] = u + 1;
                    sp += 1;
                }
                if uy > 0 && passable[u - CHUNK_DIM] && comp_id[u - CHUNK_DIM] == 0 {
                    comp_id[u - CHUNK_DIM] = cid;
                    stack[sp] = u - CHUNK_DIM;
                    sp += 1;
                }
                if uy + 1 < CHUNK_DIM && passable[u + CHUNK_DIM] && comp_id[u + CHUNK_DIM] == 0 {
                    comp_id[u + CHUNK_DIM] = cid;
                    stack[sp] = u + CHUNK_DIM;
                    sp += 1;
                }
            }
        }

        // Record which component IDs touch each open border side
        let mut side_comps: [Vec<u16>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];

        // East
        if c.cx + 1 < grid.chunks_x {
            let ex = x0 + CHUNK_DIM - 1;
            let nx = ex + 1;
            let mut open = 0usize;
            for ly in 0..CHUNK_DIM {
                if border_open(ex, y0 + ly, nx, y0 + ly) {
                    open += 1;
                    let cid = comp_id[ly * CHUNK_DIM + (CHUNK_DIM - 1)];
                    if cid != 0 && !side_comps[DIR_E].contains(&cid) {
                        side_comps[DIR_E].push(cid);
                    }
                }
            }
            if open > 0 {
                self.adj[ci][DIR_E] = (CHUNK_DIM as u16) + if open < 4 { 16 } else { 0 };
            }
        }
        // West
        if c.cx > 0 {
            let wx = x0;
            let px = wx - 1;
            let mut open = 0usize;
            for ly in 0..CHUNK_DIM {
                if border_open(wx, y0 + ly, px, y0 + ly) {
                    open += 1;
                    let cid = comp_id[ly * CHUNK_DIM];
                    if cid != 0 && !side_comps[DIR_W].contains(&cid) {
                        side_comps[DIR_W].push(cid);
                    }
                }
            }
            if open > 0 {
                self.adj[ci][DIR_W] = (CHUNK_DIM as u16) + if open < 4 { 16 } else { 0 };
            }
        }
        // South
        if c.cy + 1 < grid.chunks_y {
            let sy = y0 + CHUNK_DIM - 1;
            let ny = sy + 1;
            let mut open = 0usize;
            for lx in 0..CHUNK_DIM {
                if border_open(x0 + lx, sy, x0 + lx, ny) {
                    open += 1;
                    let cid = comp_id[(CHUNK_DIM - 1) * CHUNK_DIM + lx];
                    if cid != 0 && !side_comps[DIR_S].contains(&cid) {
                        side_comps[DIR_S].push(cid);
                    }
                }
            }
            if open > 0 {
                self.adj[ci][DIR_S] = (CHUNK_DIM as u16) + if open < 4 { 16 } else { 0 };
            }
        }
        // North
        if c.cy > 0 {
            let ny = y0;
            let py = ny - 1;
            let mut open = 0usize;
            for lx in 0..CHUNK_DIM {
                if border_open(x0 + lx, ny, x0 + lx, py) {
                    open += 1;
                    let cid = comp_id[lx];
                    if cid != 0 && !side_comps[DIR_N].contains(&cid) {
                        side_comps[DIR_N].push(cid);
                    }
                }
            }
            if open > 0 {
                self.adj[ci][DIR_N] = (CHUNK_DIM as u16) + if open < 4 { 16 } else { 0 };
            }
        }

        let mut conn_mask = 0u16;
        for a in 0..4 {
            for b in 0..4 {
                if a == b || side_comps[a].iter().any(|cid| side_comps[b].contains(cid)) {
                    conn_mask |= 1u16 << (a * 4 + b);
                }
            }
        }
        self.internal_conn[ci] = conn_mask;
    }

    /// O(1) check whether two adjacent chunks share an open portal.
    #[inline]
    pub fn has_direct_portal(&self, from: ChunkCoord, to: ChunkCoord) -> bool {
        let ci = self.c_idx(from);
        if ci >= self.adj.len() {
            return false;
        }
        if to.cx == from.cx + 1 && to.cy == from.cy {
            self.adj[ci][DIR_E] > 0
        } else if from.cx > 0 && to.cx == from.cx - 1 && to.cy == from.cy {
            self.adj[ci][DIR_W] > 0
        } else if to.cy == from.cy + 1 && to.cx == from.cx {
            self.adj[ci][DIR_S] > 0
        } else if from.cy > 0 && to.cy == from.cy - 1 && to.cx == from.cx {
            self.adj[ci][DIR_N] > 0
        } else {
            false
        }
    }

    /// Deterministic chunk-level A* using O(1) 4-way adjacency and intra-chunk connectivity.
    pub fn next_chunk_step(&self, start: ChunkCoord, goal: ChunkCoord) -> Option<ChunkCoord> {
        let mut scratch = AStarScratch::default();
        self.next_chunk_step_with_scratch(start, goal, &mut scratch)
    }

    /// Zero-allocation deterministic chunk-level A* reusing caller's `AStarScratch`.
    pub fn next_chunk_step_with_scratch(
        &self,
        start: ChunkCoord,
        goal: ChunkCoord,
        scratch: &mut AStarScratch,
    ) -> Option<ChunkCoord> {
        if start == goal {
            return Some(goal);
        }
        if start.cx.abs_diff(goal.cx) + start.cy.abs_diff(goal.cy) == 1
            && self.has_direct_portal(start, goal)
        {
            return Some(goal);
        }
        let total = (self.chunks_x as usize) * (self.chunks_y as usize);
        let heuristic = |c: ChunkCoord| -> u32 {
            let dx = c.cx.abs_diff(goal.cx) as u32;
            let dy = c.cy.abs_diff(goal.cy) as u32;
            (dx + dy) * (CHUNK_DIM as u32)
        };

        scratch.prepare(total * 5);
        let ep = scratch.epoch;

        let start_s = self.c_idx(start) * 5 + 4;
        scratch.seen_epoch[start_s] = ep;
        scratch.g_score[start_s] = 0;
        scratch.first_step[start_s] = None;
        scratch.open.push(AStarNode {
            f_score: heuristic(start),
            g_score: 0,
            coord: start,
            entry_side: 4,
        });

        while let Some(cur) = scratch.open.pop() {
            let ci = self.c_idx(cur.coord);
            let cur_s = ci * 5 + (cur.entry_side as usize);
            if cur.coord == goal {
                return scratch.first_step[cur_s].or(Some(goal));
            }
            if cur.g_score > scratch.g_score[cur_s] {
                continue;
            }
            let edges = self.adj[ci];
            let conn = self.internal_conn[ci];
            for dir in 0..4usize {
                let cost = edges[dir];
                if cost == 0 {
                    continue;
                }
                if cur.entry_side < 4 {
                    let bit = (cur.entry_side as usize) * 4 + dir;
                    if (conn & (1u16 << bit)) == 0 {
                        continue;
                    }
                }
                let (next_c, next_entry) = match dir {
                    DIR_E => (ChunkCoord { cx: cur.coord.cx + 1, cy: cur.coord.cy }, DIR_W as u8),
                    DIR_W => (ChunkCoord { cx: cur.coord.cx - 1, cy: cur.coord.cy }, DIR_E as u8),
                    DIR_S => (ChunkCoord { cx: cur.coord.cx, cy: cur.coord.cy + 1 }, DIR_N as u8),
                    _ => (ChunkCoord { cx: cur.coord.cx, cy: cur.coord.cy - 1 }, DIR_S as u8),
                };
                let ng = cur.g_score + (cost as u32);
                let ns = self.c_idx(next_c) * 5 + (next_entry as usize);
                let prev_g = if scratch.seen_epoch[ns] == ep {
                    scratch.g_score[ns]
                } else {
                    u32::MAX
                };
                if ng < prev_g {
                    scratch.seen_epoch[ns] = ep;
                    scratch.g_score[ns] = ng;
                    scratch.first_step[ns] = if cur.coord == start {
                        Some(next_c)
                    } else {
                        scratch.first_step[cur_s]
                    };
                    scratch.open.push(AStarNode {
                        f_score: ng + heuristic(next_c),
                        g_score: ng,
                        coord: next_c,
                        entry_side: next_entry,
                    });
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::TilePos;

    #[test]
    fn hpa_routes_around_impassable_wall_bisecting_ridge_and_rebuilds_dirty_chunk() {
        let mut grid = DirtySparseGrid::new(96, 64);
        for t in &mut grid.base {
            t.elevation_m = 20.0;
        }
        // Build an impassable ridge across chunk (1, 0) east border
        for y in 0..32u16 {
            let idx = grid.base_index(TilePos { x: 63, y });
            grid.base[idx].elevation_m = 400.0;
        }
        let mut pg = PortalGraph::build_from_grid(&grid, 180.0);
        let step = pg.next_chunk_step(ChunkCoord { cx: 1, cy: 0 }, ChunkCoord { cx: 2, cy: 0 });
        assert_eq!(step, Some(ChunkCoord { cx: 1, cy: 1 }));

        // Carve a mountain pass at y=16 and rebuild dirty chunk
        let pass_idx = grid.base_index(TilePos { x: 63, y: 16 });
        grid.base[pass_idx].elevation_m = 40.0;
        pg.mark_dirty(ChunkCoord { cx: 1, cy: 0 });
        pg.flush_dirty(&grid, 180.0);
        let step_open = pg.next_chunk_step(ChunkCoord { cx: 1, cy: 0 }, ChunkCoord { cx: 2, cy: 0 });
        assert_eq!(step_open, Some(ChunkCoord { cx: 2, cy: 0 }));
        assert!(pg.has_direct_portal(ChunkCoord { cx: 2, cy: 0 }, ChunkCoord { cx: 1, cy: 0 }));

        // Now bisect chunk (1,0) down the MIDDLE (x=48) AND seal its West-half South border
        // so entering (1,0) from West is a dead-end and A* MUST route (0,0) -> (0,1)!
        for y in 0..32u16 {
            let idx = grid.base_index(TilePos { x: 48, y });
            grid.base[idx].elevation_m = 400.0;
        }
        for x in 32..=48u16 {
            let idx = grid.base_index(TilePos { x, y: 31 });
            grid.base[idx].elevation_m = 400.0;
        }
        pg.mark_dirty(ChunkCoord { cx: 1, cy: 0 });
        pg.flush_dirty(&grid, 180.0);
        let c10 = pg.c_idx(ChunkCoord { cx: 1, cy: 0 });
        assert_eq!(
            pg.internal_conn[c10] & (1u16 << (DIR_W * 4 + DIR_E)),
            0,
            "bisecting ridge must disconnect West border from East border inside chunk (1,0)"
        );
        let route = pg.next_chunk_step(ChunkCoord { cx: 0, cy: 0 }, ChunkCoord { cx: 2, cy: 0 });
        assert_eq!(route, Some(ChunkCoord { cx: 0, cy: 1 }), "bisecting interior ridge must force detour");

        // Flood the pass with deep water (>= 1.2 m) and mark ONLY chunk (1,0) dirty -> BOTH directions close!
        {
            let ch = grid.wake_chunk(ChunkCoord { cx: 1, cy: 0 });
            ch.tiles[16 * CHUNK_DIM + 31].water_depth_m = 2.0;
        }
        pg.mark_dirty(ChunkCoord { cx: 1, cy: 0 });
        pg.flush_dirty(&grid, 180.0);
        assert!(!pg.has_direct_portal(ChunkCoord { cx: 1, cy: 0 }, ChunkCoord { cx: 2, cy: 0 }));
        assert!(!pg.has_direct_portal(ChunkCoord { cx: 2, cy: 0 }, ChunkCoord { cx: 1, cy: 0 }));
    }
}
