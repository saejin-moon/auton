//! Priority-Flood sink filling, D8 drainage routing, stream-power erosion, and discharge.

use crate::terrain::FAULT_PASS_SEAL_BIT;
use crate::types::Lithology;
use auton_core::math::{clamp_finite, powf, sanitize_f32};
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

const D8_NONE: u8 = 8;
const D8_DX: [isize; 8] = [-1, 0, 1, -1, 1, -1, 0, 1];
const D8_DY: [isize; 8] = [-1, -1, -1, 0, 0, 1, 1, 1];
const D8_DIST: [f32; 8] = [
    core::f32::consts::SQRT_2,
    1.0,
    core::f32::consts::SQRT_2,
    1.0,
    1.0,
    core::f32::consts::SQRT_2,
    1.0,
    core::f32::consts::SQRT_2,
];

const EROSION_ITERATIONS: usize = 5;
const STREAM_POWER_M_EXP: f32 = 0.45;
const STREAM_POWER_DT: f32 = 0.08;
const STREAM_POWER_K_SCALE: f32 = 0.015;
const SINK_FILL_EPS_MIN: f32 = 0.005;

pub(crate) struct DrainageState {
    pub(crate) d8_dir: Vec<u8>,
    pub(crate) order: Vec<u32>,
}

/// Stage 2: Priority-Flood sink drainage, stream-power incision, and hillslope diffusion.
pub(crate) fn erode_and_drain(
    w: usize,
    h: usize,
    n: usize,
    seal_passes: bool,
    elev: &mut [f32],
    meta_bits: &[u8],
) -> DrainageState {
    let mut prev_elev = vec![0.0f32; n];
    let mut area = vec![1.0f32; n];
    let mut order = Vec::with_capacity(n);
    let mut d8_dir = vec![D8_NONE; n];
    let mut indegree = vec![0u8; n];
    let mut visited_bits = vec![0u64; n.div_ceil(64)];
    let mut heap = BinaryHeap::<FloodCell>::new();

    for _iter in 0..EROSION_ITERATIONS {
        priority_flood_fill(w, h, elev, &mut visited_bits, &mut heap);
        compute_flow_and_area(w, h, elev, &mut d8_dir, &mut indegree, &mut order, &mut area);

        // Reverse-topological stream-power incision
        for &idx_u32 in order.iter().rev() {
            let idx = idx_u32 as usize;
            let dir = d8_dir[idx];
            if dir == D8_NONE {
                continue;
            }
            let z = elev[idx];
            if z <= 0.5 {
                continue;
            }
            let Some(rec) = receiver_index(w, h, idx, dir) else {
                continue;
            };
            let rz = elev[rec];
            let slope = (z - rz).max(0.0);
            if slope <= 0.0 {
                continue;
            }
            let lith = Lithology::try_from_u8(meta_bits[idx] & 0x07).unwrap_or(Lithology::Granite);
            let k = lith.erodibility() * STREAM_POWER_K_SCALE;
            let incise = k * powf(area[idx].max(1.0), STREAM_POWER_M_EXP) * slope * STREAM_POWER_DT;
            let next_z = (z - incise).max(rz + 0.02);
            elev[idx] = sanitize_f32(next_z, z);
        }

        // Parallel interior Laplacian hillslope diffusion
        prev_elev.copy_from_slice(elev);
        elev.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            if y == 0 || y + 1 >= h {
                return;
            }
            let r_up = (y - 1) * w;
            let r_mid = y * w;
            let r_dn = (y + 1) * w;
            for x in 1..(w - 1) {
                let c = prev_elev[r_mid + x];
                if c <= 0.5 {
                    continue;
                }
                let n0 = prev_elev[r_up + x];
                let n1 = prev_elev[r_dn + x];
                let n2 = prev_elev[r_mid + x - 1];
                let n3 = prev_elev[r_mid + x + 1];
                let avg = (n0 + n1 + n2 + n3) * 0.25;
                let slope_est = (c - n0)
                    .abs()
                    .max((c - n1).abs())
                    .max((c - n2).abs())
                    .max((c - n3).abs());
                let coeff = if slope_est > 18.0 { 0.22 } else { 0.08 };
                let diffused = c + (avg - c) * coeff;
                row[x] = sanitize_f32(diffused.max(0.5), c);
            }
        });
    }

    if seal_passes {
        for i in 0..n {
            if (meta_bits[i] & FAULT_PASS_SEAL_BIT) != 0 && area[i] < 25.0 && elev[i] > 0.0 {
                elev[i] = clamp_finite(elev[i] + 320.0, 0.5, 6000.0);
            }
        }
    }

    // Final sink fill + flow/area pass to guarantee zero interior sinks.
    priority_flood_fill(w, h, elev, &mut visited_bits, &mut heap);
    compute_flow_and_area(w, h, elev, &mut d8_dir, &mut indegree, &mut order, &mut area);

    DrainageState { d8_dir, order }
}

/// Accumulates precipitation runoff along the topological D8 drainage order.
pub(crate) fn accumulate_discharge(
    w: usize,
    h: usize,
    n: usize,
    elev: &[f32],
    precip_q: &[u8],
    drainage: &DrainageState,
    discharge: &mut [f32],
) {
    for i in 0..n {
        let p = (precip_q[i] as f32) / 255.0;
        discharge[i] = if elev[i] > 0.0 {
            clamp_finite(p * 2.2, 0.0, 1e7)
        } else {
            0.0
        };
    }
    for &idx_u32 in &drainage.order {
        let idx = idx_u32 as usize;
        let dir = drainage.d8_dir[idx];
        if dir == D8_NONE {
            continue;
        }
        let Some(rec) = receiver_index(w, h, idx, dir) else {
            continue;
        };
        if elev[rec] > 0.0 {
            let sum = discharge[rec] + discharge[idx];
            discharge[rec] = clamp_finite(sum, 0.0, 1e7);
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct FloodCell {
    elev: f32,
    idx: u32,
}

impl PartialEq for FloodCell {
    fn eq(&self, other: &Self) -> bool {
        self.elev.total_cmp(&other.elev) == Ordering::Equal && self.idx == other.idx
    }
}

impl Eq for FloodCell {}

impl PartialOrd for FloodCell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FloodCell {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap ordering for BinaryHeap (reverse compare).
        other
            .elev
            .total_cmp(&self.elev)
            .then_with(|| other.idx.cmp(&self.idx))
    }
}

#[inline]
fn bit_is_set(bits: &[u64], idx: usize) -> bool {
    (bits[idx >> 6] & (1u64 << (idx & 63))) != 0
}

#[inline]
fn bit_set(bits: &mut [u64], idx: usize) {
    bits[idx >> 6] |= 1u64 << (idx & 63);
}

#[inline]
fn receiver_index(w: usize, h: usize, idx: usize, dir: u8) -> Option<usize> {
    if dir >= D8_NONE {
        return None;
    }
    let x = (idx % w) as isize + D8_DX[dir as usize];
    let y = (idx / w) as isize + D8_DY[dir as usize];
    if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
        return None;
    }
    Some((y as usize) * w + (x as usize))
}

fn priority_flood_fill(
    w: usize,
    h: usize,
    elev: &mut [f32],
    visited_bits: &mut [u64],
    heap: &mut BinaryHeap<FloodCell>,
) {
    visited_bits.fill(0);
    heap.clear();

    for x in 0..w {
        for y in [0, h - 1] {
            let idx = y * w + x;
            if !bit_is_set(visited_bits, idx) {
                bit_set(visited_bits, idx);
                let z = sanitize_f32(elev[idx], 0.0);
                elev[idx] = z;
                heap.push(FloodCell {
                    elev: z,
                    idx: idx as u32,
                });
            }
        }
    }
    for y in 1..(h - 1) {
        for x in [0, w - 1] {
            let idx = y * w + x;
            if !bit_is_set(visited_bits, idx) {
                bit_set(visited_bits, idx);
                let z = sanitize_f32(elev[idx], 0.0);
                elev[idx] = z;
                heap.push(FloodCell {
                    elev: z,
                    idx: idx as u32,
                });
            }
        }
    }

    while let Some(FloodCell { elev: cur_e, idx }) = heap.pop() {
        let i = idx as usize;
        let x = (i % w) as isize;
        let y = (i / w) as isize;
        let eps = SINK_FILL_EPS_MIN.max(cur_e.abs() * 1e-6);

        for d in 0..8 {
            let nx = x + D8_DX[d];
            let ny = y + D8_DY[d];
            if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                continue;
            }
            let ni = (ny as usize) * w + (nx as usize);
            if bit_is_set(visited_bits, ni) {
                continue;
            }
            bit_set(visited_bits, ni);
            let mut nz = sanitize_f32(elev[ni], cur_e);
            if nz <= cur_e {
                nz = cur_e + eps;
                elev[ni] = nz;
            }
            heap.push(FloodCell {
                elev: nz,
                idx: ni as u32,
            });
        }
    }
}

fn compute_flow_and_area(
    w: usize,
    h: usize,
    elev: &[f32],
    d8_dir: &mut [u8],
    indegree: &mut [u8],
    order: &mut Vec<u32>,
    area: &mut [f32],
) {
    d8_dir.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        if y == 0 || y + 1 >= h {
            row.fill(D8_NONE);
            return;
        }
        row[0] = D8_NONE;
        row[w - 1] = D8_NONE;
        let row_off = y * w;
        for x in 1..(w - 1) {
            let c = elev[row_off + x];
            let mut best_d = D8_NONE;
            let mut best_slope = 0.0f32;
            for d in 0..8usize {
                let nx = (x as isize + D8_DX[d]) as usize;
                let ny = (y as isize + D8_DY[d]) as usize;
                let nz = elev[ny * w + nx];
                let slope = (c - nz) / D8_DIST[d];
                if slope > best_slope {
                    best_slope = slope;
                    best_d = d as u8;
                }
            }
            row[x] = best_d;
        }
    });

    indegree.fill(0);
    area.fill(1.0);
    for (i, &dir) in d8_dir.iter().enumerate() {
        if let Some(rec) = receiver_index(w, h, i, dir) {
            indegree[rec] = indegree[rec].saturating_add(1);
        }
    }

    order.clear();
    for (i, &deg) in indegree.iter().enumerate() {
        if deg == 0 {
            order.push(i as u32);
        }
    }

    let mut head = 0usize;
    while head < order.len() {
        let u = order[head] as usize;
        head += 1;
        if let Some(rec) = receiver_index(w, h, u, d8_dir[u]) {
            area[rec] += area[u];
            indegree[rec] = indegree[rec].saturating_sub(1);
            if indegree[rec] == 0 {
                order.push(rec as u32);
            }
        }
    }
}
