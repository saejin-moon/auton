//! read-only `WorldStore` with lazy archive hydration and bounded lru caches

use crate::TranslateError;
use crate::cluster::{CommunityCluster, cluster_year, track_communities_across_years};
use crate::raster::MAX_OVERVIEW_DIM;
use crate::types::{
    AgentYearRecord, AssemblyYearRecord, ClimateSummary, HydratedYear, LocoKind, ReproKind,
    RunIndex, RunMeta, SignalKind, TileGridDto, TileSampleDto, YearPeak, YearSummary,
};
use auton_core::{AblationConfig, ProfileKind};
use auton_sim::{WorldArchive, YearlyPeakTelemetry, YearlySummary};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

type TileKey = (u32, u8, u8, u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RunSlot {
    Primary,
    Compare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreConfig {
    pub primary_lru_cap: usize,
    pub compare_lru_cap: usize,
    pub tile_cache_cap: usize,
    pub max_tile_zoom: u8,
}

impl Default for StoreConfig {
    fn default() -> Self {
        Self {
            primary_lru_cap: 3,
            compare_lru_cap: 2,
            tile_cache_cap: 128,
            max_tile_zoom: 8,
        }
    }
}

struct SlotState {
    path: PathBuf,
    index: RwLock<RunIndex>,
    year_lru: RwLock<VecDeque<(u32, Arc<HydratedYear>)>>,
    year_cap: usize,
    tile_lru: RwLock<VecDeque<(TileKey, Vec<u8>)>>,
    tile_cap: usize,
}

impl SlotState {
    fn open(path: &Path, year_cap: usize, tile_cap: usize) -> Result<Self, TranslateError> {
        if !path.exists() {
            return Err(TranslateError::ArchiveNotFound(path.to_path_buf()));
        }

        let index = if path.is_dir() {
            load_index_from_dir(path)?
        } else {
            load_index_from_sqlite(path)?
        };

        Ok(Self {
            path: path.to_path_buf(),
            index: RwLock::new(index),
            year_lru: RwLock::new(VecDeque::new()),
            year_cap: year_cap.max(1),
            tile_lru: RwLock::new(VecDeque::new()),
            tile_cap: tile_cap.max(1),
        })
    }
}

/// lazy read-only store for sqlite archives (and optional compare slot) with bounded lru caches
pub struct WorldStore {
    primary: SlotState,
    compare: Option<SlotState>,
    config: StoreConfig,
}

impl WorldStore {
    pub fn open(
        primary_path: &Path,
        compare_path: Option<&Path>,
    ) -> Result<Self, TranslateError> {
        Self::open_with_config(primary_path, compare_path, StoreConfig::default())
    }

    pub fn open_with_config(
        primary_path: &Path,
        compare_path: Option<&Path>,
        config: StoreConfig,
    ) -> Result<Self, TranslateError> {
        let primary = SlotState::open(primary_path, config.primary_lru_cap, config.tile_cache_cap)?;
        let compare = match compare_path {
            Some(cp) => Some(SlotState::open(cp, config.compare_lru_cap, config.tile_cache_cap)?),
            None => None,
        };
        Ok(Self {
            primary,
            compare,
            config,
        })
    }

    fn slot(&self, slot: RunSlot) -> Option<&SlotState> {
        match slot {
            RunSlot::Primary => Some(&self.primary),
            RunSlot::Compare => self.compare.as_ref(),
        }
    }

    pub fn archive_path(&self, slot: RunSlot) -> Option<PathBuf> {
        self.slot(slot).map(|s| s.path.clone())
    }

    pub fn primary(&self) -> Result<RunIndex, TranslateError> {
        self.primary
            .index
            .read()
            .map(|g| g.clone())
            .map_err(|_| TranslateError::LockPoisoned("primary.index"))
    }

    pub fn compare(&self) -> Result<Option<RunIndex>, TranslateError> {
        match &self.compare {
            Some(c) => c
                .index
                .read()
                .map(|g| Some(g.clone()))
                .map_err(|_| TranslateError::LockPoisoned("compare.index")),
            None => Ok(None),
        }
    }

    pub fn index(&self, slot: RunSlot) -> Result<Option<RunIndex>, TranslateError> {
        match slot {
            RunSlot::Primary => self.primary().map(Some),
            RunSlot::Compare => self.compare(),
        }
    }

    pub fn max_tile_zoom(&self) -> u8 {
        self.config.max_tile_zoom
    }

    /// returns `(latest_year, changed)`
    pub fn refresh(&self, slot: RunSlot) -> Result<(u32, bool), TranslateError> {
        let state = self.slot(slot).ok_or(TranslateError::CompareUnavailable)?;
        let fresh = if state.path.is_dir() {
            load_index_from_dir(&state.path)?
        } else {
            load_index_from_sqlite(&state.path)?
        };
        let latest = fresh.latest_year().unwrap_or(0);
        let changed = {
            let mut guard = state
                .index
                .write()
                .map_err(|_| TranslateError::LockPoisoned("slot.index"))?;
            let prev = guard.latest_year().unwrap_or(0);
            *guard = fresh;
            latest != prev
        };
        if let Ok(mut ylru) = state.year_lru.write() {
            ylru.clear();
        }
        if let Ok(mut tlru) = state.tile_lru.write() {
            tlru.clear();
        }
        Ok((latest, changed))
    }

    pub fn get_year(&self, slot: RunSlot, year: u32) -> Result<Arc<HydratedYear>, TranslateError> {
        let state = self.slot(slot).ok_or(TranslateError::CompareUnavailable)?;

        // lru hit
        {
            let mut lru = state
                .year_lru
                .write()
                .map_err(|_| TranslateError::LockPoisoned("slot.year_lru"))?;
            if let Some(pos) = lru.iter().position(|(y, _)| *y == year)
                && let Some(entry) = lru.remove(pos)
            {
                let arc = Arc::clone(&entry.1);
                lru.push_front(entry);
                return Ok(arc);
            }
        }

        // verify year exists in index
        let (width, height, birth_parents, is_file) = {
            let idx = state
                .index
                .read()
                .map_err(|_| TranslateError::LockPoisoned("slot.index"))?;
            if !idx.years.contains(&year) {
                return Err(TranslateError::YearNotFound { slot, year });
            }
            (
                idx.meta.grid_width.min(u16::MAX as u32) as u16,
                idx.meta.grid_height.min(u16::MAX as u32) as u16,
                idx.birth_parents.clone(),
                state.path.is_file(),
            )
        };

        let hydrated = if is_file {
            let arch = WorldArchive::open_readonly(&state.path)
                .map_err(|e| TranslateError::Sqlite(e.to_string()))?;
            let ext = arch
                .extract_year(year, MAX_OVERVIEW_DIM)
                .map_err(|e| TranslateError::Snapshot(e.to_string()))?;
            let agents: Vec<AgentYearRecord> = ext
                .agents
                .into_iter()
                .map(|a| {
                    let (parent_a, parent_b) = birth_parents
                        .get(&a.id)
                        .map(|&(pa, pb)| (Some(pa), pb))
                        .unwrap_or((None, None));
                    AgentYearRecord {
                        id: a.id,
                        x: a.x,
                        y: a.y,
                        z: a.z,
                        age_ticks: a.age_ticks,
                        genome: a.genome,
                        body_mass_kg: a.body_mass_kg,
                        thermal_pref_c: a.thermal_pref_c,
                        homeothermy: a.homeothermy,
                        affiliation_polarity: a.affiliation_polarity,
                        offspring_investment: a.offspring_investment,
                        repro_mode: match a.repro_mode {
                            0 => ReproKind::AsexualFission,
                            1 => ReproKind::Hermaphrodite,
                            2 => ReproKind::MultiMatingType,
                            _ => ReproKind::BinarySexual,
                        },
                        loco_mode: match a.loco_mode {
                            0 => LocoKind::Terrestrial,
                            1 => LocoKind::Amphibious,
                            _ => LocoKind::Climbing,
                        },
                        signal_channel: match a.signal_channel {
                            0 => SignalKind::Acoustic,
                            1 => SignalKind::Chemical,
                            2 => SignalKind::VisualDisplay,
                            3 => SignalKind::Tactile,
                            _ => SignalKind::ElectroMagnetic,
                        },
                        dialect_vec: a.dialect_vec,
                        co_parent_id: parent_b,
                        parent_a,
                        parent_b,
                        mounted_assembly: None,
                        energy_frac: a.energy_frac,
                        hydration: a.hydration,
                        tissue_integrity: a.tissue_integrity,
                        community_ids: Vec::new(),
                    }
                })
                .collect();
            let assemblies: Vec<AssemblyYearRecord> = ext
                .assemblies
                .into_iter()
                .map(|a| AssemblyYearRecord {
                    id: a.id,
                    x_m: a.x_m,
                    y_m: a.y_m,
                    z_m: a.z_m,
                    node_count: a.node_count,
                    total_mass_kg: a.total_mass_kg,
                    max_temp_c: a.max_temp_c,
                    open_circuit_emf_v: a.open_circuit_emf_v,
                    circuit_current_a: a.circuit_current_a,
                    angular_vel_rad_s: a.angular_vel_rad_s,
                    effective_wing_area_m2: a.effective_wing_area_m2,
                    has_conductive_loop: a.has_conductive_loop,
                    has_axle: a.has_axle,
                    has_hollow: a.has_hollow,
                    has_fluid: a.has_fluid,
                })
                .collect();
            let samples: Vec<TileSampleDto> = ext
                .tiles
                .into_iter()
                .map(|t| TileSampleDto {
                    elev_m: t.elev_m,
                    water_m: t.water_m,
                    temp_c: t.temp_c,
                    flora_kcal: t.flora_kcal,
                    pathogen: t.pathogen,
                    compaction: t.compaction,
                    scent: t.scent,
                    biome_id: t.biome_id,
                    has_mark: t.has_mark,
                })
                .collect();
            let tile_grid = Some(TileGridDto {
                width: ext.grid_w,
                height: ext.grid_h,
                scale: ext.grid_scale,
                samples,
            });
            let mut hyd = HydratedYear {
                year,
                width: ext.width,
                height: ext.height,
                agents,
                assemblies,
                tom_edges: ext.tom_edges,
                lex_sets: ext.lex_sets,
                communities: Vec::new(),
                tile_grid,
            };
            let mut clusters = cluster_year(year, &hyd.agents, &hyd.tom_edges, &hyd.lex_sets);
            // track lineage against already-cached years (bounded by year_cap)
            let mut by_year: BTreeMap<u32, Vec<CommunityCluster>> = BTreeMap::new();
            let mut agents_by_year: BTreeMap<u32, Vec<AgentYearRecord>> = BTreeMap::new();
            if let Ok(lru) = state.year_lru.read() {
                for (cy, chyd) in lru.iter() {
                    if *cy < year {
                        by_year.insert(*cy, chyd.communities.clone());
                        agents_by_year.insert(*cy, chyd.agents.clone());
                    }
                }
            }
            if !by_year.is_empty() {
                by_year.insert(year, clusters);
                agents_by_year.insert(year, hyd.agents.clone());
                let (_traj, transitions) =
                    track_communities_across_years(&mut by_year, &agents_by_year);
                clusters = by_year.remove(&year).unwrap_or_default();
                if !transitions.is_empty()
                    && let Ok(mut idx) = state.index.write()
                {
                    for tr in transitions {
                        if !idx.community_transitions.contains(&tr) {
                            idx.community_transitions.push(tr);
                        }
                    }
                }
            }
            for c in &clusters {
                for &aid in &c.members {
                    if let Some(a) = hyd.agents.iter_mut().find(|x| x.id == aid)
                        && !a.community_ids.contains(&c.id)
                    {
                        a.community_ids.push(c.id.clone());
                    }
                }
            }
            hyd.communities = clusters;
            Arc::new(hyd)
        } else {
            Arc::new(HydratedYear {
                year,
                width,
                height,
                agents: Vec::new(),
                assemblies: Vec::new(),
                tom_edges: Vec::new(),
                lex_sets: BTreeMap::new(),
                communities: Vec::new(),
                tile_grid: None,
            })
        };

        let mut lru = state
            .year_lru
            .write()
            .map_err(|_| TranslateError::LockPoisoned("slot.year_lru"))?;
        lru.push_front((year, Arc::clone(&hydrated)));
        while lru.len() > state.year_cap {
            lru.pop_back();
        }
        Ok(hydrated)
    }

    pub fn get_or_render_tile<F>(
        &self,
        slot: RunSlot,
        key: TileKey,
        render: F,
    ) -> Result<Vec<u8>, TranslateError>
    where
        F: FnOnce() -> Result<Vec<u8>, TranslateError>,
    {
        let state = self.slot(slot).ok_or(TranslateError::CompareUnavailable)?;
        let (_, _, z, tx, ty) = key;
        if z > self.config.max_tile_zoom {
            return Err(TranslateError::TileOutOfBounds { z, tx, ty });
        }

        {
            let mut lru = state
                .tile_lru
                .write()
                .map_err(|_| TranslateError::LockPoisoned("slot.tile_lru"))?;
            if let Some(pos) = lru.iter().position(|(k, _)| *k == key)
                && let Some(entry) = lru.remove(pos)
            {
                let data = entry.1.clone();
                lru.push_front(entry);
                return Ok(data);
            }
        }

        let bytes = render()?;

        let mut lru = state
            .tile_lru
            .write()
            .map_err(|_| TranslateError::LockPoisoned("slot.tile_lru"))?;
        lru.push_front((key, bytes.clone()));
        while lru.len() > state.tile_cap {
            lru.pop_back();
        }
        Ok(bytes)
    }

    pub fn agent_path(&self, slot: RunSlot, agent_id: u64, anchor_year: u32) -> Vec<(u32, u16, u16)> {
        let Some(state) = self.slot(slot) else {
            return Vec::new();
        };
        let Ok(idx) = state.index.read() else {
            return Vec::new();
        };
        let lo = anchor_year.saturating_sub(4);
        let hi = anchor_year.saturating_add(2);
        let mut pts = Vec::new();
        for &yr in &idx.years {
            if yr < lo || yr > hi {
                continue;
            }
            if let Ok(hyd) = self.get_year(slot, yr)
                && let Some(a) = hyd.agents.iter().find(|a| a.id == agent_id)
            {
                pts.push((yr, a.x, a.y));
            }
        }
        pts
    }

    pub fn lru_len(&self, slot: RunSlot) -> usize {
        self.slot(slot)
            .and_then(|s| s.year_lru.read().ok().map(|g| g.len()))
            .unwrap_or(0)
    }

    pub fn tile_cache_len(&self, slot: RunSlot) -> usize {
        self.slot(slot)
            .and_then(|s| s.tile_lru.read().ok().map(|g| g.len()))
            .unwrap_or(0)
    }
}

fn default_meta() -> RunMeta {
    RunMeta {
        schema_version: 2,
        world_seed: 0,
        grid_width: 128,
        grid_height: 128,
        tile_meters: 4.0,
        profile: ProfileKind::ResearchSweep,
        initial_agents: 0,
        climate: ClimateSummary {
            warm_edge_temp_c: 28.0,
            lat_temp_span_c: 20.0,
            wind_from_east: false,
            axial_tilt_deg: 23.5,
        },
        ablations: AblationConfig::default(),
    }
}

fn load_index_from_dir(path: &Path) -> Result<RunIndex, TranslateError> {
    let mut years = Vec::new();
    let entries = std::fs::read_dir(path).map_err(TranslateError::Io)?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if let Some(rest) = s.strip_prefix("year_").and_then(|r| r.strip_suffix(".zst"))
            && let Ok(yr) = rest.parse::<u32>()
        {
            years.push(yr);
        }
    }
    years.sort_unstable();
    years.dedup();
    if years.is_empty() {
        return Err(TranslateError::EmptyArchive(path.to_path_buf()));
    }
    let mut summaries = BTreeMap::new();
    for &yr in &years {
        summaries.insert(
            yr,
            YearSummary {
                year: yr,
                ..YearSummary::default()
            },
        );
    }
    Ok(RunIndex {
        meta: default_meta(),
        years,
        has_exact_lineage: false,
        has_localized_peaks: false,
        summaries,
        peaks: BTreeMap::new(),
        birth_parents: BTreeMap::new(),
        community_transitions: Vec::new(),
    })
}

fn map_summary(s: YearlySummary) -> YearSummary {
    YearSummary {
        year: s.year,
        tick: s.tick,
        population: s.population,
        total_births: s.total_births,
        total_deaths: s.total_deaths,
        total_migrations: s.total_migrations,
        active_chunks: s.active_chunks,
        mean_body_mass_kg: s.mean_body_mass_kg,
        mean_thermal_pref_c: s.mean_thermal_pref_c,
        mean_homeothermy: s.mean_homeothermy,
        mean_affiliation_polarity: s.mean_affiliation_polarity,
        mean_offspring_investment: s.mean_offspring_investment,
        repro_counts: s.repro_counts,
        loco_counts: s.loco_counts,
        live_assemblies: s.live_assemblies,
        max_assembly_nodes: s.max_assembly_nodes,
        max_temp_c: s.max_temp_c,
        max_current_a: s.max_current_a,
        max_altitude_m: s.max_altitude_m,
        peak_pathogen_load: s.peak_pathogen_load,
        active_marks: s.active_marks,
        distinct_options_active: s.distinct_options_active,
        mean_option_depth: s.mean_option_depth,
        grammar_nodes_total: s.grammar_nodes_total,
        lexicon_bindings_total: s.lexicon_bindings_total,
        mean_dialect_divergence: s.mean_dialect_divergence,
        mean_valence: s.mean_valence,
        mean_attachment: s.mean_attachment,
        mean_fear: s.mean_fear,
    }
}

fn map_peak(p: YearlyPeakTelemetry) -> YearPeak {
    YearPeak {
        max_temp_c: p.max_temp_c,
        max_temp_x: p.max_temp_x,
        max_temp_y: p.max_temp_y,
        peak_pathogen: p.peak_pathogen,
        peak_pathogen_x: p.peak_pathogen_x,
        peak_pathogen_y: p.peak_pathogen_y,
        max_current_a: p.max_current_a,
        max_current_x: p.max_current_x,
        max_current_y: p.max_current_y,
        max_altitude_m: p.max_altitude_m,
        max_altitude_x: p.max_altitude_x,
        max_altitude_y: p.max_altitude_y,
    }
}

fn load_index_from_sqlite(path: &Path) -> Result<RunIndex, TranslateError> {
    let arch = WorldArchive::open_readonly(path)
        .map_err(|e| TranslateError::Sqlite(e.to_string()))?;

    let meta = match arch.read_meta() {
        Ok(m) => RunMeta {
            schema_version: m.schema_version,
            world_seed: m.world_seed,
            grid_width: m.grid_width,
            grid_height: m.grid_height,
            tile_meters: m.tile_meters,
            profile: m.profile,
            initial_agents: m.initial_agents as u64,
            climate: ClimateSummary {
                warm_edge_temp_c: m.climate.warm_edge_temp_c,
                lat_temp_span_c: m.climate.lat_temp_span_c,
                wind_from_east: m.climate.wind_from_east,
                axial_tilt_deg: m.climate.axial_tilt_deg,
            },
            ablations: m.ablations,
        },
        Err(_) => default_meta(),
    };

    let mut years = arch
        .read_years()
        .map_err(|e| TranslateError::Sqlite(e.to_string()))?;
    years.sort_unstable();
    years.dedup();
    if years.is_empty() {
        return Err(TranslateError::EmptyArchive(path.to_path_buf()));
    }

    let raw_summaries = arch.read_summaries().unwrap_or_default();
    let mut summaries = BTreeMap::new();
    for &yr in &years {
        if let Some(s) = raw_summaries.get(&yr) {
            summaries.insert(yr, map_summary(s.clone()));
        } else {
            summaries.insert(
                yr,
                YearSummary {
                    year: yr,
                    ..YearSummary::default()
                },
            );
        }
    }

    let raw_peaks = arch.read_peaks().unwrap_or_default();
    let peaks: BTreeMap<u32, YearPeak> = raw_peaks
        .into_iter()
        .map(|(yr, p)| (yr, map_peak(p)))
        .collect();
    let has_localized_peaks = !peaks.is_empty();

    let birth_parents = arch.read_birth_edges().unwrap_or_default();
    let has_exact_lineage = !birth_parents.is_empty();

    Ok(RunIndex {
        meta,
        years,
        has_exact_lineage,
        has_localized_peaks,
        summaries,
        peaks,
        birth_parents,
        community_transitions: Vec::new(),
    })
}
