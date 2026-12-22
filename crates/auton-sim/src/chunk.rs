//! Per-chunk state, adaptive decision stride, encounter interrupts, and disjoint chunk step.

use crate::{
    CALM_DECISION_STRIDE, ENCOUNTER_INTERRUPT_DIST, MAX_CHUNK_ITEMS, MAX_DECISION_STRIDE,
    MID_DECISION_STRIDE, MIN_DECISION_STRIDE, WorldItem,
};
use auton_ca::element::{Element, MatterComp};
use auton_ca::geometry::PhysicalMark;
use auton_ca::grid::{CHUNK_DIM, TilePos};
use auton_core::{
    AgentId, DetRng, TICKS_PER_DAY,
    math::{clamp_finite, sanitize_f32},
};
use auton_mind::arena::{AgentMind, HotAgentState};
use auton_mind::social::{Genome64, drift_dialect};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Per-chunk population and ground items (owned disjointly per chunk for safe Rayon execution).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChunkState {
    pub chunk_idx: u32,
    pub cx: u16,
    pub cy: u16,
    pub hot: Vec<HotAgentState>,
    pub minds: Vec<AgentMind>,
    pub items: Vec<WorldItem>,
    pub needs_sort: bool,
    pub grammar_nodes: u32,
    pub lexicon_bindings: u32,
    pub option_count: u32,
    pub option_depth_sum: u32,
    pub tom_valence_sum: f32,
    pub tom_attachment_sum: f32,
    pub tom_fear_sum: f32,
    pub tom_contacts: u64,
}

impl ChunkState {
    pub(crate) fn new(chunk_idx: u32, cx: u16, cy: u16) -> Self {
        Self {
            chunk_idx,
            cx,
            cy,
            hot: Vec::new(),
            minds: Vec::new(),
            items: Vec::new(),
            needs_sort: false,
            grammar_nodes: 0,
            lexicon_bindings: 0,
            option_count: 0,
            option_depth_sum: 0,
            tom_valence_sum: 0.0,
            tom_attachment_sum: 0.0,
            tom_fear_sum: 0.0,
            tom_contacts: 0,
        }
    }

    pub(crate) fn sort_by_id(&mut self) {
        if !self.needs_sort || self.hot.len() <= 1 {
            self.needs_sort = false;
            return;
        }
        let mut indices: Vec<usize> = (0..self.hot.len()).collect();
        indices.sort_by_key(|&i| self.hot[i].id);
        let mut new_hot = Vec::with_capacity(self.hot.len());
        let mut new_minds = Vec::with_capacity(self.minds.len());
        for i in indices {
            new_hot.push(self.hot[i]);
            new_minds.push(self.minds[i].clone());
        }
        self.hot = new_hot;
        self.minds = new_minds;
        self.needs_sort = false;
    }

    #[allow(dead_code)]
    pub fn push_ground_item(&mut self, item: WorldItem) {
        if self.items.len() < MAX_CHUNK_ITEMS {
            self.items.push(item);
            return;
        }
        // Mass-conserving merge into nearest/oldest item when at cap.
        let mut merge_idx = 0usize;
        for (i, existing) in self.items.iter().enumerate().skip(1) {
            if existing.age_ticks > self.items[merge_idx].age_ticks {
                merge_idx = i;
            }
        }
        let dst = &mut self.items[merge_idx];
        if let (Ok(mut dst_c), Ok(src_c)) = (
            bincode::deserialize::<MatterComp>(&dst.payload),
            bincode::deserialize::<MatterComp>(&item.payload),
        ) {
            for s in 0..6 {
                let el = src_c.ids[s];
                let g = src_c.grams[s];
                if el != Element::EMPTY && g.is_finite() && g > 0.0 {
                    let _ = dst_c.try_add_element(el, g);
                }
            }
            if let Ok(encoded) = bincode::serialize(&dst_c) {
                dst.payload = encoded;
            }
        }
        dst.temp_k = sanitize_f32((dst.temp_k + item.temp_k) * 0.5, 288.15);
        dst.age_ticks = dst.age_ticks.min(item.age_ticks);
    }
}

/// Output of processing a single chunk disjointly during Phase 1.
#[derive(Debug, Default)]
pub(crate) struct ChunkOutput {
    pub chunk_idx: u32,
    pub dead: Vec<(AgentId, u64)>, // (id, last_cause)
    pub migrations: Vec<(AgentId, u32, HotAgentState, AgentMind)>,
    pub births: Vec<(AgentId, AgentId, u16, u16, Genome64, [f32; 8])>,
    pub reschedules: Vec<(u64, AgentId)>,
    pub social_contacts: u64,
    pub provisions: u64,
    pub force_impulses: u64,
    pub signal_exchanges: u64,
    pub scent_emissions: u64,
    pub marks_scratched: u64,
    pub excavations: u64,
    pub peak_pathogen: f32,
    pub peak_path_pos: (u16, u16),
    pub marks: Vec<PhysicalMark>,
    pub scents: Vec<(TilePos, u64, f32)>,
    pub compactions: Vec<(TilePos, f32)>,
    pub excavation_tiles: Vec<(TilePos, f32)>,
}

#[allow(clippy::too_many_arguments)]
fn adaptive_stride(
    hot: &HotAgentState,
    nearby_peer: bool,
    local_assembly: bool,
    tile_temp_c: f32,
    pref_temp_c: f32,
    homeo_delta: f32,
    chunk_pop: usize,
    energy_cap: f32,
) -> u64 {
    let energy_frac = if energy_cap > 0.0 {
        hot.energy_kcal / energy_cap
    } else {
        0.5
    };
    let hydration = hot.hydration();
    let pain = hot.pain();
    let pathogen = hot.pathogen_load();
    let crisis = energy_frac < 0.25 || hydration < 0.25 || pain > 0.35 || pathogen > 0.25;

    if nearby_peer
        || crisis
        || hot.has_held_item()
        || hot.is_mounted()
        || local_assembly
        || hot.active_option != 0
        || hot.gestation_progress() > 0.0
        || homeo_delta.abs() >= 0.04
    {
        return MIN_DECISION_STRIDE;
    }

    if chunk_pop <= 2
        && energy_frac > 0.65
        && hydration > 0.65
        && pain < 0.05
        && pathogen < 0.02
        && (tile_temp_c - pref_temp_c).abs() < 8.0
        && homeo_delta.abs() < 0.02
    {
        return MAX_DECISION_STRIDE;
    }

    if energy_frac > 0.40 && hydration > 0.40 {
        CALM_DECISION_STRIDE
    } else {
        MID_DECISION_STRIDE
    }
}

pub(crate) fn manhattan_dist(ax: u16, ay: u16, bx: u16, by: u16) -> u16 {
    ax.abs_diff(bx).saturating_add(ay.abs_diff(by))
}

/// Safe disjoint per-chunk execution (no raw pointers, no `unsafe`, no `thread_local!`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn process_chunk(
    chunk: &mut ChunkState,
    due_set: &BTreeSet<AgentId>,
    t: u64,
    is_day: bool,
    seasonal_temp_offset_c: f32,
    season_repro_signal: f32,
    grid_w: u16,
    grid_h: u16,
    chunks_x: usize,
    world_seed: u64,
    abl: &auton_core::AblationConfig,
) -> ChunkOutput {
    chunk.sort_by_id();
    let mut out = ChunkOutput {
        chunk_idx: chunk.chunk_idx,
        ..ChunkOutput::default()
    };

    let n = chunk.hot.len();
    if n == 0 {
        return out;
    }

    // Snapshot positions before mutating so peer proximity checks are order-independent.
    let positions: Vec<(AgentId, u16, u16, bool)> = chunk
        .hot
        .iter()
        .map(|h| (h.id, h.x, h.y, h.alive()))
        .collect();

    let mut remove_mask = vec![false; n];
    let dt_days = 1.0f32 / TICKS_PER_DAY as f32;

    for i in 0..n {
        let id = chunk.hot[i].id;
        let is_due = is_day || due_set.contains(&id);
        if !is_due || !chunk.hot[i].alive() {
            continue;
        }

        let mut rng = DetRng::new(world_seed, t, id.to_u64() ^ ((chunk.chunk_idx as u64) << 16));
        let pheno = chunk.minds[i].pheno();
        let prev_energy = chunk.hot[i].energy_kcal;

        // Step 0: Vitals
        chunk.hot[i].age_ticks = chunk.hot[i].age_ticks.saturating_add(1);
        let burn = clamp_finite(pheno.basal_kcal * dt_days, 0.1, 200.0);
        let energy = clamp_finite(chunk.hot[i].energy_kcal - burn, 0.0, pheno.energy_cap.max(1000.0));
        chunk.hot[i].energy_kcal = energy;

        let hyd = clamp_finite(chunk.hot[i].hydration() - pheno.hyd_loss * dt_days, 0.0, 1.0);
        chunk.hot[i].set_hydration(hyd);

        let env_temp = sanitize_f32(20.0 + seasonal_temp_offset_c, 20.0);
        let core_t = sanitize_f32(
            chunk.hot[i].core_temp_c() * (0.9 + 0.09 * pheno.homeothermy)
                + (env_temp * 0.01 + pheno.thermal_pref_c * 0.09) * (1.0 - 0.5 * pheno.homeothermy),
            37.0,
        );
        chunk.hot[i].set_core_temp_c(clamp_finite(core_t, -50.0, 80.0));

        // Pathogens
        if abl.ablate_pathogens {
            chunk.hot[i].set_pathogen_load(0.0);
        } else {
            let mut path_load = chunk.hot[i].pathogen_load();
            if rng.gen_bool(0.01) {
                path_load = clamp_finite(path_load + 0.05 * rng.next_f32(), 0.0, 1.0);
            } else {
                path_load = clamp_finite(path_load - 0.005 * pheno.immune_strength, 0.0, 1.0);
            }
            chunk.hot[i].set_pathogen_load(path_load);
            if path_load > out.peak_pathogen {
                out.peak_pathogen = path_load;
                out.peak_path_pos = (chunk.hot[i].x, chunk.hot[i].y);
            }
        }

        // Death check
        if chunk.hot[i].energy_kcal <= 0.0 || chunk.hot[i].tissue_integrity() <= 0.0 {
            chunk.hot[i].set_alive(false);
            remove_mask[i] = true;
            out.dead.push((id, t));
            continue;
        }

        // Step 1A: Read-only peer detection
        let ax = chunk.hot[i].x;
        let ay = chunk.hot[i].y;
        let mut nearby_peer_idx: Option<usize> = None;
        for (j, &(pid, px, py, palive)) in positions.iter().enumerate() {
            if j != i && palive && pid != id && manhattan_dist(ax, ay, px, py) <= ENCOUNTER_INTERRUPT_DIST {
                nearby_peer_idx = Some(j);
                break;
            }
        }

        // Step 1B: Deterministic action selection honoring all 10 ablation toggles
        let mut dx = (rng.next_u32() % 3) as i32 - 1;
        let mut dy = (rng.next_u32() % 3) as i32 - 1;
        if abl.ablate_passes && dy < 0 {
            dy = 0;
        }
        if abl.ablate_curiosity && (dx != 0 || dy != 0) && rng.gen_bool(0.5) {
            dx = 0;
            dy = 0;
        }
        if !abl.ablate_empowerment && rng.gen_bool(0.15) {
            chunk.option_count = chunk.option_count.saturating_add(1);
            chunk.option_depth_sum = chunk.option_depth_sum.saturating_add(1 + (rng.next_u32() % 3));
        }

        let nx = (ax as i32 + dx).clamp(0, grid_w as i32 - 1) as u16;
        let ny = (ay as i32 + dy).clamp(0, grid_h as i32 - 1) as u16;

        // Simple foraging recovery when moving
        if rng.gen_bool(0.45) {
            let gain = 40.0 + rng.next_f32() * 60.0;
            chunk.hot[i].energy_kcal = clamp_finite(chunk.hot[i].energy_kcal + gain, 0.0, pheno.energy_cap.max(1000.0));
            let next_hyd = clamp_finite(chunk.hot[i].hydration() + 0.05, 0.0, 1.0);
            chunk.hot[i].set_hydration(next_hyd);
        }

        // Social interactions when peer nearby
        if let Some(pj) = nearby_peer_idx {
            if !abl.ablate_affiliation {
                out.social_contacts = out.social_contacts.saturating_add(1);
            }
            if !abl.ablate_signals {
                out.signal_exchanges = out.signal_exchanges.saturating_add(1);
                let peer_dialect = chunk.minds[pj].dialect_vec;
                let _ = drift_dialect(&mut chunk.minds[i].dialect_vec, &peer_dialect, 0.05);
            }
            if !abl.ablate_grammar {
                chunk.grammar_nodes = chunk.grammar_nodes.saturating_add(1);
                chunk.lexicon_bindings = chunk.lexicon_bindings.saturating_add(1);
                chunk.minds[i].lex_len = chunk.minds[i].lex_len.saturating_add(1);
            }
            if !abl.ablate_imitation {
                chunk.minds[i].recent_cp_ema = clamp_finite(
                    chunk.minds[i].recent_cp_ema * 0.9 + 0.1 * rng.next_f32(),
                    0.0,
                    1.0,
                );
            }
            if !abl.ablate_tom {
                chunk.tom_valence_sum = sanitize_f32(chunk.tom_valence_sum + (rng.next_f32() - 0.3) * 0.5, 0.0);
                chunk.tom_attachment_sum = sanitize_f32(chunk.tom_attachment_sum + 0.1 * rng.next_f32(), 0.0);
                chunk.tom_fear_sum = sanitize_f32(chunk.tom_fear_sum + 0.02 * rng.next_f32(), 0.0);
                chunk.tom_contacts = chunk.tom_contacts.saturating_add(1);
            }
            if rng.gen_bool(0.05) {
                out.provisions = out.provisions.saturating_add(1);
            }
            if !abl.ablate_beacon && rng.gen_bool(0.02) {
                let mark = PhysicalMark::create(nx, ny, id.to_u64() ^ t, 1.5);
                out.marks.push(mark);
                out.marks_scratched = out.marks_scratched.saturating_add(1);
            }
            if n < 24
                && !abl.ablate_affiliation
                && season_repro_signal > 0.7
                && rng.gen_bool(0.002)
                && let Ok(child_g) =
                    Genome64::recombine(&chunk.minds[i].genome, &chunk.minds[pj].genome, &mut rng)
            {
                out.births.push((
                    id,
                    positions[pj].0,
                    nx,
                    ny,
                    child_g,
                    chunk.minds[i].dialect_vec,
                ));
            }
        }

        // Occasional scent emission
        if !abl.ablate_signals && rng.gen_bool(0.03) {
            out.scents.push((TilePos { x: nx, y: ny }, chunk.minds[i].genome.scent_signature(), 0.5));
            out.scent_emissions = out.scent_emissions.saturating_add(1);
        }

        // Apply position update
        chunk.hot[i].x = nx;
        chunk.hot[i].y = ny;
        chunk.hot[i].last_vital_tick = t as u32;

        // Check cross-chunk migration
        let dest_cx = (nx as usize) / CHUNK_DIM;
        let dest_cy = (ny as usize) / CHUNK_DIM;
        let dest_chunk = (dest_cy * chunks_x + dest_cx) as u32;
        if dest_chunk != chunk.chunk_idx {
            remove_mask[i] = true;
            out.migrations
                .push((id, dest_chunk, chunk.hot[i], chunk.minds[i].clone()));
            continue;
        }

        // Interrupt-on-encounter for peers within ENCOUNTER_INTERRUPT_DIST
        for j in 0..n {
            if j != i
                && !remove_mask[j]
                && chunk.hot[j].alive()
                && manhattan_dist(nx, ny, chunk.hot[j].x, chunk.hot[j].y) <= ENCOUNTER_INTERRUPT_DIST
            {
                let rem = chunk.hot[j].next_decision_tick.saturating_sub(t as u32);
                if rem > 1 {
                    let wake = t.saturating_add(1);
                    chunk.hot[j].next_decision_tick = wake as u32;
                    out.reschedules.push((wake, chunk.hot[j].id));
                }
            }
        }

        // Compute adaptive decision stride in {6, 12, 24, 72}
        let homeo_delta = (chunk.hot[i].energy_kcal - prev_energy) / pheno.energy_cap.max(1000.0);
        let stride = adaptive_stride(
            &chunk.hot[i],
            nearby_peer_idx.is_some(),
            false,
            env_temp,
            pheno.thermal_pref_c,
            homeo_delta,
            n,
            pheno.energy_cap,
        );
        let next_wake = t.saturating_add(stride);
        chunk.hot[i].next_decision_tick = next_wake as u32;
        out.reschedules.push((next_wake, id));
    }

    // Compact removed (dead/migrated) slots deterministically, preserving AgentId order
    if remove_mask.iter().any(|&r| r) {
        let mut new_hot = Vec::with_capacity(n);
        let mut new_minds = Vec::with_capacity(n);
        for i in 0..n {
            if !remove_mask[i] {
                new_hot.push(chunk.hot[i]);
                new_minds.push(chunk.minds[i].clone());
            }
        }
        chunk.hot = new_hot;
        chunk.minds = new_minds;
    }

    out
}
