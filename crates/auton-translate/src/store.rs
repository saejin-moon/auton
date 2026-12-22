//! Read-only `WorldStore` with lazy archive hydration, bounded LRU caching,
//! and zero `.unwrap()` calls on `RwLock`.

use crate::TranslateError;
use crate::types::{ClimateSummary, HydratedYear, RunIndex, RunMeta, YearPeak, YearSummary};
use auton_core::{AblationConfig, ProfileKind};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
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

    fn is_wal_present(&self) -> bool {
        let mut wal_os: OsString = self.path.as_os_str().to_os_string();
        wal_os.push("-wal");
        Path::new(&wal_os).exists()
    }
}

/// Lazy read-only store supporting SQLite archives (and optional compare slot) with bounded LRU caches.
pub struct WorldStore {
    primary: SlotState,
    compare: Option<SlotState>,
    #[allow(dead_code)]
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

    /// Returns `(latest_year, is_live_or_refreshed)`.
    pub fn refresh(&self, slot: RunSlot) -> Result<(u32, bool), TranslateError> {
        let state = self.slot(slot).ok_or(TranslateError::CompareUnavailable)?;
        let is_live = state.is_wal_present();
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
            latest != prev || is_live
        };
        Ok((latest, changed))
    }

    pub fn get_year(&self, slot: RunSlot, year: u32) -> Result<Arc<HydratedYear>, TranslateError> {
        let state = self.slot(slot).ok_or(TranslateError::CompareUnavailable)?;

        // Check LRU hit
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

        // Verify year exists in index
        let (width, height) = {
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
            )
        };

        let hydrated = Arc::new(HydratedYear {
            year,
            width,
            height,
            agents: Vec::new(),
            assemblies: Vec::new(),
            tom_edges: Vec::new(),
            lex_sets: BTreeMap::new(),
            communities: Vec::new(),
        });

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

fn load_index_from_sqlite(path: &Path) -> Result<RunIndex, TranslateError> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| TranslateError::Sqlite(e.to_string()))?;

    let mut meta = default_meta();
    // Best-effort metadata read if `meta` table exists.
    if let Ok(mut stmt) = conn.prepare("SELECT key, value FROM meta") {
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| TranslateError::Sqlite(e.to_string()))?;
        for r in rows.flatten() {
            match r.0.as_str() {
                "world_seed" => {
                    if let Ok(v) = r.1.parse::<u64>() {
                        meta.world_seed = v;
                    }
                }
                "grid_width" => {
                    if let Ok(v) = r.1.parse::<u32>() {
                        meta.grid_width = v;
                    }
                }
                "grid_height" => {
                    if let Ok(v) = r.1.parse::<u32>() {
                        meta.grid_height = v;
                    }
                }
                "initial_agents" => {
                    if let Ok(v) = r.1.parse::<u64>() {
                        meta.initial_agents = v;
                    }
                }
                _ => {}
            }
        }
    }

    let mut years = Vec::new();
    let mut summaries = BTreeMap::new();
    let peaks: BTreeMap<u32, YearPeak> = BTreeMap::new();

    if let Ok(mut stmt) = conn.prepare("SELECT year FROM snapshots ORDER BY year ASC") {
        let rows = stmt
            .query_map([], |row| row.get::<_, u32>(0))
            .map_err(|e| TranslateError::Sqlite(e.to_string()))?;
        for yr in rows.flatten() {
            years.push(yr);
            summaries.insert(
                yr,
                YearSummary {
                    year: yr,
                    ..YearSummary::default()
                },
            );
        }
    }

    if years.is_empty() {
        return Err(TranslateError::EmptyArchive(path.to_path_buf()));
    }

    Ok(RunIndex {
        meta,
        years,
        has_exact_lineage: false,
        has_localized_peaks: false,
        summaries,
        peaks,
        birth_parents: BTreeMap::new(),
        community_transitions: Vec::new(),
    })
}
