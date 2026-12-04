//! `WorldStore` reading single-file SQLite `WorldArchive` or legacy `.zst` directories
//! with single-pass static terrain regeneration and bounded LRU keyframe caching.

use crate::index::{RunIndex, extract_year_records};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use unosim_ca::BaseTileStrata;
use unosim_core::load_snapshot;
use unosim_sim::{
    ArchiveMeta, DynamicWorldKeyframe, WorldArchive, WorldSim, YearlyPeakTelemetry, YearlySummary,
    decode_keyframe_zst,
};
use unosim_worldgen::{WorldgenConfig, generate_world};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunSlot {
    Primary,
    Compare,
}

#[derive(Debug, Clone)]
pub struct HydratedYear {
    pub year: u32,
    pub width: u16,
    pub height: u16,
    pub base: Arc<Vec<BaseTileStrata>>,
    pub dynamic: DynamicWorldKeyframe,
}

impl HydratedYear {
    pub fn from_world_sim(year: u32, sim: WorldSim) -> Self {
        let width = sim.grid.width;
        let height = sim.grid.height;
        let dynamic = sim.to_dynamic_keyframe();
        let base = Arc::new(sim.grid.base);
        Self {
            year,
            width,
            height,
            base,
            dynamic,
        }
    }
}

enum WorldSource {
    SqliteArchive(PathBuf),
    LegacyZstDir(BTreeMap<u32, PathBuf>),
}

struct RunHandle {
    source: WorldSource,
    index: RunIndex,
    lru_cap: usize,
    lru: Mutex<VecDeque<(u32, Arc<HydratedYear>)>>,
}

impl RunHandle {
    fn open(path: &Path, lru_cap: usize) -> Result<Self, String> {
        if path.is_dir() {
            Self::open_legacy_dir(path, lru_cap)
        } else if path.is_file() {
            Self::open_sqlite(path, lru_cap)
        } else {
            Err(format!("archive path does not exist: {}", path.display()))
        }
    }

    fn open_sqlite(path: &Path, lru_cap: usize) -> Result<Self, String> {
        let arch = WorldArchive::open_readonly(path).map_err(|e| format!("open sqlite {}: {e}", path.display()))?;
        let meta = arch.read_meta().map_err(|e| format!("read meta: {e}"))?;
        let years = arch.read_years().map_err(|e| format!("read years: {e}"))?;
        if years.is_empty() {
            return Err(format!("archive {} contains zero snapshots", path.display()));
        }
        let summaries = arch.read_summaries().map_err(|e| format!("read summaries: {e}"))?;
        let peaks = arch.read_peaks().map_err(|e| format!("read peaks: {e}"))?;
        let birth_parents = arch.read_birth_edges().map_err(|e| format!("read birth edges: {e}"))?;

        let (base_grid_raw, _) = generate_world(&WorldgenConfig {
            width: meta.grid_width as u16,
            height: meta.grid_height as u16,
            seed: meta.world_seed,
            valley_count: 4,
            seal_passes: meta.ablations.ablate_passes,
            climate: meta.climate,
        });
        let base_grid = Arc::new(base_grid_raw.base);

        let mut year_agents = BTreeMap::new();
        let mut year_assemblies = BTreeMap::new();
        let mut agent_paths: BTreeMap<u64, Vec<(u32, u16, u16)>> = BTreeMap::new();
        let mut year_tom_edges = BTreeMap::new();
        let mut year_lexicon_sets = BTreeMap::new();

        for &yr in &years {
            let blob = arch.read_keyframe_blob(yr).map_err(|e| format!("read blob y{yr}: {e}"))?;
            let kf = decode_keyframe_zst(&blob)?;
            let (agents, assemblies, tom_edges, lex_sets) = extract_year_records(&kf, &birth_parents);
            for a in &agents {
                agent_paths.entry(a.id).or_default().push((yr, a.x, a.y));
            }
            year_agents.insert(yr, agents);
            year_assemblies.insert(yr, assemblies);
            year_tom_edges.insert(yr, tom_edges);
            year_lexicon_sets.insert(yr, lex_sets);
        }

        let has_exact_lineage = !birth_parents.is_empty()
            || summaries.values().all(|s| s.total_births == 0);
        let has_localized_peaks = !peaks.is_empty();

        let mut index = RunIndex {
            meta,
            years,
            has_exact_lineage,
            has_localized_peaks,
            base_grid,
            summaries,
            peaks,
            birth_parents,
            year_agents,
            year_assemblies,
            agent_paths,
            year_tom_edges,
            year_lexicon_sets,
            communities: BTreeMap::new(),
            community_paths: BTreeMap::new(),
            community_transitions: Vec::new(),
        };
        index.compute_communities();

        Ok(Self {
            source: WorldSource::SqliteArchive(path.to_path_buf()),
            index,
            lru_cap: lru_cap.max(1),
            lru: Mutex::new(VecDeque::new()),
        })
    }

    fn open_legacy_dir(dir: &Path, lru_cap: usize) -> Result<Self, String> {
        let mut files: BTreeMap<u32, PathBuf> = BTreeMap::new();
        let entries = std::fs::read_dir(dir).map_err(|e| format!("read dir {}: {e}", dir.display()))?;
        for ent in entries.flatten() {
            let p = ent.path();
            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                if let Some(rest) = name.strip_prefix("year_").and_then(|s| s.strip_suffix(".zst")) {
                    if let Ok(yr) = rest.parse::<u32>() {
                        files.insert(yr, p);
                    }
                }
            }
        }
        if files.is_empty() {
            return Err(format!("no year_XXXX.zst files found in {}", dir.display()));
        }

        let mut meta_opt: Option<ArchiveMeta> = None;
        let mut base_grid_opt: Option<Arc<Vec<BaseTileStrata>>> = None;
        let mut summaries: BTreeMap<u32, YearlySummary> = BTreeMap::new();
        let peaks: BTreeMap<u32, YearlyPeakTelemetry> = BTreeMap::new();
        let birth_parents: BTreeMap<u64, (u64, Option<u64>)> = BTreeMap::new();
        let mut year_agents = BTreeMap::new();
        let mut year_assemblies = BTreeMap::new();
        let mut agent_paths: BTreeMap<u64, Vec<(u32, u16, u16)>> = BTreeMap::new();
        let mut year_tom_edges = BTreeMap::new();
        let mut year_lexicon_sets = BTreeMap::new();
        let years: Vec<u32> = files.keys().copied().collect();

        for (&yr, path) in &files {
            let sim: WorldSim = load_snapshot(path).map_err(|e| format!("load {}: {e}", path.display()))?;
            if meta_opt.is_none() {
                meta_opt = Some(ArchiveMeta::from_sim(&sim, sim.start_population));
            }
            if base_grid_opt.is_none() {
                base_grid_opt = Some(Arc::new(sim.grid.base.clone()));
            }
            summaries.insert(yr, sim.collect_yearly_summary(yr));
            let kf = sim.to_dynamic_keyframe();
            let (agents, assemblies, tom_edges, lex_sets) = extract_year_records(&kf, &birth_parents);
            for a in &agents {
                agent_paths.entry(a.id).or_default().push((yr, a.x, a.y));
            }
            year_agents.insert(yr, agents);
            year_assemblies.insert(yr, assemblies);
            year_tom_edges.insert(yr, tom_edges);
            year_lexicon_sets.insert(yr, lex_sets);
        }

        let mut index = RunIndex {
            meta: meta_opt.unwrap(),
            years,
            has_exact_lineage: false,
            has_localized_peaks: false,
            base_grid: base_grid_opt.unwrap(),
            summaries,
            peaks,
            birth_parents,
            year_agents,
            year_assemblies,
            agent_paths,
            year_tom_edges,
            year_lexicon_sets,
            communities: BTreeMap::new(),
            community_paths: BTreeMap::new(),
            community_transitions: Vec::new(),
        };
        index.compute_communities();

        Ok(Self {
            source: WorldSource::LegacyZstDir(files),
            index,
            lru_cap: lru_cap.max(1),
            lru: Mutex::new(VecDeque::new()),
        })
    }

    fn get_year(&self, year: u32) -> Result<Arc<HydratedYear>, String> {
        {
            let mut lru = self.lru.lock().map_err(|_| "lru mutex poisoned".to_string())?;
            if let Some(pos) = lru.iter().position(|(y, _)| *y == year) {
                let entry = lru.remove(pos).unwrap();
                let arc = Arc::clone(&entry.1);
                lru.push_back(entry);
                return Ok(arc);
            }
        }

        let dynamic = match &self.source {
            WorldSource::SqliteArchive(path) => {
                let arch = WorldArchive::open_readonly(path).map_err(|e| format!("reopen archive: {e}"))?;
                let blob = arch
                    .read_keyframe_blob(year)
                    .map_err(|_| format!("year {year} not found in archive"))?;
                decode_keyframe_zst(&blob)?
            }
            WorldSource::LegacyZstDir(files) => {
                let path = files.get(&year).ok_or_else(|| format!("year {year} not found"))?;
                let sim: WorldSim = load_snapshot(path).map_err(|e| format!("load {}: {e}", path.display()))?;
                sim.to_dynamic_keyframe()
            }
        };

        let hydrated = Arc::new(HydratedYear {
            year,
            width: self.index.meta.grid_width as u16,
            height: self.index.meta.grid_height as u16,
            base: Arc::clone(&self.index.base_grid),
            dynamic,
        });

        let mut lru = self.lru.lock().map_err(|_| "lru mutex poisoned".to_string())?;
        if let Some(pos) = lru.iter().position(|(y, _)| *y == year) {
            lru.remove(pos);
        }
        while lru.len() >= self.lru_cap {
            lru.pop_front();
        }
        lru.push_back((year, Arc::clone(&hydrated)));
        Ok(hydrated)
    }

    fn lru_len(&self) -> usize {
        self.lru.lock().map(|g| g.len()).unwrap_or(0)
    }
}

pub struct WorldStore {
    primary: RunHandle,
    compare: Option<RunHandle>,
}

impl WorldStore {
    pub fn open(primary_path: &Path, compare_path: Option<&Path>) -> Result<Self, String> {
        let primary = RunHandle::open(primary_path, 2)?;
        let compare = match compare_path {
            Some(p) => Some(RunHandle::open(p, 1)?),
            None => None,
        };
        Ok(Self { primary, compare })
    }

    pub fn primary(&self) -> &RunIndex {
        &self.primary.index
    }

    pub fn compare(&self) -> Option<&RunIndex> {
        self.compare.as_ref().map(|h| &h.index)
    }

    pub fn index(&self, slot: RunSlot) -> Option<&RunIndex> {
        match slot {
            RunSlot::Primary => Some(&self.primary.index),
            RunSlot::Compare => self.compare.as_ref().map(|h| &h.index),
        }
    }

    pub fn get_year(&self, slot: RunSlot, year: u32) -> Result<Arc<HydratedYear>, String> {
        match slot {
            RunSlot::Primary => self.primary.get_year(year),
            RunSlot::Compare => self
                .compare
                .as_ref()
                .ok_or_else(|| "no compare archive loaded".to_string())?
                .get_year(year),
        }
    }

    pub fn lru_len(&self, slot: RunSlot) -> usize {
        match slot {
            RunSlot::Primary => self.primary.lru_len(),
            RunSlot::Compare => self.compare.as_ref().map(|h| h.lru_len()).unwrap_or(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unosim_core::{ProfileConfig, save_snapshot};
    use unosim_sim::{WorldSim, run_sweep_to_archive};

    #[test]
    fn store_opens_sqlite_archive_enforces_lru_cap_and_handles_extinct_year() {
        let path = std::env::temp_dir().join(format!("unosim_tr_store_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let cfg = ProfileConfig::research_default(11, 64);
        let _ = run_sweep_to_archive(cfg, 2, 30, false, &path, |_, _| {}).expect("sweep");
        let store = WorldStore::open(&path, None).expect("open sqlite");
        assert_eq!(store.primary().years, vec![0, 1, 2]);
        assert!(store.primary().has_localized_peaks);
        let _y0 = store.get_year(RunSlot::Primary, 0).expect("y0");
        let _y1 = store.get_year(RunSlot::Primary, 1).expect("y1");
        let _y2 = store.get_year(RunSlot::Primary, 2).expect("y2");
        assert!(store.lru_len(RunSlot::Primary) <= 2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn store_opens_legacy_zst_directory_with_extinct_year_safely() {
        let dir = std::env::temp_dir().join(format!("unosim_tr_zst_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let cfg = ProfileConfig::research_default(13, 64);
        let (mut sim, _) = WorldSim::new(cfg, 10);
        save_snapshot(&dir.join("year_0000.zst"), &sim, 1).expect("y0");
        for ch in &mut sim.chunks {
            ch.hot.clear();
            ch.cold.clear();
            ch.held_matter.clear();
            ch.repro_cooldown_tick.clear();
        }
        save_snapshot(&dir.join("year_0001.zst"), &sim, 1).expect("y1");
        let store = WorldStore::open(&dir, None).expect("open legacy dir");
        assert_eq!(store.primary().years, vec![0, 1]);
        assert!(!store.primary().has_exact_lineage);
        assert!(!store.primary().has_localized_peaks);
        assert_eq!(store.primary().summaries[&1].population, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
