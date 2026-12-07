//! Dirty-chunk ($32 \times 32$) sparse 2.5D Cellular Automata grid with Rayon-parallel
//! multi-rate physics, ghost-halo cross-chunk coupling (water, heat, moisture, pathogens),
//! excavation/compaction, weathered `PhysicalMark`s, chemosensory scent fields, and
//! dormant-chunk reclamation.

use crate::geometry::PhysicalMark;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use unosim_core::math::clamp_finite;

/// Dimension of one spatial super-chunk (`32 x 32` tiles).
pub const CHUNK_DIM: usize = 32;
/// Number of tiles inside one super-chunk (`1024`).
pub const CHUNK_TILES: usize = CHUNK_DIM * CHUNK_DIM;
/// Maximum active weathered `PhysicalMark`s stored per chunk (`<= 16 GB` bound).
pub const MAX_CHUNK_MARKS: usize = 64;

/// Integer world tile coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct TilePos {
    pub x: u16,
    pub y: u16,
}

/// Integer super-chunk coordinate (`x / 32, y / 32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct ChunkCoord {
    pub cx: u16,
    pub cy: u16,
}

impl ChunkCoord {
    #[inline]
    pub fn from_tile(pos: TilePos) -> Self {
        Self {
            cx: pos.x / (CHUNK_DIM as u16),
            cy: pos.y / (CHUNK_DIM as u16),
        }
    }

    /// 4-color checkerboard index (`0..4`) guaranteeing >= 32-tile isolation within a color.
    #[inline]
    pub fn checkerboard_color(self) -> u8 {
        ((self.cx & 1) as u8) | (((self.cy & 1) as u8) << 1)
    }
}

/// Dense static 8-layer geological & climatic column per tile (`~40 B/tile`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct BaseTileStrata {
    pub elevation_m: f32,
    pub river_discharge: f32,
    pub precipitation: f32,
    pub temperature_mean_c: f32,
    pub surface_moisture: f32,
    pub soil_npk: f32,
    pub lithology_id: u8,
    pub biome_id: u8,
    pub basin_id: u8,
    /// Subsurface 8-layer geological column (`0` = top alluvial/soil -> `7` = deep bedrock).
    pub strata_layers: [u8; 8],
}

/// Sparse dynamic tile state allocated only for dirty/active $32 \times 32$ chunks.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct DynamicTileState {
    pub water_depth_m: f32,
    pub temperature_c: f32,
    pub air_flow: f32,
    pub roof_occlusion: f32,
    pub solid_wall_height: f32,
    pub pathogen_load: f32,
    pub detritus_mass: f32,
    pub flora_kcal: f32,
    /// Dynamic elevation modification from physical digging/excavation (`< 0` = trench/pit).
    pub elevation_delta_m: f32,
    /// Surface rolling roughness (`0.0` paved/packed -> `1.0` rough terrain).
    pub surface_roughness: f32,
    /// Trail/path compaction (`0.0..1.0`), reducing `surface_roughness` under traffic.
    pub compaction: f32,
    /// Lateral moisture boost from nearby surface water / irrigation channels (`0.0..0.6`).
    pub moisture_delta: f32,
    /// Most recent deposited chemosensory signature bit-pattern on this tile.
    pub scent_bits: u64,
    /// Decaying chemosensory plume intensity (`0.0..1.0`).
    pub scent_intensity: f32,
}

/// Deterministic cross-chunk flux queued during parallel stepping and drained at barrier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChunkWaterFlux {
    pub src_chunk: ChunkCoord,
    pub dest_chunk: ChunkCoord,
    pub dest_lx: u8,
    pub dest_ly: u8,
    pub water_depth_m: f32,
    pub pathogen_advected: f32,
    pub temp_delta_c: f32,
    pub moisture_seep: f32,
}

/// Lightweight border tile snapshot for ghost-halo neighbor reads across chunk seams.
#[derive(Debug, Clone, Copy, Default)]
struct BorderTileSnap {
    eff_elev_m: f32,
    water_depth_m: f32,
    temp_c: f32,
    dug: bool,
}

/// Active $32 \times 32$ chunk heap allocation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveChunk {
    pub coord: ChunkCoord,
    pub tiles: Vec<DynamicTileState>,
    pub marks: Vec<PhysicalMark>,
    pub dirty_ticks_remaining: u16,
}

impl ActiveChunk {
    pub fn new(coord: ChunkCoord) -> Self {
        Self {
            coord,
            tiles: vec![DynamicTileState::default(); CHUNK_TILES],
            marks: Vec::new(),
            dirty_ticks_remaining: 16,
        }
    }

    #[inline]
    pub fn idx(lx: usize, ly: usize) -> usize {
        ly * CHUNK_DIM + lx
    }
}

/// Sparse 2.5D world grid backed by dense base strata and dirty $32 \times 32$ dynamic chunks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirtySparseGrid {
    pub width: u16,
    pub height: u16,
    pub chunks_x: u16,
    pub chunks_y: u16,
    pub base: Vec<BaseTileStrata>,
    pub active_chunks: Vec<Option<ActiveChunk>>,
    pub active_physics_bitmask: Vec<u64>,
    #[serde(skip)]
    snap_n: Vec<[BorderTileSnap; CHUNK_DIM]>,
    #[serde(skip)]
    snap_s: Vec<[BorderTileSnap; CHUNK_DIM]>,
    #[serde(skip)]
    snap_w: Vec<[BorderTileSnap; CHUNK_DIM]>,
    #[serde(skip)]
    snap_e: Vec<[BorderTileSnap; CHUNK_DIM]>,
}

#[inline]
pub fn base_biome_roughness(biome_id: u8) -> f32 {
    match biome_id {
        1 | 2 => 0.30,
        3 => 0.65,
        4 => 0.40,
        5 => 0.55,
        6 => 0.35,
        _ => 0.85,
    }
}

impl DirtySparseGrid {
    pub fn new(width: u16, height: u16) -> Self {
        assert!(
            width >= CHUNK_DIM as u16
                && height >= CHUNK_DIM as u16
                && width % (CHUNK_DIM as u16) == 0
                && height % (CHUNK_DIM as u16) == 0,
            "grid dimensions must be positive multiples of {CHUNK_DIM}"
        );
        let chunks_x = width / (CHUNK_DIM as u16);
        let chunks_y = height / (CHUNK_DIM as u16);
        let total_chunks = (chunks_x as usize) * (chunks_y as usize);
        let words = total_chunks.div_ceil(64);
        Self {
            width,
            height,
            chunks_x,
            chunks_y,
            base: vec![BaseTileStrata::default(); (width as usize) * (height as usize)],
            active_chunks: vec![None; total_chunks],
            active_physics_bitmask: vec![0; words],
            snap_n: Vec::new(),
            snap_s: Vec::new(),
            snap_w: Vec::new(),
            snap_e: Vec::new(),
        }
    }

    #[inline]
    pub fn chunk_index(&self, c: ChunkCoord) -> usize {
        (c.cy as usize) * (self.chunks_x as usize) + (c.cx as usize)
    }

    #[inline]
    pub fn base_index(&self, pos: TilePos) -> usize {
        (pos.y as usize) * (self.width as usize) + (pos.x as usize)
    }

    /// Effective elevation including dynamic chunk-local excavation delta (`base + delta`).
    #[inline]
    pub fn effective_elevation_m(&self, tx: usize, ty: usize) -> f32 {
        let base_e = self.base[ty * (self.width as usize) + tx].elevation_m;
        let cc = ChunkCoord {
            cx: (tx / CHUNK_DIM) as u16,
            cy: (ty / CHUNK_DIM) as u16,
        };
        if let Some(ch) = &self.active_chunks[self.chunk_index(cc)] {
            let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
            base_e + ch.tiles[li].elevation_delta_m
        } else {
            base_e
        }
    }

    /// Read dynamic water depth at `(tx, ty)` (falls back to base river equilibrium if dormant).
    #[inline]
    pub fn water_depth_at(&self, tx: usize, ty: usize) -> f32 {
        let cc = ChunkCoord {
            cx: (tx / CHUNK_DIM) as u16,
            cy: (ty / CHUNK_DIM) as u16,
        };
        if let Some(ch) = &self.active_chunks[self.chunk_index(cc)] {
            let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
            ch.tiles[li].water_depth_m
        } else if self.base[ty * (self.width as usize) + tx].river_discharge > 25.0 {
            0.4
        } else {
            0.0
        }
    }

    /// Read dynamic solid wall height at `(tx, ty)`.
    #[inline]
    pub fn wall_height_at(&self, tx: usize, ty: usize) -> f32 {
        let cc = ChunkCoord {
            cx: (tx / CHUNK_DIM) as u16,
            cy: (ty / CHUNK_DIM) as u16,
        };
        if let Some(ch) = &self.active_chunks[self.chunk_index(cc)] {
            let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
            ch.tiles[li].solid_wall_height
        } else {
            0.0
        }
    }

    /// Ensure a chunk's dynamic tiles are allocated WITHOUT marking it thermally/hydrologically dirty
    /// (prevents peaceful organism transit from triggering unnecessary hourly CA stencil passes).
    pub fn ensure_chunk_loaded(&mut self, c: ChunkCoord) -> &mut ActiveChunk {
        let idx = self.chunk_index(c);
        if self.active_chunks[idx].is_none() {
            let mut chunk = ActiveChunk::new(c);
            chunk.dirty_ticks_remaining = 0;
            let x0 = (c.cx as usize) * CHUNK_DIM;
            let y0 = (c.cy as usize) * CHUNK_DIM;
            for ly in 0..CHUNK_DIM {
                for lx in 0..CHUNK_DIM {
                    let b = &self.base[(y0 + ly) * (self.width as usize) + (x0 + lx)];
                    let li = ActiveChunk::idx(lx, ly);
                    chunk.tiles[li].temperature_c = b.temperature_mean_c;
                    chunk.tiles[li].water_depth_m = if b.river_discharge > 25.0 { 0.4 } else { 0.0 };
                    chunk.tiles[li].surface_roughness = base_biome_roughness(b.biome_id);
                    chunk.tiles[li].flora_kcal =
                        if b.elevation_m > 0.0 && b.elevation_m < 195.0 {
                            clamp_finite(b.soil_npk * b.surface_moisture * 4800.0, 0.0, 5500.0)
                        } else {
                            0.0
                        };
                }
            }
            self.active_chunks[idx] = Some(chunk);
        }
        self.active_chunks[idx].as_mut().expect("just initialized")
    }

    /// Wake a chunk and allocate its dynamic tiles initialized from base strata if dormant.
    pub fn wake_chunk(&mut self, c: ChunkCoord) -> &mut ActiveChunk {
        let idx = self.chunk_index(c);
        self.active_physics_bitmask[idx / 64] |= 1u64 << (idx % 64);
        let ch = self.ensure_chunk_loaded(c);
        ch.dirty_ticks_remaining = ch.dirty_ticks_remaining.max(8);
        ch
    }

    /// Physically excavate `depth_m` at `pos`, exposing deeper subsurface `strata_layers`
    /// without X-ray mining. Returns the exposed stratum mineral code.
    pub fn excavate_tile(&mut self, pos: TilePos, depth_m: f32) -> u8 {
        let d = clamp_finite(depth_m, 0.05, 2.0);
        let b_idx = self.base_index(pos);
        let strata = self.base[b_idx].strata_layers;
        let cc = ChunkCoord::from_tile(pos);
        let ch = self.wake_chunk(cc);
        let li = ActiveChunk::idx((pos.x as usize) % CHUNK_DIM, (pos.y as usize) % CHUNK_DIM);
        ch.tiles[li].elevation_delta_m = clamp_finite(ch.tiles[li].elevation_delta_m - d, -16.0, 16.0);
        ch.dirty_ticks_remaining = ch.dirty_ticks_remaining.max(6);
        let layer_idx = (((-ch.tiles[li].elevation_delta_m).max(0.0) / 1.5) as usize).min(7);
        strata[layer_idx]
    }

    /// Compact surface trail/road under traffic, reducing `surface_roughness` without forcing 16h wakeups.
    pub fn compact_tile(&mut self, pos: TilePos, amount: f32) {
        let cc = ChunkCoord::from_tile(pos);
        let idx = self.chunk_index(cc);
        if let Some(ch) = self.active_chunks[idx].as_mut() {
            let li = ActiveChunk::idx((pos.x as usize) % CHUNK_DIM, (pos.y as usize) % CHUNK_DIM);
            ch.tiles[li].compaction = clamp_finite(ch.tiles[li].compaction + amount, 0.0, 1.0);
            ch.tiles[li].surface_roughness =
                clamp_finite(ch.tiles[li].surface_roughness - amount * 0.5, 0.05, 1.0);
        }
    }

    /// Deposit a decaying chemosensory trail on `pos` without triggering heavy fluid/thermal stencils.
    pub fn deposit_scent(&mut self, pos: TilePos, scent_bits: u64, intensity: f32) {
        let cc = ChunkCoord::from_tile(pos);
        let ch = self.ensure_chunk_loaded(cc);
        let li = ActiveChunk::idx((pos.x as usize) % CHUNK_DIM, (pos.y as usize) % CHUNK_DIM);
        ch.tiles[li].scent_bits = scent_bits;
        ch.tiles[li].scent_intensity = clamp_finite(ch.tiles[li].scent_intensity + intensity, 0.0, 1.0);
    }

    /// Record a neutral weathered `PhysicalMark` inside its bounded chunk pool (`<= MAX_CHUNK_MARKS`).
    pub fn add_physical_mark(&mut self, mark: PhysicalMark) {
        let cc = ChunkCoord::from_tile(TilePos { x: mark.x, y: mark.y });
        let ch = self.ensure_chunk_loaded(cc);
        if ch.marks.len() >= MAX_CHUNK_MARKS {
            if let Some((min_idx, _)) = ch
                .marks
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.intensity.total_cmp(&b.intensity))
            {
                ch.marks.swap_remove(min_idx);
            }
        }
        ch.marks.push(mark);
    }

    /// Fast/Medium/Slow multi-rate Rayon-parallel physical stepping over active chunks.
    pub fn step_active_physics(&mut self, tick: unosim_core::Tick, ablate_pathogens: bool) {
        self.step_active_physics_ex(tick, ablate_pathogens, None, false, 0.0);
    }

    /// Parallel CA stepping with per-chunk population density.
    pub fn step_active_physics_with_density(
        &mut self,
        tick: unosim_core::Tick,
        ablate_pathogens: bool,
        chunk_pop_counts: Option<&[u32]>,
    ) {
        self.step_active_physics_ex(tick, ablate_pathogens, chunk_pop_counts, false, 0.0);
    }

    /// Full CA stepping with explicit `force_parallel` (for deterministic Rayon verification on small grids)
    /// and `seasonal_temp_offset_c` (planetary axial-tilt seasonal oscillation).
    pub fn step_active_physics_ex(
        &mut self,
        tick: unosim_core::Tick,
        ablate_pathogens: bool,
        chunk_pop_counts: Option<&[u32]>,
        force_parallel: bool,
        seasonal_temp_offset_c: f32,
    ) {
        let is_hour = tick.is_hour_boundary();
        let is_day = tick.is_day_boundary();
        if !is_hour && !is_day {
            return;
        }
        let w = self.width as usize;
        let chunks_x = self.chunks_x;
        let chunks_y = self.chunks_y;
        let total_chunks = (chunks_x as usize) * (chunks_y as usize);

        // Snapshot exact border halo ONLY for chunks adjacent to at least one dirty chunk,
        // reusing persistent scratch vectors (ZERO per-hour heap allocations!).
        let dirty_count = self
            .active_chunks
            .iter()
            .filter(|c| c.as_ref().is_some_and(|ch| ch.dirty_ticks_remaining > 0))
            .count();
        let any_dirty = is_hour && dirty_count > 0;
        if any_dirty && self.snap_n.len() != total_chunks {
            self.snap_n.resize(total_chunks, [BorderTileSnap::default(); CHUNK_DIM]);
            self.snap_s.resize(total_chunks, [BorderTileSnap::default(); CHUNK_DIM]);
            self.snap_w.resize(total_chunks, [BorderTileSnap::default(); CHUNK_DIM]);
            self.snap_e.resize(total_chunks, [BorderTileSnap::default(); CHUNK_DIM]);
        }

        if any_dirty {
            let cx_u = chunks_x as usize;
            let cy_u = chunks_y as usize;
            let is_dirty = |idx: usize| -> bool {
                self.active_chunks[idx]
                    .as_ref()
                    .is_some_and(|ch| ch.dirty_ticks_remaining > 0)
            };
            for c_idx in 0..total_chunks {
                let cx = c_idx % cx_u;
                let cy = c_idx / cx_u;
                let need = is_dirty(c_idx)
                    || (cx > 0 && is_dirty(c_idx - 1))
                    || (cx + 1 < cx_u && is_dirty(c_idx + 1))
                    || (cy > 0 && is_dirty(c_idx - cx_u))
                    || (cy + 1 < cy_u && is_dirty(c_idx + cx_u));
                if !need {
                    continue;
                }
                let x0 = cx * CHUNK_DIM;
                let y0 = cy * CHUNK_DIM;
                let ch_opt = self.active_chunks[c_idx].as_ref();
                for k in 0..CHUNK_DIM {
                    let sample = |lx: usize, ly: usize| -> BorderTileSnap {
                        let b = &self.base[(y0 + ly) * w + (x0 + lx)];
                        if let Some(ch) = ch_opt {
                            let t = &ch.tiles[ActiveChunk::idx(lx, ly)];
                            BorderTileSnap {
                                eff_elev_m: b.elevation_m + t.elevation_delta_m,
                                water_depth_m: t.water_depth_m,
                                temp_c: t.temperature_c,
                                dug: t.elevation_delta_m < -0.05,
                            }
                        } else {
                            BorderTileSnap {
                                eff_elev_m: b.elevation_m,
                                water_depth_m: if b.river_discharge > 25.0 { 0.4 } else { 0.0 },
                                temp_c: b.temperature_mean_c + seasonal_temp_offset_c,
                                dug: false,
                            }
                        }
                    };
                    self.snap_n[c_idx][k] = sample(k, 0);
                    self.snap_s[c_idx][k] = sample(k, CHUNK_DIM - 1);
                    self.snap_w[c_idx][k] = sample(0, k);
                    self.snap_e[c_idx][k] = sample(CHUNK_DIM - 1, k);
                }
            }
        }

        let base = &self.base;
        let snap_n = &self.snap_n;
        let snap_s = &self.snap_s;
        let snap_w = &self.snap_w;
        let snap_e = &self.snap_e;
        let use_par = force_parallel || dirty_count >= 16 || (is_day && self.active_chunks.iter().filter(|c| c.is_some()).count() >= 32);

        let step_one = |(c_idx, slot): (usize, &mut Option<ActiveChunk>)| -> (bool, bool, Vec<ChunkWaterFlux>) {
            let Some(chunk) = slot.as_mut() else {
                return (false, false, Vec::new());
            };
            let pop_n = chunk_pop_counts.and_then(|s| s.get(c_idx).copied()).unwrap_or(0);
            if chunk.dirty_ticks_remaining == 0 && !is_day {
                return (false, false, Vec::new());
            }
            if chunk.dirty_ticks_remaining > 0 {
                chunk.dirty_ticks_remaining -= 1;
            }
            let still_active = chunk.dirty_ticks_remaining > 0;
            let crowd_seed = if pop_n >= 10 {
                ((pop_n - 9) as f32 * 0.0008).min(0.018)
            } else {
                0.0
            };

            let cx = chunk.coord.cx as usize;
            let cy = chunk.coord.cy as usize;
            let x0 = cx * CHUNK_DIM;
            let y0 = cy * CHUNK_DIM;
            let mut border_flux: Vec<ChunkWaterFlux> = Vec::new();

            if is_hour && still_active {
                // Fast pre-scan: avoid zeroing 16 KB scratch arrays or running 4-neighbor stencils
                // on chunks that have neither thermal gradients nor flowing/excess water!
                let mut has_thermal_grad = false;
                let mut has_active_water = false;
                let first_t = chunk.tiles[0].temperature_c;
                for ly in 0..CHUNK_DIM {
                    let row_b = (y0 + ly) * w + x0;
                    let row_l = ly * CHUNK_DIM;
                    for lx in 0..CHUNK_DIM {
                        let t = &chunk.tiles[row_l + lx];
                        let amb_c = base[row_b + lx].temperature_mean_c + seasonal_temp_offset_c;
                        if (t.temperature_c - first_t).abs() > 1.5 || (t.temperature_c - amb_c).abs() > 1.5 {
                            has_thermal_grad = true;
                        }
                        if t.water_depth_m > 0.05 || t.elevation_delta_m < -0.05 {
                            has_active_water = true;
                        }
                        if has_thermal_grad && has_active_water {
                            break;
                        }
                    }
                    if has_thermal_grad && has_active_water {
                        break;
                    }
                }

                if !has_thermal_grad && !has_active_water {
                    // Ultra-fast single-pass ambient equilibrium & pathogen update (zero 16 KB scratch!)
                    for ly in 0..CHUNK_DIM {
                        let row_base = (y0 + ly) * w + x0;
                        let row_local = ly * CHUNK_DIM;
                        for lx in 0..CHUNK_DIM {
                            let b = &base[row_base + lx];
                            let t = &mut chunk.tiles[row_local + lx];
                            if b.river_discharge > 25.0 && t.water_depth_m < 0.40 {
                                t.water_depth_m = (t.water_depth_m + 0.05).min(0.40);
                            }
                            t.moisture_delta *= 0.90;
                            if t.air_flow > 0.01 {
                                t.air_flow *= 0.25;
                            }
                            if t.scent_intensity > 0.005 {
                                t.scent_intensity *= 0.82;
                            } else {
                                t.scent_intensity = 0.0;
                            }
                            let ambient_c = b.temperature_mean_c + seasonal_temp_offset_c;
                            let shelter_damp = 1.0 - 0.35 * clamp_finite(t.roof_occlusion, 0.0, 1.0);
                            t.temperature_c = clamp_finite(
                                t.temperature_c + (ambient_c - t.temperature_c) * 0.18 * shelter_damp,
                                -60.0,
                                2000.0,
                            );
                            if ablate_pathogens {
                                t.pathogen_load = 0.0;
                            } else {
                                let detritus_seed = (t.detritus_mass * 0.0025).min(0.012);
                                let seed_rate = detritus_seed + crowd_seed * 0.12;
                                let heat_sterilize = if t.temperature_c > 55.0 { 0.40 } else { 1.0 };
                                t.pathogen_load = clamp_finite(
                                    (t.pathogen_load + seed_rate) * 0.88 * heat_sterilize,
                                    0.0,
                                    1.0,
                                );
                            }
                        }
                    }
                } else {
                let mut water_delta = [0.0_f32; CHUNK_TILES];
                let mut path_advect = [0.0_f32; CHUNK_TILES];
                let mut temp_delta = [0.0_f32; CHUNK_TILES];
                let mut moist_seep = [0.0_f32; CHUNK_TILES];

                if has_thermal_grad {
                    for ly in 0..CHUNK_DIM {
                        for lx in 0..CHUNK_DIM {
                            let li = ActiveChunk::idx(lx, ly);
                            let ti = chunk.tiles[li].temperature_c;
                            if lx + 1 < CHUNK_DIM {
                                let nli = ActiveChunk::idx(lx + 1, ly);
                                let diff = (ti - chunk.tiles[nli].temperature_c) * 0.08;
                                if diff.abs() > 0.02 {
                                    temp_delta[li] -= diff;
                                    temp_delta[nli] += diff;
                                }
                            }
                            if ly + 1 < CHUNK_DIM {
                                let nli = ActiveChunk::idx(lx, ly + 1);
                                let diff = (ti - chunk.tiles[nli].temperature_c) * 0.08;
                                if diff.abs() > 0.02 {
                                    temp_delta[li] -= diff;
                                    temp_delta[nli] += diff;
                                }
                            }
                        }
                    }
                }

                for ly in 0..CHUNK_DIM {
                    for lx in 0..CHUNK_DIM {
                        let li = ActiveChunk::idx(lx, ly);
                        let b = &base[(y0 + ly) * w + (x0 + lx)];
                        let t = &chunk.tiles[li];

                        // Natural river channel maintains steady depth (~0.40 m) without flooding flat banks
                        if b.river_discharge > 25.0 && t.water_depth_m < 0.40 {
                            water_delta[li] += (0.40 - t.water_depth_m).min(0.05);
                        }

                        // Cross-chunk border thermal exchange ONLY when this chunk actually has a thermal anomaly!
                        if has_thermal_grad {
                            let mut border_temp_out = |nb_snap: BorderTileSnap, dest_c: ChunkCoord, dlx: u8, dly: u8| {
                                let diff = (t.temperature_c - nb_snap.temp_c) * 0.08;
                                if diff > 0.15 {
                                    temp_delta[li] -= diff;
                                    border_flux.push(ChunkWaterFlux {
                                        src_chunk: chunk.coord,
                                        dest_chunk: dest_c,
                                        dest_lx: dlx,
                                        dest_ly: dly,
                                        water_depth_m: 0.0,
                                        pathogen_advected: 0.0,
                                        temp_delta_c: diff,
                                        moisture_seep: 0.0,
                                    });
                                }
                            };
                            if lx == 0 && cx > 0 {
                                let nc = ChunkCoord { cx: chunk.coord.cx - 1, cy: chunk.coord.cy };
                                let nidx = cy * (chunks_x as usize) + (cx - 1);
                                border_temp_out(snap_e[nidx][ly], nc, (CHUNK_DIM - 1) as u8, ly as u8);
                            }
                            if lx + 1 == CHUNK_DIM && cx + 1 < chunks_x as usize {
                                let nc = ChunkCoord { cx: chunk.coord.cx + 1, cy: chunk.coord.cy };
                                let nidx = cy * (chunks_x as usize) + (cx + 1);
                                border_temp_out(snap_w[nidx][ly], nc, 0, ly as u8);
                            }
                            if ly == 0 && cy > 0 {
                                let nc = ChunkCoord { cx: chunk.coord.cx, cy: chunk.coord.cy - 1 };
                                let nidx = (cy - 1) * (chunks_x as usize) + cx;
                                border_temp_out(snap_s[nidx][lx], nc, lx as u8, (CHUNK_DIM - 1) as u8);
                            }
                            if ly + 1 == CHUNK_DIM && cy + 1 < chunks_y as usize {
                                let nc = ChunkCoord { cx: chunk.coord.cx, cy: chunk.coord.cy + 1 };
                                let nidx = (cy + 1) * (chunks_x as usize) + cx;
                                border_temp_out(snap_n[nidx][lx], nc, lx as u8, 0);
                            }
                        }

                        // Gravity-driven surface water flow using TRUE neighbor water head (never pumps uphill!)
                        let excess_water = t.water_depth_m > 0.45 || (t.water_depth_m > 0.05 && b.river_discharge <= 25.0);
                        if t.water_depth_m > 0.05 {
                            let h_here = b.elevation_m + t.elevation_delta_m + t.water_depth_m;
                            let mut best_drop = 0.05_f32;
                            let mut best_dir: Option<(isize, isize)> = None;

                            for (dx, dy) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                                let gtx = (x0 + lx) as isize + dx;
                                let gty = (y0 + ly) as isize + dy;
                                if gtx < 0 || gtx >= w as isize || gty < 0 || gty >= (chunks_y as usize * CHUNK_DIM) as isize {
                                    continue;
                                }
                                let nx = lx as isize + dx;
                                let ny = ly as isize + dy;
                                let (h_nb, nb_dug) = if nx >= 0 && nx < CHUNK_DIM as isize && ny >= 0 && ny < CHUNK_DIM as isize {
                                    let nb = &base[(gty as usize) * w + (gtx as usize)];
                                    let nli = ActiveChunk::idx(nx as usize, ny as usize);
                                    let nt = &chunk.tiles[nli];
                                    (nb.elevation_m + nt.elevation_delta_m + nt.water_depth_m, nt.elevation_delta_m < -0.05)
                                } else {
                                    // Read exact ghost-halo neighbor water surface & excavation state!
                                    let ncx = (gtx as usize) / CHUNK_DIM;
                                    let ncy = (gty as usize) / CHUNK_DIM;
                                    let nidx = ncy * (chunks_x as usize) + ncx;
                                    let snap = if dx == -1 {
                                        snap_e[nidx][ly]
                                    } else if dx == 1 {
                                        snap_w[nidx][ly]
                                    } else if dy == -1 {
                                        snap_s[nidx][lx]
                                    } else {
                                        snap_n[nidx][lx]
                                    };
                                    (snap.eff_elev_m + snap.water_depth_m, snap.dug)
                                };
                                if !excess_water && !nb_dug {
                                    continue;
                                }
                                let drop = h_here - h_nb;
                                if drop > best_drop {
                                    best_drop = drop;
                                    best_dir = Some((dx, dy));
                                }
                            }

                            if let Some((dx, dy)) = best_dir {
                                let flow = (t.water_depth_m * 0.20).min(best_drop * 0.25);
                                let flow_frac = (flow / t.water_depth_m.max(1e-4)).clamp(0.0, 0.5);
                                let adv_path = if ablate_pathogens {
                                    0.0
                                } else {
                                    t.pathogen_load * flow_frac * 0.6
                                };
                                water_delta[li] -= flow;
                                path_advect[li] -= adv_path;
                                let nx = lx as isize + dx;
                                let ny = ly as isize + dy;
                                if nx >= 0 && nx < CHUNK_DIM as isize && ny >= 0 && ny < CHUNK_DIM as isize {
                                    let nli = ActiveChunk::idx(nx as usize, ny as usize);
                                    water_delta[nli] += flow;
                                    path_advect[nli] += adv_path;
                                } else {
                                    let gtx = ((x0 + lx) as isize + dx) as usize;
                                    let gty = ((y0 + ly) as isize + dy) as usize;
                                    let dest_chunk = ChunkCoord {
                                        cx: (gtx / CHUNK_DIM) as u16,
                                        cy: (gty / CHUNK_DIM) as u16,
                                    };
                                    if dest_chunk.cx < chunks_x && dest_chunk.cy < chunks_y {
                                        border_flux.push(ChunkWaterFlux {
                                            src_chunk: chunk.coord,
                                            dest_chunk,
                                            dest_lx: (gtx % CHUNK_DIM) as u8,
                                            dest_ly: (gty % CHUNK_DIM) as u8,
                                            water_depth_m: flow,
                                            pathogen_advected: adv_path,
                                            temp_delta_c: 0.0,
                                            moisture_seep: (t.water_depth_m * 0.35).min(0.45),
                                        });
                                    }
                                }
                            }

                            // Lateral moisture seepage into adjacent soil (interior + border)
                            let seep = (t.water_depth_m * 0.35).min(0.45);
                            for (dx, dy) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                                let nx = lx as isize + dx;
                                let ny = ly as isize + dy;
                                if nx >= 0 && nx < CHUNK_DIM as isize && ny >= 0 && ny < CHUNK_DIM as isize {
                                    let nli = ActiveChunk::idx(nx as usize, ny as usize);
                                    moist_seep[nli] = moist_seep[nli].max(seep);
                                }
                            }
                        }
                    }
                }

                for ly in 0..CHUNK_DIM {
                    for lx in 0..CHUNK_DIM {
                        let li = ActiveChunk::idx(lx, ly);
                        let b = &base[(y0 + ly) * w + (x0 + lx)];
                        let t = &mut chunk.tiles[li];
                        let ambient_c = b.temperature_mean_c + seasonal_temp_offset_c;

                        t.water_depth_m = clamp_finite(t.water_depth_m + water_delta[li], 0.0, 12.0);
                        t.moisture_delta = clamp_finite((t.moisture_delta * 0.90).max(moist_seep[li]), 0.0, 0.6);
                        if t.air_flow > 0.01 {
                            t.air_flow *= 0.25;
                        }
                        if t.scent_intensity > 0.005 {
                            t.scent_intensity *= 0.82;
                        } else {
                            t.scent_intensity = 0.0;
                        }
                        let shelter_damp = 1.0 - 0.35 * clamp_finite(t.roof_occlusion, 0.0, 1.0);
                        t.temperature_c = clamp_finite(
                            t.temperature_c + temp_delta[li] + (ambient_c - t.temperature_c) * 0.18 * shelter_damp,
                            -60.0,
                            2000.0,
                        );

                        if ablate_pathogens {
                            t.pathogen_load = 0.0;
                        } else {
                            let stagnant_water = if t.water_depth_m > 0.05 && b.river_discharge < 10.0 {
                                0.0025
                            } else {
                                0.0
                            };
                            let detritus_seed = (t.detritus_mass * 0.0025).min(0.012);
                            let seed_rate = stagnant_water + detritus_seed + crowd_seed * 0.12;
                            let heat_sterilize = if t.temperature_c > 55.0 { 0.40 } else { 1.0 };
                            let decay = if t.water_depth_m > 0.05 { 0.94 } else { 0.88 };
                            t.pathogen_load = clamp_finite(
                                (t.pathogen_load + path_advect[li] + seed_rate) * decay * heat_sterilize,
                                0.0,
                                1.0,
                            );
                        }
                    }
                }
                }
            }

            let mut can_reclaim = !still_active && pop_n == 0 && chunk.marks.is_empty();
            if is_day {
                for ly in 0..CHUNK_DIM {
                    for lx in 0..CHUNK_DIM {
                        let li = ActiveChunk::idx(lx, ly);
                        let b = &base[(y0 + ly) * w + (x0 + lx)];
                        let t = &mut chunk.tiles[li];
                        let eff_elev = b.elevation_m + t.elevation_delta_m;
                        let eff_moist = clamp_finite(b.surface_moisture + t.moisture_delta, 0.0, 1.25);
                        let eff_npk = clamp_finite(b.soil_npk + (t.detritus_mass * 0.08).min(0.25), 0.0, 1.3);
                        let cap = if eff_elev > 0.0 && eff_elev < 195.0 && t.water_depth_m < 0.8 {
                            clamp_finite(eff_npk * eff_moist * 4800.0, 0.0, 5500.0)
                        } else {
                            0.0
                        };
                        if t.flora_kcal < cap {
                            t.flora_kcal = (t.flora_kcal + cap * 0.22).min(cap);
                        }
                        if t.detritus_mass > 0.001 {
                            t.detritus_mass *= 0.92;
                        }
                        if t.scent_intensity > 0.005 {
                            t.scent_intensity *= 0.45;
                        } else {
                            t.scent_intensity = 0.0;
                        }
                        if ablate_pathogens {
                            t.pathogen_load = 0.0;
                        } else if !still_active {
                            // Lightweight daily pathogen update for chunks not running hourly fluid stencils
                            let stagnant_water = if t.water_depth_m > 0.05 && b.river_discharge < 10.0 { 0.004 } else { 0.0 };
                            let detritus_seed = (t.detritus_mass * 0.004).min(0.016);
                            let seed_rate = stagnant_water + detritus_seed + crowd_seed * 0.25;
                            let decay = if t.water_depth_m > 0.05 { 0.85 } else { 0.72 };
                            t.pathogen_load = clamp_finite((t.pathogen_load + seed_rate) * decay, 0.0, 1.0);
                        }
                        if t.compaction > 0.001 {
                            t.compaction *= 0.995;
                            let target_r = base_biome_roughness(b.biome_id);
                            t.surface_roughness = clamp_finite(
                                t.surface_roughness + (target_r - t.surface_roughness) * 0.005,
                                0.05,
                                1.0,
                            );
                        }
                        if can_reclaim {
                            let eq_water = if b.river_discharge > 25.0 { 0.4 } else { 0.0 };
                            let eq_temp = b.temperature_mean_c + seasonal_temp_offset_c;
                            if t.elevation_delta_m.abs() > 0.01
                                || t.solid_wall_height > 0.01
                                || t.roof_occlusion > 0.01
                                || (t.water_depth_m - eq_water).abs() > 0.05
                                || (t.temperature_c - eq_temp).abs() > 3.0
                                || t.pathogen_load > 0.005
                                || t.detritus_mass > 0.05
                                || t.scent_intensity > 0.01
                                || t.compaction > 0.05
                            {
                                can_reclaim = false;
                            }
                        }
                    }
                }
                chunk.marks.retain_mut(|m| {
                    let b = &base[(m.y as usize) * w + (m.x as usize)];
                    m.step_weathering(b.surface_moisture, 1.0)
                });
            } else {
                can_reclaim = false;
            }

            (still_active, can_reclaim, border_flux)
        };

        let results: Vec<(bool, bool, Vec<ChunkWaterFlux>)> = if use_par {
            self.active_chunks.par_iter_mut().enumerate().map(step_one).collect()
        } else {
            self.active_chunks.iter_mut().enumerate().map(step_one).collect()
        };

        let mut all_flux: Vec<ChunkWaterFlux> = Vec::new();
        for (c_idx, (still_active, can_reclaim, mut fluxes)) in results.into_iter().enumerate() {
            if !still_active {
                self.active_physics_bitmask[c_idx / 64] &= !(1u64 << (c_idx % 64));
                if can_reclaim {
                    self.active_chunks[c_idx] = None;
                }
            }
            all_flux.append(&mut fluxes);
        }

        // Deterministic barrier drain: sort canonically including `src_chunk` so order is thread-invariant
        if !all_flux.is_empty() {
            all_flux.sort_by_key(|f| (f.dest_chunk, f.dest_ly, f.dest_lx, f.src_chunk));
            for f in all_flux {
                let ch = self.wake_chunk(f.dest_chunk);
                let li = ActiveChunk::idx(f.dest_lx as usize, f.dest_ly as usize);
                if f.water_depth_m > 0.0 {
                    ch.tiles[li].water_depth_m = clamp_finite(ch.tiles[li].water_depth_m + f.water_depth_m, 0.0, 12.0);
                }
                if f.pathogen_advected > 0.0 && !ablate_pathogens {
                    ch.tiles[li].pathogen_load = clamp_finite(ch.tiles[li].pathogen_load + f.pathogen_advected, 0.0, 1.0);
                }
                if f.temp_delta_c.abs() > 1e-4 {
                    ch.tiles[li].temperature_c = clamp_finite(ch.tiles[li].temperature_c + f.temp_delta_c, -60.0, 2000.0);
                }
                if f.moisture_seep > 0.0 {
                    ch.tiles[li].moisture_delta = ch.tiles[li].moisture_delta.max(f.moisture_seep);
                }
                ch.dirty_ticks_remaining = ch.dirty_ticks_remaining.max(8);
            }
        }
    }

    /// Count currently active (non-dormant) chunks in the bitmask.
    pub fn active_chunk_count(&self) -> usize {
        self.active_physics_bitmask
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unosim_core::Tick;

    #[test]
    fn excavation_exposes_strata_irrigation_boosts_flora_and_pathogens_ablate_cleanly() {
        let mut grid = DirtySparseGrid::new(64, 64);
        for b in &mut grid.base {
            b.elevation_m = 20.0;
            b.soil_npk = 0.6;
            b.surface_moisture = 0.2;
            b.temperature_mean_c = 22.0;
            b.strata_layers = [0, 1, 5, 6, 7, 8, 11, 11];
        }

        let top = grid.excavate_tile(TilePos { x: 31, y: 10 }, 0.5);
        assert_eq!(top, 0);
        let _deep = grid.excavate_tile(TilePos { x: 31, y: 10 }, 2.0);
        let deeper = grid.excavate_tile(TilePos { x: 31, y: 10 }, 2.0);
        assert!(deeper >= 5, "excavating 4.5m should expose subsurface layer >= 5, got {deeper}");

        {
            let ch = grid.wake_chunk(ChunkCoord { cx: 0, cy: 0 });
            ch.tiles[ActiveChunk::idx(31, 12)].water_depth_m = 1.5;
            ch.tiles[ActiveChunk::idx(31, 12)].pathogen_load = 0.6;
            ch.tiles[ActiveChunk::idx(10, 10)].detritus_mass = 2.0;
            ch.tiles[ActiveChunk::idx(10, 10)].water_depth_m = 0.2;
        }
        grid.base[12 * 64 + 32].elevation_m = 15.0;

        let pops = [20u32, 0, 0, 0];
        grid.step_active_physics_ex(Tick(6), false, Some(&pops), true, 0.0);
        let nb = grid.active_chunks[grid.chunk_index(ChunkCoord { cx: 1, cy: 0 })]
            .as_ref()
            .expect("neighbor chunk woken");
        let spilled = nb.tiles[ActiveChunk::idx(0, 12)].water_depth_m;
        assert!(spilled > 0.05, "water must flow across border, got {spilled}");
        assert!(
            nb.tiles[ActiveChunk::idx(0, 12)].pathogen_load > 0.01,
            "flowing water must advect pathogens across chunk borders"
        );

        let path_active = grid.active_chunks[0].as_ref().unwrap().tiles[ActiveChunk::idx(10, 10)].pathogen_load;
        assert!(path_active > 0.005);

        grid.step_active_physics_ex(Tick(12), true, Some(&pops), true, 0.0);
        let path_ablated = grid.active_chunks[0].as_ref().unwrap().tiles[ActiveChunk::idx(10, 10)].pathogen_load;
        assert_eq!(path_ablated, 0.0);
    }

    #[test]
    fn closed_basin_conserves_water_and_never_pumps_uphill_across_seams() {
        let mut grid = DirtySparseGrid::new(64, 64);
        // Surround the 2-tile cross-seam channel (31,10)-(32,10) with high banks (30m)
        // so water can only exchange across the chunk seam between (31,10) and (32,10)
        for b in &mut grid.base {
            b.elevation_m = 30.0;
            b.temperature_mean_c = 20.0;
        }
        grid.base[10 * 64 + 31].elevation_m = 20.0;
        grid.base[10 * 64 + 32].elevation_m = 20.0;
        // Shallow pond on x=31 (head=20.6m) next to DEEPER lake on x=32 (head=25.0m)
        {
            let c0 = grid.wake_chunk(ChunkCoord { cx: 0, cy: 0 });
            c0.tiles[ActiveChunk::idx(31, 10)].water_depth_m = 0.6;
        }
        {
            let c1 = grid.wake_chunk(ChunkCoord { cx: 1, cy: 0 });
            c1.tiles[ActiveChunk::idx(0, 10)].water_depth_m = 5.0;
        }
        let sum_water = |g: &DirtySparseGrid| -> f32 {
            g.active_chunks
                .iter()
                .flatten()
                .flat_map(|c| c.tiles.iter())
                .map(|t| t.water_depth_m)
                .sum()
        };
        let init_water = sum_water(&grid);
        grid.step_active_physics_ex(Tick(6), true, None, true, 0.0);
        let end_water = sum_water(&grid);
        assert!(
            (init_water - end_water).abs() < 1e-3,
            "closed basin must strictly conserve water mass ({init_water} vs {end_water})"
        );
        // Water must flow FROM deeper x=32 (head=25m) INTO shallower x=31 (head=20.6m), NEVER uphill!
        let w_left = grid.active_chunks[0].as_ref().unwrap().tiles[ActiveChunk::idx(31, 10)].water_depth_m;
        assert!(w_left > 0.6, "deeper neighbor lake must flow into shallower tile, not reverse uphill");
    }

    #[test]
    fn thermal_diffusion_propagates_across_seams_and_stays_bounded() {
        let mut grid = DirtySparseGrid::new(64, 64);
        for b in &mut grid.base {
            b.elevation_m = 20.0;
            b.temperature_mean_c = 20.0;
        }
        {
            let c0 = grid.wake_chunk(ChunkCoord { cx: 0, cy: 0 });
            // Uniformly hot chunk (every tile 120 C) must STILL conduct across seam into 20 C neighbor!
            for t in &mut c0.tiles {
                t.temperature_c = 120.0;
            }
        }
        let _ = grid.wake_chunk(ChunkCoord { cx: 1, cy: 0 });
        grid.step_active_physics_ex(Tick(6), true, None, true, 0.0);
        let nb_temp = grid.active_chunks[1].as_ref().unwrap().tiles[ActiveChunk::idx(0, 10)].temperature_c;
        assert!(nb_temp > 25.0 && nb_temp < 120.0, "uniformly hot chunk must conduct heat across seam: got {nb_temp}");
    }
}
