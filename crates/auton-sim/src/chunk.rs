//! per-chunk state, adaptive decision stride, and disjoint chunk step

use crate::{
    CALM_DECISION_STRIDE, ENCOUNTER_INTERRUPT_DIST, MAX_CHUNK_ITEMS, MAX_DECISION_STRIDE,
    MID_DECISION_STRIDE, MIN_DECISION_STRIDE, WorldItem,
};
use auton_ca::ecology::pathogen_exposure_risk;
use auton_ca::element::{Element, MatterComp};
use auton_ca::geometry::PhysicalMark;
use auton_ca::grid::{CHUNK_DIM, CHUNK_TILES, StaticBaseGrid, TilePos};
use auton_core::{
    AgentId, DetRng, TICKS_PER_DAY, TICKS_PER_YEAR,
    math::{clamp_finite, sanitize_f32},
};
use auton_mind::arena::{AgentHandles, AgentMind, HotAgentState, ObservableSurface};
use auton_mind::belief::{ChunkTile, Episode, record_episode_slice};
use auton_mind::empowerment::{
    ForwardTransition, estimate_empowerment, outcome_bucket, predict_action_stats,
    quantize_context_and_external, update_forward_slice,
};
use auton_mind::grammar::{
    ExprNode, LexiconEntry, PeerPattern, active_expr_count, bind_lexicon_slice, decode_symbol,
    intern_expr_slice,
};
use auton_mind::options::{MotorPrim, ObservedMotorTrace, TypedOption, imitate_observed_slice};
use auton_mind::slab::MindSlab;
use auton_mind::social::{
    Genome64, LocomotionMode, ReproMode, TomModel, dialect_quantized_u16, drift_dialect, find_tom,
    record_social_slice, rehash_tom_slice,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// read-only slice of local active ca tile state passed into a chunk step
#[derive(Debug, Clone)]
pub(crate) struct LocalCaSnapshot {
    pub water_depth_m: [f32; CHUNK_TILES],
    pub temperature_c: [f32; CHUNK_TILES],
    pub flora_kcal: [f32; CHUNK_TILES],
    pub pathogen_load: [f32; CHUNK_TILES],
    pub elev_delta_m: [f32; CHUNK_TILES],
    pub wall_height: [f32; CHUNK_TILES],
    pub shelter_mask: [u8; CHUNK_TILES],
    pub mount_mask: [u8; CHUNK_TILES],
    pub em_pulse_here: bool,
}

/// snapshot of an agent's slab slices for safe cross-chunk migration
#[derive(Debug, Clone)]
pub(crate) struct MindSnapshot {
    pub episodes: Vec<Episode>,
    pub forward: Vec<ForwardTransition>,
    pub options: Vec<TypedOption>,
    pub grammar: Vec<ExprNode>,
    pub lexicon: Vec<LexiconEntry>,
    pub toms: Vec<TomModel>,
}

/// owned disjointly per chunk so rayon can step chunks in parallel
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChunkState {
    pub chunk_idx: u32,
    pub cx: u16,
    pub cy: u16,
    pub hot: Vec<HotAgentState>,
    pub minds: Vec<AgentMind>,
    pub repro_cooldown: Vec<u32>,
    pub gestations: Vec<(AgentId, Genome64, Option<AgentId>)>,
    pub slab: MindSlab,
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
            repro_cooldown: Vec::new(),
            gestations: Vec::new(),
            slab: MindSlab::default(),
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

    pub(crate) fn ensure_vec_parity(&mut self) {
        if self.repro_cooldown.len() != self.hot.len() {
            self.repro_cooldown.resize(self.hot.len(), 0);
        }
    }

    pub(crate) fn alloc_agent_mind(&mut self, mind: &mut AgentMind) {
        if mind.handles.episodes.is_null()
            && let Ok(h) = self.slab.episodes.alloc(0)
        {
            mind.handles.episodes = h;
        }
        if mind.handles.forward.is_null()
            && let Ok(h) = self.slab.forward.alloc(0)
        {
            mind.handles.forward = h;
        }
        if mind.handles.options.is_null()
            && let Ok(h) = self.slab.options.alloc(0)
        {
            if let Ok(slice) = self.slab.options.slice_mut(h)
                && slice.len() >= 2
            {
                if let Ok(opt) = TypedOption::single(MotorPrim::Ingest, 0, 0) {
                    slice[0] = opt;
                }
                if let Ok(opt) = TypedOption::single(MotorPrim::Rest, 0, 0) {
                    slice[1] = opt;
                }
                mind.opt_mask |= 0b11;
            }
            mind.handles.options = h;
        }
        if mind.handles.grammar.is_null()
            && let Ok(h) = self.slab.grammar.alloc(0)
        {
            mind.handles.grammar = h;
        }
        if mind.handles.lexicon.is_null()
            && let Ok(h) = self.slab.lexicon.alloc(0)
        {
            mind.handles.lexicon = h;
        }
        if mind.handles.toms.is_null()
            && let Ok(h) = self.slab.toms.alloc(0)
        {
            mind.handles.toms = h;
        }
    }

    pub(crate) fn export_mind_snapshot(&self, handles: AgentHandles) -> MindSnapshot {
        let episodes = self.slab.episodes.slice(handles.episodes).map(<[_]>::to_vec).unwrap_or_default();
        let forward = self.slab.forward.slice(handles.forward).map(<[_]>::to_vec).unwrap_or_default();
        let options = self.slab.options.slice(handles.options).map(<[_]>::to_vec).unwrap_or_default();
        let grammar = self.slab.grammar.slice(handles.grammar).map(<[_]>::to_vec).unwrap_or_default();
        let lexicon = self.slab.lexicon.slice(handles.lexicon).map(<[_]>::to_vec).unwrap_or_default();
        let toms = self.slab.toms.slice(handles.toms).map(<[_]>::to_vec).unwrap_or_default();
        MindSnapshot {
            episodes,
            forward,
            options,
            grammar,
            lexicon,
            toms,
        }
    }

    pub(crate) fn import_mind_snapshot(&mut self, mind: &mut AgentMind, snap: &MindSnapshot) {
        mind.handles = AgentHandles::default();
        if !snap.episodes.is_empty()
            && let Ok(h) = self.slab.episodes.import_slice(&snap.episodes)
        {
            mind.handles.episodes = h;
        }
        if !snap.forward.is_empty()
            && let Ok(h) = self.slab.forward.import_slice(&snap.forward)
        {
            mind.handles.forward = h;
        }
        if !snap.options.is_empty()
            && let Ok(h) = self.slab.options.import_slice(&snap.options)
        {
            mind.handles.options = h;
        }
        if !snap.grammar.is_empty()
            && let Ok(h) = self.slab.grammar.import_slice(&snap.grammar)
        {
            mind.handles.grammar = h;
        }
        if !snap.lexicon.is_empty()
            && let Ok(h) = self.slab.lexicon.import_slice(&snap.lexicon)
        {
            mind.handles.lexicon = h;
        }
        if !snap.toms.is_empty()
            && let Ok(h) = self.slab.toms.import_slice(&snap.toms)
        {
            mind.handles.toms = h;
        }
        self.alloc_agent_mind(mind);
    }

    pub(crate) fn free_agent_handles(&mut self, handles: AgentHandles) {
        let _ = self.slab.free_agent(handles);
    }

    pub(crate) fn sort_by_id(&mut self) {
        self.ensure_vec_parity();
        if !self.needs_sort || self.hot.len() <= 1 {
            self.needs_sort = false;
            return;
        }
        let mut indices: Vec<usize> = (0..self.hot.len()).collect();
        indices.sort_by_key(|&i| self.hot[i].id);
        let mut new_hot = Vec::with_capacity(self.hot.len());
        let mut new_minds = Vec::with_capacity(self.minds.len());
        let mut new_cd = Vec::with_capacity(self.repro_cooldown.len());
        for i in indices {
            new_hot.push(self.hot[i]);
            new_minds.push(self.minds[i].clone());
            new_cd.push(self.repro_cooldown[i]);
        }
        self.hot = new_hot;
        self.minds = new_minds;
        self.repro_cooldown = new_cd;
        self.needs_sort = false;
    }

    #[allow(dead_code)]
    pub fn push_ground_item(&mut self, item: WorldItem) {
        if self.items.len() < MAX_CHUNK_ITEMS {
            self.items.push(item);
            return;
        }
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

pub(crate) struct MigrationPayload {
    pub id: AgentId,
    pub dest_chunk: u32,
    pub hot: HotAgentState,
    pub mind: AgentMind,
    pub snap: MindSnapshot,
    pub repro_cd: u32,
    pub gestation: Option<(Genome64, Option<AgentId>)>,
}

pub(crate) type BirthPayload = (AgentId, Option<AgentId>, u16, u16, Genome64, [f32; 8]);

#[derive(Default)]
pub(crate) struct ChunkOutput {
    pub chunk_idx: u32,
    pub dead: Vec<(AgentId, u64)>,
    pub migrations: Vec<MigrationPayload>,
    pub births: Vec<BirthPayload>,
    pub reschedules: Vec<(u64, AgentId)>,
    pub flora_deltas: Vec<(usize, f32)>,
    pub pathogen_sheds: Vec<(usize, f32)>,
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
    pub new_assemblies: Vec<(u16, u16, f32, u8, u8)>,
}

#[inline]
pub(crate) fn tile_passable_for(loco: LocomotionMode, eff_elev: f32, water_d: f32, wall_h: f32) -> bool {
    let (min_e, max_e, max_w, max_wall) = match loco {
        LocomotionMode::Terrestrial => (0.0, 175.0, 1.2, 1.5),
        LocomotionMode::Amphibious => (-8.0, 160.0, 5.0, 1.2),
        LocomotionMode::Climbing => (0.0, 260.0, 1.0, 3.0),
    };
    eff_elev > min_e && eff_elev <= max_e && water_d < max_w && wall_h < max_wall
}

#[inline]
pub(crate) fn manhattan_dist(ax: u16, ay: u16, bx: u16, by: u16) -> u16 {
    ax.abs_diff(bx).saturating_add(ay.abs_diff(by))
}

#[inline]
fn query_local_tile(
    chunk_cx: u16,
    chunk_cy: u16,
    tx: usize,
    ty: usize,
    base: &StaticBaseGrid,
    ca: Option<&LocalCaSnapshot>,
    seasonal_temp_offset_c: f32,
) -> (f32, f32, f32, f32, f32, f32, f32) {
    let bt = base.get(tx, ty);
    let in_chunk = (tx / CHUNK_DIM) == chunk_cx as usize && (ty / CHUNK_DIM) == chunk_cy as usize;
    if in_chunk && let Some(c) = ca {
        let li = (ty % CHUNK_DIM) * CHUNK_DIM + (tx % CHUNK_DIM);
        return (
            bt.elevation_m() + c.elev_delta_m[li],
            c.water_depth_m[li],
            c.temperature_c[li],
            c.flora_kcal[li],
            c.pathogen_load[li],
            c.wall_height[li],
            bt.surface_moisture(),
        );
    }
    let elev = bt.elevation_m();
    let moisture = bt.surface_moisture();
    let temp = bt.temperature_mean_c() + seasonal_temp_offset_c;
    let flora = if elev > 0.0 && moisture > 0.12 {
        (moisture * bt.soil_npk() * 4_200.0).min(4_800.0)
    } else {
        0.0
    };
    let water = if elev <= 0.0 {
        (-elev).max(0.5)
    } else if bt.river_discharge() > 0.5 {
        (bt.river_discharge() * 0.15).min(2.5)
    } else {
        0.0
    };
    (elev, water, temp, flora, 0.0, 0.0, moisture)
}

#[allow(clippy::too_many_arguments)]
fn adaptive_stride(
    hot: &HotAgentState,
    nearby_peer: bool,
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn process_chunk(
    chunk: &mut ChunkState,
    due_set: &BTreeSet<AgentId>,
    base: &StaticBaseGrid,
    ca: Option<&LocalCaSnapshot>,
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
    chunk.ensure_vec_parity();
    chunk.sort_by_id();
    let mut out = ChunkOutput {
        chunk_idx: chunk.chunk_idx,
        ..ChunkOutput::default()
    };

    let n = chunk.hot.len();
    if n == 0 {
        return out;
    }

    let mut local_flora_remaining = [0.0f32; CHUNK_TILES];
    if let Some(c) = ca {
        local_flora_remaining = c.flora_kcal;
    } else {
        for ly in 0..CHUNK_DIM {
            for lx in 0..CHUNK_DIM {
                let tx = (chunk.cx as usize) * CHUNK_DIM + lx;
                let ty = (chunk.cy as usize) * CHUNK_DIM + ly;
                let (_, _, _, flora, _, _, _) =
                    query_local_tile(chunk.cx, chunk.cy, tx, ty, base, None, seasonal_temp_offset_c);
                local_flora_remaining[ly * CHUNK_DIM + lx] = flora;
            }
        }
    }

    let positions: Vec<(AgentId, u16, u16, bool)> = chunk
        .hot
        .iter()
        .map(|h| (h.id, h.x, h.y, h.alive()))
        .collect();

    let mut remove_mask = vec![false; n];
    let mut pending_free = Vec::new();

    for i in 0..n {
        let id = chunk.hot[i].id;
        let is_due = is_day || due_set.contains(&id);
        if !is_due || !chunk.hot[i].alive() {
            continue;
        }

        let mut rng = DetRng::new(world_seed, t, id.to_u64() ^ ((chunk.chunk_idx as u64) << 16));
        let pheno = chunk.minds[i].pheno();
        let cap_kcal = pheno.energy_cap.max(600.0);

        // dt-proportional vital integration
        let dt_ticks = t.saturating_sub(chunk.hot[i].last_vital_tick as u64).clamp(1, 144) as f32;
        let dt_days = dt_ticks / (TICKS_PER_DAY as f32);
        chunk.hot[i].last_vital_tick = t as u32;
        chunk.hot[i].age_ticks = chunk.hot[i].age_ticks.saturating_add(dt_ticks as u32);

        let ax = chunk.hot[i].x;
        let ay = chunk.hot[i].y;
        let li = ((ay as usize) % CHUNK_DIM) * CHUNK_DIM + ((ax as usize) % CHUNK_DIM);
        let (tile_elev, tile_water, tile_temp_c, _, tile_pathogen, _tile_wall, tile_moisture) =
            query_local_tile(
                chunk.cx,
                chunk.cy,
                ax as usize,
                ay as usize,
                base,
                ca,
                seasonal_temp_offset_c,
            );
        let tile_flora = local_flora_remaining[li];

        let age_y = (chunk.hot[i].age_ticks as f32) / (TICKS_PER_YEAR as f32);
        let age_scale = if age_y < pheno.maturity_years * 0.7 {
            0.55
        } else {
            1.0
        };
        let gest_now = chunk.hot[i].gestation_progress();
        let gest_scale = if gest_now > 0.0 { 1.12 } else { 1.0 };

        let prev_homeo = (chunk.hot[i].energy_kcal / cap_kcal)
            + chunk.hot[i].hydration()
            + chunk.hot[i].tissue_integrity()
            - chunk.hot[i].pain();

        let sleep_scale = if chunk.hot[i].sleep_ticks > 0 { 0.60 } else { 1.0 };
        let basal_burn = pheno.basal_kcal * age_scale * gest_scale * sleep_scale * dt_days;
        chunk.hot[i].energy_kcal = clamp_finite(chunk.hot[i].energy_kcal - basal_burn, 0.0, cap_kcal * 1.1);
        let mut hyd = clamp_finite(chunk.hot[i].hydration() - pheno.hyd_loss * dt_days, 0.0, 1.0);

        let target_core = pheno.thermal_pref_c * pheno.homeothermy + tile_temp_c * (1.0 - pheno.homeothermy);
        let core_t = clamp_finite(
            chunk.hot[i].core_temp_c()
                + (target_core - chunk.hot[i].core_temp_c()) * (0.25 * dt_days).min(0.6),
            -20.0,
            60.0,
        );
        let sheltered = ca.is_some_and(|c| c.shelter_mask[li] != 0);
        let t_err = (tile_temp_c - pheno.thermal_pref_c).abs();
        let mut integrity = chunk.hot[i].tissue_integrity();
        let mut pain = chunk.hot[i].pain();
        if t_err > pheno.thermal_span_c {
            let shelter_scale = if sheltered { 0.5 } else { 1.0 };
            let excess = (t_err - pheno.thermal_span_c) * shelter_scale;
            chunk.hot[i].energy_kcal =
                (chunk.hot[i].energy_kcal - excess * 4.2 * pheno.homeothermy * dt_days).max(0.0);
            integrity = (integrity - excess * 0.003 * dt_days).max(0.0);
            pain = (pain + 0.05 * shelter_scale).min(1.0);
        }

        let mut fatigue = clamp_finite(chunk.hot[i].fatigue() + 0.50 * dt_days, 0.0, 1.0);

        // pathogen exposure, immunity, and tile shedding
        let mut path_load = chunk.hot[i].pathogen_load();
        let mut imm = chunk.hot[i].immune_response();
        if abl.ablate_pathogens {
            path_load = 0.0;
            imm = 0.0;
        } else {
            let risk = pathogen_exposure_risk(tile_pathogen, pheno.immune_strength, false)
                * if sheltered { 0.5 } else { 1.0 };
            let shield = (1.0 - 0.75 * imm).clamp(0.15, 1.0);
            if risk > 0.0 && rng.gen_bool(risk * shield * dt_days * 4.0) {
                path_load = (path_load + 0.25).min(1.0);
            }
            if path_load <= 0.01 && tile_temp_c > 16.0 && n >= 2 && rng.gen_bool(0.015 * dt_days.max(0.05)) {
                path_load = 0.14;
            }
            if path_load > 0.01 {
                let shed = path_load * 0.18 * dt_days;
                out.pathogen_sheds.push((li, shed));
                imm = clamp_finite(imm + 0.22 * pheno.immune_strength * dt_days, 0.0, 1.0);
                let clear = (0.14 * pheno.immune_strength + 0.35 * imm) * dt_days;
                path_load = (path_load - clear).max(0.0);
                integrity = (integrity - path_load * 0.065 * dt_days).max(0.0);
            } else if imm > 0.001 {
                imm = (imm - 0.012 * dt_days).max(0.0);
            }
            if path_load > out.peak_pathogen {
                out.peak_pathogen = path_load;
                out.peak_path_pos = (ax, ay);
            }
        }

        // starvation, dehydration, senescence, and healing
        if chunk.hot[i].energy_kcal <= 10.0 || hyd <= 0.02 {
            integrity = (integrity - 0.16 * dt_days).max(0.0);
            pain = (pain + 0.12).min(1.0);
        } else {
            if integrity < 1.0 && chunk.hot[i].energy_kcal > cap_kcal * 0.35 && hyd > 0.25 {
                integrity = (integrity + 0.10 * dt_days).min(1.0);
            }
            if pain > 0.0 && t_err <= pheno.thermal_span_c {
                pain = (pain - 0.14 * dt_days).max(0.0);
            }
        }
        if age_y > pheno.senescence_onset_years {
            integrity = (integrity - pheno.senescence_rate * dt_days * 0.25).max(0.0);
        }

        // gestation progression & birth
        let mut next_gest = gest_now;
        if gest_now > 0.0 {
            next_gest += dt_days / pheno.gestation_days.max(1.0);
            if next_gest >= 1.0 {
                next_gest = 0.0;
                if let Some(pos) = chunk.gestations.iter().position(|g| g.0 == id) {
                    let (_, fetal_g, partner) = chunk.gestations.swap_remove(pos);
                    if n < 32 {
                        out.births
                            .push((id, partner, ax, ay, fetal_g, chunk.minds[i].dialect_vec));
                    }
                }
            }
        }

        chunk.hot[i].set_hydration(hyd);
        chunk.hot[i].set_core_temp_c(core_t);
        chunk.hot[i].set_tissue_integrity(integrity);
        chunk.hot[i].set_pain(pain);
        chunk.hot[i].set_fatigue(fatigue);
        chunk.hot[i].set_pathogen_load(path_load);
        chunk.hot[i].set_immune_response(imm);
        chunk.hot[i].set_gestation_progress(next_gest);

        if integrity <= 0.0 {
            chunk.hot[i].set_alive(false);
            chunk.gestations.retain(|g| g.0 != id);
            remove_mask[i] = true;
            pending_free.push(chunk.minds[i].handles);
            out.dead.push((id, t));
            continue;
        }

        // find closest nearby peer within sensing radius
        let mut nearby_peer: Option<(usize, u16)> = None;
        let mut nearby_count = 0u8;
        for (j, &(pid, px, py, palive)) in positions.iter().enumerate() {
            if j != i && palive && pid != id {
                let d = manhattan_dist(ax, ay, px, py);
                if d <= ENCOUNTER_INTERRUPT_DIST {
                    nearby_count = nearby_count.saturating_add(1);
                    if nearby_peer.is_none_or(|(_, bd)| d < bd) {
                        nearby_peer = Some((j, d));
                    }
                }
            }
        }

        // affiliation stress modulation
        let mut aff_stress = chunk.hot[i].affiliation_stress();
        if !abl.ablate_affiliation {
            let delta = if nearby_count > 0 {
                if pheno.aff_polarity >= 0.0 { -0.06 * dt_days } else { 0.04 * dt_days }
            } else if pheno.aff_polarity >= 0.0 {
                0.03 * dt_days
            } else {
                -0.04 * dt_days
            };
            aff_stress = clamp_finite(aff_stress + delta, 0.0, 1.0);
            chunk.hot[i].set_affiliation_stress(aff_stress);
        }

        let is_juvenile = pheno.dependent_years > 0.25 && age_y < pheno.dependent_years;
        let repro_ready = age_y >= pheno.maturity_years
            && next_gest == 0.0
            && (t as u32) >= chunk.repro_cooldown[i]
            && chunk.hot[i].energy_kcal > cap_kcal * 0.55
            && integrity > 0.55;
        let posture = ObservableSurface::try_pack_posture(
            is_juvenile,
            chunk.hot[i].energy_kcal < cap_kcal * 0.35,
            pain > 0.25 || integrity < 0.7,
            repro_ready,
            chunk.minds[i].genome.mating_type() & 7,
        )
        .unwrap_or(0);
        chunk.hot[i].surface = ObservableSurface::new(
            chunk.minds[i].genome.bio_pheno_u16(),
            dialect_quantized_u16(&chunk.minds[i].dialect_vec),
            0,
            posture,
        );

        let light_level = 0.5 + 0.5 * ((t % TICKS_PER_DAY) as f32 / TICKS_PER_DAY as f32 * core::f32::consts::TAU).sin();
        let (ctx_hash, _ext_scene) = quantize_context_and_external(
            chunk.hot[i].energy_kcal / cap_kcal,
            hyd,
            tile_temp_c - pheno.thermal_pref_c,
            pain,
            fatigue,
            tile_flora,
            nearby_count,
            u8::from(chunk.hot[i].has_held_item()),
            tile_temp_c,
            false,
            tile_water,
            false,
            false,
            light_level,
            false,
            false,
            posture,
        );

        let fm_slice_ro = chunk.slab.forward.slice(chunk.minds[i].handles.forward).ok();
        let emp = fm_slice_ro
            .and_then(|s| estimate_empowerment(s, ctx_hash, abl.ablate_empowerment).ok())
            .unwrap_or(0.0);
        let cur_drive = if abl.ablate_curiosity {
            0.0
        } else {
            let em_boost = if !abl.ablate_beacon && ca.is_some_and(|c| c.em_pulse_here) {
                0.04
            } else {
                0.0
            };
            (chunk.minds[i].recent_cp_ema + em_boost).min(1.0)
        };

        // choose motor primitive from real homeostatic drives + learned forward model
        let hungry = chunk.hot[i].energy_kcal < cap_kcal * 0.78;
        let hungry_crit = chunk.hot[i].energy_kcal < cap_kcal * 0.45;
        let thirsty = hyd < 0.65;
        let thirsty_crit = hyd < 0.35;
        let can_drink = tile_water > 0.01 || tile_moisture > 0.18;
        let can_mate_now = repro_ready
            && n < 32
            && !hungry_crit
            && !thirsty_crit
            && ((season_repro_signal > 0.20 && nearby_peer.is_some_and(|(_, d)| d <= 4))
                || chunk.minds[i].genome.repro_mode() == ReproMode::AsexualFission);
        let mut chosen_prim = if chunk.hot[i].sleep_ticks > 0 && !hungry && !thirsty {
            chunk.hot[i].sleep_ticks -= 1;
            MotorPrim::Rest
        } else if (hungry_crit && tile_flora > 10.0) || (thirsty_crit && can_drink) {
            MotorPrim::Ingest
        } else if can_mate_now {
            MotorPrim::Mate
        } else if (hungry && tile_flora > 10.0) || (thirsty && can_drink) {
            MotorPrim::Ingest
        } else if fatigue > 0.78 {
            MotorPrim::Rest
        } else if hungry || thirsty || repro_ready {
            MotorPrim::Move
        } else if nearby_peer.is_some_and(|(pj, d)| {
            !remove_mask[pj]
                && d <= 3
                && chunk.hot[i].energy_kcal > cap_kcal * 0.65
                && chunk.hot[pj].energy_kcal < chunk.minds[pj].pheno().energy_cap.max(600.0) * 0.55
        }) {
            MotorPrim::ProvisionDependent
        } else if !hungry_crit && !thirsty_crit && chunk.hot[i].energy_kcal > cap_kcal * 0.60 && rng.gen_bool(0.05) {
            MotorPrim::ApplyForce
        } else if !hungry_crit
            && !thirsty_crit
            && chunk.minds[i].lex_len >= 1
            && chunk.hot[i].energy_kcal > cap_kcal * 0.65
            && rng.gen_bool(0.012)
        {
            MotorPrim::Bind
        } else if nearby_peer.is_some() && !abl.ablate_signals && rng.gen_bool(0.28) {
            MotorPrim::EmitSignal
        } else if !abl.ablate_signals && rng.gen_bool(0.08) {
            MotorPrim::EmitScent
        } else if !abl.ablate_beacon && rng.gen_bool(0.04) {
            MotorPrim::ScratchMark
        } else {
            let mut best = MotorPrim::Move;
            let mut best_score = 0.0f32;
            if let Some(s) = fm_slice_ro {
                for prim in [MotorPrim::Move, MotorPrim::Ingest, MotorPrim::Rest, MotorPrim::EmitSignal] {
                    if let Ok(Some((exp_d, _, _))) = predict_action_stats(s, ctx_hash, prim as u8) {
                        let sc = exp_d + emp * 0.15 + cur_drive * 0.20 + rng.next_f32() * 0.25;
                        if sc > best_score {
                            best_score = sc;
                            best = prim;
                        }
                    }
                }
            }
            best
        };
        let _ = emp;

        let mut nx = ax;
        let mut ny = ay;
        let mut nz = tile_elev;
        let mut moved = false;

        match chosen_prim {
            MotorPrim::Ingest => {
                if thirsty && (tile_water > 0.01 || tile_moisture > 0.18) {
                    hyd = clamp_finite(hyd + 0.55 * dt_days.max(0.25), 0.0, 1.0);
                    chunk.hot[i].set_hydration(hyd);
                }
                if hungry && tile_flora > 1.0 {
                    let target_bite = (pheno.basal_kcal * 3.5 * dt_days.max(0.4)).max(350.0);
                    let bite = target_bite
                        .min(tile_flora)
                        .min((cap_kcal - chunk.hot[i].energy_kcal).max(0.0));
                    if bite > 0.0 {
                        local_flora_remaining[li] = (local_flora_remaining[li] - bite).max(0.0);
                        out.flora_deltas.push((li, bite));
                        chunk.hot[i].energy_kcal = clamp_finite(chunk.hot[i].energy_kcal + bite, 0.0, cap_kcal * 1.1);
                    }
                } else if hungry {
                    chosen_prim = MotorPrim::Move;
                }
            }
            MotorPrim::Rest => {
                fatigue = (fatigue - 0.35).max(0.0);
                chunk.hot[i].set_fatigue(fatigue);
                chunk.hot[i].sleep_ticks = 2;
            }
            MotorPrim::Mate => {
                let mode = chunk.minds[i].genome.repro_mode();
                let mated = if mode == ReproMode::AsexualFission {
                    if let Ok(child_g) = chunk.minds[i].genome.clone_with_mutation(&mut rng) {
                        chunk.gestations.push((id, child_g, None));
                        true
                    } else {
                        false
                    }
                } else if let Some((pj, d)) = nearby_peer
                    && !remove_mask[pj]
                    && d <= 4
                    && chunk.minds[i].genome.compatible_mate(&chunk.minds[pj].genome)
                {
                    if let Ok(fetal) = Genome64::recombine(&chunk.minds[i].genome, &chunk.minds[pj].genome, &mut rng) {
                        chunk.gestations.push((id, fetal, Some(positions[pj].0)));
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if mated {
                    chunk.hot[i].set_gestation_progress(0.01);
                    let cd_ticks = ((pheno.gestation_days * 1.5).max(30.0) as u64) * TICKS_PER_DAY;
                    chunk.repro_cooldown[i] = t.saturating_add(cd_ticks).min(u32::MAX as u64) as u32;
                    chunk.hot[i].energy_kcal = (chunk.hot[i].energy_kcal - cap_kcal * 0.12).max(0.0);
                }
            }
            MotorPrim::EmitSignal => {
                if !abl.ablate_signals && let Some((pj, _)) = nearby_peer && !remove_mask[pj] {
                    out.signal_exchanges = out.signal_exchanges.saturating_add(1);
                    if !abl.ablate_affiliation {
                        out.social_contacts = out.social_contacts.saturating_add(1);
                    }
                    if !abl.ablate_imitation {
                        let peer_dialect = chunk.minds[pj].dialect_vec;
                        let _ = drift_dialect(&mut chunk.minds[i].dialect_vec, &peer_dialect, 0.04);
                    }
                    let peer_id = positions[pj].0;
                    let sym_bits = id.to_u64() ^ (ctx_hash as u64);

                    if !abl.ablate_grammar {
                        let node = ExprNode::ExpectOther {
                            pattern: PeerPattern::AnyNearby,
                            action: chosen_prim as u16,
                            cond: 0,
                        };
                        let gh = chunk.minds[i].handles.grammar;
                        let lh = chunk.minds[i].handles.lexicon;
                        if let Ok(gslice) = chunk.slab.grammar.slice_mut(gh)
                            && let Ok(res) = intern_expr_slice(gslice, node)
                            && let Ok(lslice) = chunk.slab.lexicon.slice_mut(lh)
                        {
                            let _ = bind_lexicon_slice(
                                lslice,
                                &mut chunk.minds[i].lex_len,
                                sym_bits,
                                res.index,
                                0.6,
                                t as u32,
                            );
                            let _ = decode_symbol(
                                lslice,
                                chunk.minds[i].lex_len,
                                sym_bits,
                                false,
                                false,
                            );
                        }
                    }

                    if !abl.ablate_tom {
                        let valence_obs = if chunk.hot[i].energy_kcal > cap_kcal * 0.5 { 0.18 } else { -0.05 };
                        let attach_obs = 0.08 * pheno.aff_polarity.max(0.1);
                        let fear_obs = if pain > 0.25 { 0.12 } else { 0.0 };
                        let tom_h = chunk.minds[i].handles.toms;
                        let mut need_promote = false;
                        let mut old_len = 0usize;
                        if let Ok(tslice) = chunk.slab.toms.slice_mut(tom_h) {
                            old_len = tslice.len();
                            if let Ok(np) = record_social_slice(
                                tslice,
                                &mut chunk.minds[i].tom_bloom,
                                peer_id,
                                valence_obs,
                                attach_obs,
                                fear_obs,
                                0.0,
                                0.0,
                                0.05,
                                t as u32,
                            ) {
                                need_promote = np;
                            }
                        }
                        if need_promote
                            && let Ok(nh) = chunk.slab.toms.promote(tom_h)
                        {
                            if let Ok(ns) = chunk.slab.toms.slice_mut(nh) {
                                let _ = rehash_tom_slice(ns, old_len);
                            }
                            chunk.minds[i].handles.toms = nh;
                        }
                        let active_tom_h = chunk.minds[i].handles.toms;
                        let bloom = chunk.minds[i].tom_bloom;
                        if let Ok(tslice) = chunk.slab.toms.slice(active_tom_h)
                            && let Ok(Some(tm)) = find_tom(tslice, bloom, peer_id)
                        {
                            chunk.tom_valence_sum = sanitize_f32(chunk.tom_valence_sum + tm.valence_ema(), 0.0);
                            chunk.tom_attachment_sum = sanitize_f32(chunk.tom_attachment_sum + tm.attachment(), 0.0);
                            chunk.tom_fear_sum = sanitize_f32(chunk.tom_fear_sum + tm.fear(), 0.0);
                            chunk.tom_contacts = chunk.tom_contacts.saturating_add(1);
                        }
                    }
                }
            }
            MotorPrim::EmitScent => {
                if !abl.ablate_signals {
                    out.scents.push((TilePos { x: ax, y: ay }, chunk.minds[i].genome.scent_signature(), 0.5));
                    out.scent_emissions = out.scent_emissions.saturating_add(1);
                }
            }
            MotorPrim::ProvisionDependent => {
                if let Some((pj, d)) = nearby_peer
                    && !remove_mask[pj]
                    && d <= 3
                {
                    let share = 150.0f32.min((chunk.hot[i].energy_kcal - cap_kcal * 0.45).max(0.0));
                    if share > 20.0 {
                        let p_cap = chunk.minds[pj].pheno().energy_cap.max(600.0);
                        chunk.hot[i].energy_kcal -= share;
                        chunk.hot[pj].energy_kcal =
                            clamp_finite(chunk.hot[pj].energy_kcal + share, 0.0, p_cap * 1.1);
                        out.provisions = out.provisions.saturating_add(1);
                        if !abl.ablate_affiliation {
                            out.social_contacts = out.social_contacts.saturating_add(1);
                        }
                    }
                }
            }
            MotorPrim::ApplyForce => {
                let bt = base.get(ax as usize, ay as usize);
                if tile_elev > 2.0 {
                    out.force_impulses = out.force_impulses.saturating_add(1);
                    out.excavations = out.excavations.saturating_add(1);
                    out.excavation_tiles.push((TilePos { x: ax, y: ay }, 0.05));
                    let stratum_id = bt.strata_layer(0);
                    if let Some(mineral) = auton_worldgen::StratumMineral::try_from_u8(stratum_id)
                        && let Ok(comp) = auton_worldgen::stratum_to_matter_comp(mineral, 250.0)
                        && let Ok(payload) = bincode::serialize(&comp)
                        && let Ok(item_id) =
                            auton_core::GenId::try_new(id.index(), ((t as u32) & 0x7FFF_FFFF).max(1))
                    {
                        chunk.push_ground_item(WorldItem {
                            id: item_id,
                            x: ax,
                            y: ay,
                            payload,
                            temp_k: sanitize_f32(tile_temp_c + 273.15, 293.15),
                            age_ticks: 0,
                        });
                    }
                }
            }
            MotorPrim::Bind => {
                let bt = base.get(ax as usize, ay as usize);
                if tile_elev > 1.0 {
                    let stratum_id = bt.strata_layer(0);
                    let flags = u8::from(tile_elev > 25.0) | (u8::from(chunk.minds[i].lex_len >= 2) << 1);
                    out.new_assemblies.push((ax, ay, tile_elev, stratum_id, flags));
                    out.force_impulses = out.force_impulses.saturating_add(1);
                }
            }
            MotorPrim::ScratchMark if !abl.ablate_beacon => {
                out.marks.push(PhysicalMark::create(ax, ay, id.to_u64() ^ t, 1.5));
                out.marks_scratched = out.marks_scratched.saturating_add(1);
            }
            _ => {}
        }

        if chosen_prim == MotorPrim::Move {
            let on_mount_tile = ca.is_some_and(|c| c.mount_mask[li] != 0);
            if on_mount_tile {
                chunk.hot[i].set_mounted(true);
            } else if chunk.hot[i].is_mounted() && tile_water < 0.05 {
                chunk.hot[i].set_mounted(false);
            }
            let mount_bonus = i32::from(chunk.hot[i].is_mounted());
            let stride_t = (dt_ticks as i32).clamp(1, 6).saturating_add(mount_bonus);
            let mut best_tx = ax;
            let mut best_ty = ay;
            let mut best_z = tile_elev;
            let mut best_sc = f32::NEG_INFINITY;
            let dirs: [(i32, i32); 8] = [
                (1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1),
            ];
            let loco = chunk.minds[i].genome.locomotion_mode();
            let start_dir = (rng.next_u32() as usize) % 8;
            for k in 0..8 {
                let (dx, dy) = dirs[(start_dir + k) % 8];
                let cx_t = (ax as i32 + dx * stride_t).clamp(0, grid_w as i32 - 1) as u16;
                let cy_t = (ay as i32 + dy * stride_t).clamp(0, grid_h as i32 - 1) as u16;
                let (ne, nw, _nt, nf, _np, nwall, nm) = query_local_tile(
                    chunk.cx,
                    chunk.cy,
                    cx_t as usize,
                    cy_t as usize,
                    base,
                    ca,
                    seasonal_temp_offset_c,
                );
                if !tile_passable_for(loco, ne, nw, nwall) {
                    continue;
                }
                let mut sc = rng.next_f32() * 0.25;
                if hungry {
                    sc += nf * 0.002;
                }
                if thirsty {
                    sc += (nw * 3.0 + nm * 2.0).min(5.0);
                }
                if !hungry_crit && !thirsty_crit && let Some((pj, cur_d)) = nearby_peer {
                    let (_, px, py, _) = positions[pj];
                    let cand_d = manhattan_dist(cx_t, cy_t, px, py);
                    if cand_d < cur_d {
                        sc += if repro_ready { 2.5 } else { 0.6 };
                    }
                }
                if abl.ablate_passes && dy < 0 {
                    sc -= 10.0;
                }
                if sc > best_sc {
                    best_sc = sc;
                    best_tx = cx_t;
                    best_ty = cy_t;
                    best_z = ne;
                    moved = true;
                }
            }
            if moved {
                nx = best_tx;
                ny = best_ty;
                nz = best_z;
                fatigue = (fatigue + 0.015).min(1.0);
                chunk.hot[i].set_fatigue(fatigue);
                out.compactions.push((TilePos { x: nx, y: ny }, 0.02));
            }
        }

        // post-action empowerment, curiosity, and episode update
        let post_homeo = (chunk.hot[i].energy_kcal / cap_kcal)
            + chunk.hot[i].hydration()
            + chunk.hot[i].tissue_integrity()
            - chunk.hot[i].pain();
        let homeo_delta = post_homeo - prev_homeo;
        let post_in_chunk = (nx as usize) / CHUNK_DIM == chunk.cx as usize
            && (ny as usize) / CHUNK_DIM == chunk.cy as usize;
        let post_flora = if post_in_chunk {
            let pli = ((ny as usize) % CHUNK_DIM) * CHUNK_DIM + ((nx as usize) % CHUNK_DIM);
            local_flora_remaining[pli]
        } else {
            query_local_tile(
                chunk.cx,
                chunk.cy,
                nx as usize,
                ny as usize,
                base,
                ca,
                seasonal_temp_offset_c,
            )
            .3
        };
        let (post_ctx, _) = quantize_context_and_external(
            chunk.hot[i].energy_kcal / cap_kcal,
            chunk.hot[i].hydration(),
            tile_temp_c - pheno.thermal_pref_c,
            chunk.hot[i].pain(),
            chunk.hot[i].fatigue(),
            post_flora,
            nearby_count,
            u8::from(chunk.hot[i].has_held_item()),
            tile_temp_c,
            false,
            tile_water,
            false,
            false,
            light_level,
            false,
            false,
            posture,
        );

        let fm_h = chunk.minds[i].handles.forward;
        if let Ok(fslice) = chunk.slab.forward.slice_mut(fm_h)
            && let Ok(upd) = update_forward_slice(
                fslice,
                &mut chunk.minds[i].fm_hw,
                ctx_hash,
                chosen_prim as u8,
                post_ctx,
                homeo_delta,
                t as u32,
                abl.ablate_curiosity,
            )
        {
            if !abl.ablate_curiosity {
                chunk.minds[i].recent_cp_ema = clamp_finite(
                    chunk.minds[i].recent_cp_ema * 0.85 + upd.curiosity_cp * 0.15,
                    0.0,
                    1.0,
                );
            }
            if upd.needs_promote
                && let Ok(nh) = chunk.slab.forward.promote(fm_h)
            {
                chunk.minds[i].handles.forward = nh;
            }
        }

        if let Ok(ep) = Episode::try_pack(
            true,
            t as u32,
            chosen_prim as u8,
            outcome_bucket(post_ctx) as u32,
            ChunkTile { x: nx, y: ny },
            homeo_delta,
            (post_ctx as f32 * 0.001).clamp(0.0, 1.0),
            1,
        ) && let Ok(eslice) = chunk.slab.episodes.slice_mut(chunk.minds[i].handles.episodes)
        {
            let mind = &mut chunk.minds[i];
            let _ = record_episode_slice(
                eslice,
                &mut mind.ep_hw,
                t as u32,
                0.5,
                ep,
                &mut mind.salient_pos,
                &mut mind.salient_neg,
            );
        }

        // update active multi-step option reward and compose observed trace
        if !abl.ablate_empowerment {
            let opt_h = chunk.minds[i].handles.options;
            let active_slot = (chunk.hot[i].active_option as usize).saturating_sub(1);
            if chunk.hot[i].active_option != 0 {
                if let Ok(oslice) = chunk.slab.options.slice_mut(opt_h)
                    && let Some(opt) = oslice.get_mut(active_slot)
                    && opt.occupied()
                {
                    opt.update_reward(homeo_delta);
                    opt.uses = opt.uses.saturating_add(1);
                }
                // clear after reward update so adaptive_stride can relax on calm ticks
                chunk.hot[i].active_option = 0;
            }
            let prev_len = chunk.minds[i].recent_trace_len;
            let trace_idx = (prev_len as usize) % 4;
            chunk.minds[i].recent_ext_trace[trace_idx] = (
                (ctx_hash & 0xFFFF) as u16,
                chosen_prim as u8,
                0,
                (post_ctx & 0xFFFF) as u16,
            );
            let next_len = prev_len.wrapping_add(1);
            chunk.minds[i].recent_trace_len = next_len;

            // compose every 3rd decision in chronological ring order
            if !abl.ablate_imitation && next_len.is_multiple_of(3) {
                let filled = 4usize.min(if prev_len >= 3 { 4 } else { next_len as usize });
                let start = if filled == 4 {
                    (next_len as usize) % 4
                } else {
                    0
                };
                let mut trace = [ObservedMotorTrace {
                    pre_ctx_hash: 0,
                    prim: MotorPrim::Rest,
                    param: 0,
                    post_ctx_hash: 0,
                }; 4];
                let mut tlen = 0usize;
                for off in 0..filled {
                    let (pre, p, param, post) = chunk.minds[i].recent_ext_trace[(start + off) % 4];
                    if let Ok(mp) = MotorPrim::try_from_u8(p) {
                        trace[tlen] = ObservedMotorTrace {
                            pre_ctx_hash: u32::from(pre),
                            prim: mp,
                            param,
                            post_ctx_hash: u32::from(post),
                        };
                        tlen += 1;
                    }
                }
                let mut need_promote = false;
                let mut inserted = false;
                if let Ok(oslice) = chunk.slab.options.slice_mut(opt_h)
                    && let Ok(res) = imitate_observed_slice(
                        oslice,
                        &mut chunk.minds[i].opt_mask,
                        &trace[..tlen],
                        false,
                    )
                {
                    need_promote = res.needs_promote;
                    inserted = res.slot.is_some();
                }
                // only promote options when trace is non-trivial and cap active options per agent
                if need_promote
                    && chunk.minds[i].opt_mask.count_ones() < 16
                    && let Ok(nh) = chunk.slab.options.promote(opt_h)
                {
                    chunk.minds[i].handles.options = nh;
                    if !inserted
                        && let Ok(oslice) = chunk.slab.options.slice_mut(nh)
                    {
                        let _ = imitate_observed_slice(
                            oslice,
                            &mut chunk.minds[i].opt_mask,
                            &trace[..tlen],
                            false,
                        );
                    }
                }
            }
        }

        chunk.hot[i].x = nx;
        chunk.hot[i].y = ny;
        chunk.hot[i].z = nz;

        let dest_cx = (nx as usize) / CHUNK_DIM;
        let dest_cy = (ny as usize) / CHUNK_DIM;
        let dest_chunk = (dest_cy * chunks_x + dest_cx) as u32;
        if dest_chunk != chunk.chunk_idx {
            let snap = chunk.export_mind_snapshot(chunk.minds[i].handles);
            let gest_idx = chunk.gestations.iter().position(|g| g.0 == id);
            let gest = gest_idx.map(|gi| {
                let (_, g, p) = chunk.gestations.swap_remove(gi);
                (g, p)
            });
            pending_free.push(chunk.minds[i].handles);
            remove_mask[i] = true;
            out.migrations.push(MigrationPayload {
                id,
                dest_chunk,
                hot: chunk.hot[i],
                mind: chunk.minds[i].clone(),
                snap,
                repro_cd: chunk.repro_cooldown[i],
                gestation: gest,
            });
            continue;
        }

        // interrupt nearby sleeping peers on encounter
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

        let stride = adaptive_stride(
            &chunk.hot[i],
            nearby_peer.is_some(),
            tile_temp_c,
            pheno.thermal_pref_c,
            homeo_delta,
            n,
            cap_kcal,
        );
        let next_wake = t.saturating_add(stride);
        chunk.hot[i].next_decision_tick = next_wake as u32;
        out.reschedules.push((next_wake, id));
    }

    for handles in pending_free {
        chunk.free_agent_handles(handles);
    }

    if remove_mask.iter().any(|&r| r) {
        let mut new_hot = Vec::with_capacity(n);
        let mut new_minds = Vec::with_capacity(n);
        let mut new_cd = Vec::with_capacity(n);
        for i in 0..n {
            if !remove_mask[i] {
                new_hot.push(chunk.hot[i]);
                new_minds.push(chunk.minds[i].clone());
                new_cd.push(chunk.repro_cooldown[i]);
            }
        }
        chunk.hot = new_hot;
        chunk.minds = new_minds;
        chunk.repro_cooldown = new_cd;
    }

    // daily dormant slab compaction and ground item aging
    if is_day {
        for item in &mut chunk.items {
            item.age_ticks = item.age_ticks.saturating_add(TICKS_PER_DAY as u32);
        }
        if chunk.hot.len() <= 2 {
            for mind in &mut chunk.minds {
                let _ = chunk.slab.demote_dormant_with_hw(
                    &mut mind.handles.episodes,
                    &mut mind.handles.forward,
                    &mut mind.ep_hw,
                    &mut mind.fm_hw,
                );
            }
        }
    }

    // recompute real chunk cognitive telemetry
    let mut opt_cnt = 0u32;
    let mut opt_depth = 0u32;
    let mut gr_cnt = 0u32;
    let mut lex_cnt = 0u32;
    for mind in &chunk.minds {
        if !abl.ablate_empowerment {
            opt_cnt = opt_cnt.saturating_add(mind.opt_mask.count_ones());
            if let Ok(oslice) = chunk.slab.options.slice(mind.handles.options) {
                for o in oslice {
                    if o.occupied() {
                        opt_depth = opt_depth.saturating_add(o.step_len() as u32);
                    }
                }
            }
        }
        if !abl.ablate_grammar
            && let Ok(gslice) = chunk.slab.grammar.slice(mind.handles.grammar)
        {
            gr_cnt = gr_cnt.saturating_add(active_expr_count(gslice) as u32);
        }
        lex_cnt = lex_cnt.saturating_add(mind.lex_len as u32);
    }
    chunk.option_count = opt_cnt;
    chunk.option_depth_sum = opt_depth;
    chunk.grammar_nodes = gr_cnt;
    chunk.lexicon_bindings = lex_cnt;

    out
}
