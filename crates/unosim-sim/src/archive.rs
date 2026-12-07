//! Single-file SQLite World Archive (`world.sqlite`) storing structured metadata,
//! yearly summaries, localized intra-year peak coordinates, exact provenance edges,
//! and compact seed-stripped Zstd dynamic keyframes (zero `.zst`/`.json` files on disk).

use crate::provenance::ProvenanceEdge;
use crate::world::{DynamicWorldKeyframe, WorldSim, YearlyPeakTelemetry, YearlySummary};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use unosim_core::{AblationConfig, ProfileKind};
use unosim_worldgen::ClimateConfig;

const KEYFRAME_MAGIC: [u8; 8] = *b"UNOSIMKF";
const ARCHIVE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveMeta {
    pub schema_version: u32,
    pub world_seed: u64,
    pub grid_width: u32,
    pub grid_height: u32,
    pub tile_meters: f32,
    pub profile: ProfileKind,
    pub initial_agents: usize,
    pub climate: ClimateConfig,
    pub ablations: AblationConfig,
}

impl ArchiveMeta {
    pub fn from_sim(sim: &WorldSim, initial_agents: usize) -> Self {
        Self {
            schema_version: ARCHIVE_SCHEMA_VERSION,
            world_seed: sim.config.world_seed,
            grid_width: sim.config.grid_width,
            grid_height: sim.config.grid_height,
            tile_meters: sim.config.scale.tile_meters,
            profile: sim.config.profile,
            initial_agents,
            climate: sim.climate,
            ablations: sim.config.ablations,
        }
    }
}

pub fn encode_keyframe_zst(kf: &DynamicWorldKeyframe, level: i32) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(64 * 1024);
    out.write_all(&KEYFRAME_MAGIC).map_err(|e| e.to_string())?;
    let mut enc = zstd::Encoder::new(&mut out, level).map_err(|e| e.to_string())?;
    bincode::serialize_into(&mut enc, kf).map_err(|e| e.to_string())?;
    enc.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn decode_keyframe_zst(bytes: &[u8]) -> Result<DynamicWorldKeyframe, String> {
    if bytes.len() < 8 || bytes[..8] != KEYFRAME_MAGIC {
        return Err("invalid keyframe magic header".to_string());
    }
    let mut dec = zstd::Decoder::new(&bytes[8..]).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    dec.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    bincode::deserialize(&raw).map_err(|e| e.to_string())
}

pub struct WorldArchive {
    conn: Connection,
}

impl WorldArchive {
    pub fn create(path: &Path, meta: &ArchiveMeta) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        // Clear any pre-existing archive and SQLite WAL/SHM sidecars cleanly so overwriting
        // an existing `--archive` path never leaves stale years or colliding provenance edge IDs.
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS world_meta (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS yearly_summaries (
                 year INTEGER PRIMARY KEY,
                 tick INTEGER NOT NULL,
                 population INTEGER NOT NULL,
                 total_births INTEGER NOT NULL,
                 total_deaths INTEGER NOT NULL,
                 total_migrations INTEGER NOT NULL,
                 active_chunks INTEGER NOT NULL,
                 mean_body_mass_kg REAL NOT NULL,
                 mean_thermal_pref_c REAL NOT NULL,
                 mean_homeothermy REAL NOT NULL,
                 mean_affiliation_polarity REAL NOT NULL,
                 mean_offspring_investment REAL NOT NULL,
                 repro_a INTEGER NOT NULL,
                 repro_h INTEGER NOT NULL,
                 repro_m INTEGER NOT NULL,
                 repro_b INTEGER NOT NULL,
                 loco_t INTEGER NOT NULL,
                 loco_a INTEGER NOT NULL,
                 loco_c INTEGER NOT NULL,
                 live_assemblies INTEGER NOT NULL,
                 max_assembly_nodes INTEGER NOT NULL,
                 max_temp_c REAL NOT NULL,
                 max_current_a REAL NOT NULL,
                 max_altitude_m REAL NOT NULL,
                 peak_pathogen_load REAL NOT NULL,
                 active_marks INTEGER NOT NULL,
                 distinct_options_active INTEGER NOT NULL,
                 mean_option_depth REAL NOT NULL,
                 grammar_nodes_total INTEGER NOT NULL,
                 lexicon_bindings_total INTEGER NOT NULL,
                 mean_dialect_divergence REAL NOT NULL,
                 mean_valence REAL NOT NULL,
                 mean_attachment REAL NOT NULL,
                 mean_fear REAL NOT NULL
             );
             CREATE TABLE IF NOT EXISTS yearly_peaks (
                 year INTEGER PRIMARY KEY,
                 max_temp_c REAL NOT NULL,
                 max_temp_x INTEGER NOT NULL,
                 max_temp_y INTEGER NOT NULL,
                 peak_pathogen REAL NOT NULL,
                 peak_pathogen_x INTEGER NOT NULL,
                 peak_pathogen_y INTEGER NOT NULL,
                 max_current_a REAL NOT NULL,
                 max_current_x INTEGER NOT NULL,
                 max_current_y INTEGER NOT NULL,
                 max_current_asm_id INTEGER,
                 max_altitude_m REAL NOT NULL,
                 max_altitude_x INTEGER NOT NULL,
                 max_altitude_y INTEGER NOT NULL,
                 max_altitude_asm_id INTEGER
             );
             CREATE TABLE IF NOT EXISTS provenance_edges (
                 edge_id INTEGER PRIMARY KEY,
                 tick INTEGER NOT NULL,
                 actor_id INTEGER NOT NULL,
                 verb INTEGER NOT NULL,
                 target_id INTEGER NOT NULL,
                 cause_edge_id INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_prov_tick ON provenance_edges(tick);
             CREATE INDEX IF NOT EXISTS idx_prov_verb ON provenance_edges(verb);
             CREATE INDEX IF NOT EXISTS idx_prov_target ON provenance_edges(target_id);
             CREATE TABLE IF NOT EXISTS snapshots (
                 year INTEGER PRIMARY KEY,
                 keyframe_blob BLOB NOT NULL
             );",
        )?;
        let mut arch = Self { conn };
        arch.write_meta(meta)?;
        Ok(arch)
    }

    pub fn open_readonly(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Ok(Self { conn })
    }

    fn write_meta(&mut self, meta: &ArchiveMeta) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare("INSERT OR REPLACE INTO world_meta (key, value) VALUES (?1, ?2)")?;
            let ab = meta.ablations;
            let cl = meta.climate;
            let rows: [(&str, String); 21] = [
                ("schema_version", meta.schema_version.to_string()),
                ("world_seed", meta.world_seed.to_string()),
                ("grid_width", meta.grid_width.to_string()),
                ("grid_height", meta.grid_height.to_string()),
                ("tile_meters", meta.tile_meters.to_string()),
                ("profile", if meta.profile == ProfileKind::PersistentWorld { "persistent".into() } else { "research".into() }),
                ("initial_agents", meta.initial_agents.to_string()),
                ("climate_warm_edge_temp_c", cl.warm_edge_temp_c.to_string()),
                ("climate_lat_temp_span_c", cl.lat_temp_span_c.to_string()),
                ("climate_wind_from_east", (cl.wind_from_east as u8).to_string()),
                ("climate_axial_tilt_deg", cl.axial_tilt_deg.to_string()),
                ("ablate_empowerment", (ab.ablate_empowerment as u8).to_string()),
                ("ablate_curiosity", (ab.ablate_curiosity as u8).to_string()),
                ("ablate_grammar", (ab.ablate_grammar as u8).to_string()),
                ("ablate_signals", (ab.ablate_signals as u8).to_string()),
                ("ablate_imitation", (ab.ablate_imitation as u8).to_string()),
                ("ablate_tom", (ab.ablate_tom as u8).to_string()),
                ("ablate_affiliation", (ab.ablate_affiliation as u8).to_string()),
                ("ablate_pathogens", (ab.ablate_pathogens as u8).to_string()),
                ("ablate_passes", (ab.ablate_passes as u8).to_string()),
                ("ablate_beacon", (ab.ablate_beacon as u8).to_string()),
            ];
            for (k, v) in rows {
                stmt.execute(params![k, v])?;
            }
        }
        tx.commit()
    }

    pub fn write_year(
        &mut self,
        year: u32,
        s: &YearlySummary,
        p: &YearlyPeakTelemetry,
        keyframe_blob: &[u8],
    ) -> rusqlite::Result<()> {
        self.write_year_with_edges(year, s, p, keyframe_blob, &[])
    }

    pub fn write_year_with_edges(
        &mut self,
        year: u32,
        s: &YearlySummary,
        p: &YearlyPeakTelemetry,
        keyframe_blob: &[u8],
        edges: &[(u64, ProvenanceEdge)],
    ) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO yearly_summaries (
                year, tick, population, total_births, total_deaths, total_migrations, active_chunks,
                mean_body_mass_kg, mean_thermal_pref_c, mean_homeothermy, mean_affiliation_polarity,
                mean_offspring_investment, repro_a, repro_h, repro_m, repro_b, loco_t, loco_a, loco_c,
                live_assemblies, max_assembly_nodes, max_temp_c, max_current_a, max_altitude_m,
                peak_pathogen_load, active_marks, distinct_options_active, mean_option_depth,
                grammar_nodes_total, lexicon_bindings_total, mean_dialect_divergence,
                mean_valence, mean_attachment, mean_fear
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34
            )",
            params![
                year as i64,
                s.tick as i64,
                s.population as i64,
                s.total_births as i64,
                s.total_deaths as i64,
                s.total_migrations as i64,
                s.active_chunks as i64,
                s.mean_body_mass_kg as f64,
                s.mean_thermal_pref_c as f64,
                s.mean_homeothermy as f64,
                s.mean_affiliation_polarity as f64,
                s.mean_offspring_investment as f64,
                s.repro_counts[0] as i64,
                s.repro_counts[1] as i64,
                s.repro_counts[2] as i64,
                s.repro_counts[3] as i64,
                s.loco_counts[0] as i64,
                s.loco_counts[1] as i64,
                s.loco_counts[2] as i64,
                s.live_assemblies as i64,
                s.max_assembly_nodes as i64,
                s.max_temp_c as f64,
                s.max_current_a as f64,
                s.max_altitude_m as f64,
                s.peak_pathogen_load as f64,
                s.active_marks as i64,
                s.distinct_options_active as i64,
                s.mean_option_depth as f64,
                s.grammar_nodes_total as i64,
                s.lexicon_bindings_total as i64,
                s.mean_dialect_divergence as f64,
                s.mean_valence as f64,
                s.mean_attachment as f64,
                s.mean_fear as f64,
            ],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO yearly_peaks (
                year, max_temp_c, max_temp_x, max_temp_y, peak_pathogen, peak_pathogen_x, peak_pathogen_y,
                max_current_a, max_current_x, max_current_y, max_current_asm_id,
                max_altitude_m, max_altitude_x, max_altitude_y, max_altitude_asm_id
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                year as i64,
                p.max_temp_c as f64,
                p.max_temp_x as i64,
                p.max_temp_y as i64,
                p.peak_pathogen as f64,
                p.peak_pathogen_x as i64,
                p.peak_pathogen_y as i64,
                p.max_current_a as f64,
                p.max_current_x as i64,
                p.max_current_y as i64,
                p.max_current_asm_id.map(|v| v as i64),
                p.max_altitude_m as f64,
                p.max_altitude_x as i64,
                p.max_altitude_y as i64,
                p.max_altitude_asm_id.map(|v| v as i64),
            ],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO snapshots (year, keyframe_blob) VALUES (?1, ?2)",
            params![year as i64, keyframe_blob],
        )?;
        if !edges.is_empty() {
            let mut stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO provenance_edges (edge_id, tick, actor_id, verb, target_id, cause_edge_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (id, e) in edges {
                stmt.execute(params![
                    *id as i64,
                    e.tick as i64,
                    e.actor_id as i64,
                    e.verb as i64,
                    e.target_id as i64,
                    e.cause_edge_id as i64,
                ])?;
            }
        }
        tx.commit()
    }

    /// Persist a batch of provenance edges mid-year so booming years with >8,192 events
    /// never evict birth or assembly edges from the bounded in-RAM ring.
    pub fn write_provenance_batch(&mut self, edges: &[(u64, ProvenanceEdge)]) -> rusqlite::Result<()> {
        if edges.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO provenance_edges (edge_id, tick, actor_id, verb, target_id, cause_edge_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (id, e) in edges {
                stmt.execute(params![
                    *id as i64,
                    e.tick as i64,
                    e.actor_id as i64,
                    e.verb as i64,
                    e.target_id as i64,
                    e.cause_edge_id as i64,
                ])?;
            }
        }
        tx.commit()
    }

    /// Flush and truncate the WAL journal and switch to DELETE journal mode so a finished
    /// archive leaves a strictly self-contained single `.sqlite` file on disk (zero `-wal`/`-shm` sidecars).
    pub fn finalize(self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "PRAGMA wal_checkpoint(TRUNCATE);
             PRAGMA journal_mode=DELETE;",
        )?;
        Ok(())
    }

    pub fn read_meta(&self) -> rusqlite::Result<ArchiveMeta> {
        let mut stmt = self.conn.prepare("SELECT key, value FROM world_meta")?;
        let mut map = BTreeMap::<String, String>::new();
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (k, v) = row?;
            map.insert(k, v);
        }
        let get_u64 = |k: &str, d: u64| map.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        let get_f32 = |k: &str, d: f32| map.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        let get_bool = |k: &str, d: bool| map.get(k).map(|v| v == "1" || v == "true").unwrap_or(d);
        let cl_def = ClimateConfig::default();
        Ok(ArchiveMeta {
            schema_version: get_u64("schema_version", ARCHIVE_SCHEMA_VERSION as u64) as u32,
            world_seed: get_u64("world_seed", 42),
            grid_width: get_u64("grid_width", 256) as u32,
            grid_height: get_u64("grid_height", 256) as u32,
            tile_meters: get_f32("tile_meters", 4.0),
            profile: if map.get("profile").map(|s| s == "persistent").unwrap_or(false) {
                ProfileKind::PersistentWorld
            } else {
                ProfileKind::ResearchSweep
            },
            initial_agents: get_u64("initial_agents", 500) as usize,
            climate: ClimateConfig {
                warm_edge_temp_c: get_f32("climate_warm_edge_temp_c", cl_def.warm_edge_temp_c),
                lat_temp_span_c: get_f32("climate_lat_temp_span_c", cl_def.lat_temp_span_c),
                wind_from_east: get_bool("climate_wind_from_east", cl_def.wind_from_east),
                axial_tilt_deg: get_f32("climate_axial_tilt_deg", cl_def.axial_tilt_deg),
            },
            ablations: AblationConfig {
                ablate_empowerment: get_bool("ablate_empowerment", false),
                ablate_curiosity: get_bool("ablate_curiosity", false),
                ablate_grammar: get_bool("ablate_grammar", false),
                ablate_signals: get_bool("ablate_signals", false),
                ablate_imitation: get_bool("ablate_imitation", false),
                ablate_tom: get_bool("ablate_tom", false),
                ablate_affiliation: get_bool("ablate_affiliation", false),
                ablate_pathogens: get_bool("ablate_pathogens", false),
                ablate_passes: get_bool("ablate_passes", false),
                ablate_beacon: get_bool("ablate_beacon", false),
            },
        })
    }

    pub fn read_years(&self) -> rusqlite::Result<Vec<u32>> {
        let mut stmt = self.conn.prepare("SELECT year FROM snapshots ORDER BY year ASC")?;
        let rows = stmt.query_map([], |r| Ok(r.get::<_, i64>(0)? as u32))?;
        let mut years = Vec::new();
        for y in rows {
            years.push(y?);
        }
        Ok(years)
    }

    pub fn read_summaries(&self) -> rusqlite::Result<BTreeMap<u32, YearlySummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT year, tick, population, total_births, total_deaths, total_migrations, active_chunks,
                    mean_body_mass_kg, mean_thermal_pref_c, mean_homeothermy, mean_affiliation_polarity,
                    mean_offspring_investment, repro_a, repro_h, repro_m, repro_b, loco_t, loco_a, loco_c,
                    live_assemblies, max_assembly_nodes, max_temp_c, max_current_a, max_altitude_m,
                    peak_pathogen_load, active_marks, distinct_options_active, mean_option_depth,
                    grammar_nodes_total, lexicon_bindings_total, mean_dialect_divergence,
                    mean_valence, mean_attachment, mean_fear
             FROM yearly_summaries ORDER BY year ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let year = r.get::<_, i64>(0)? as u32;
            Ok((
                year,
                YearlySummary {
                    year,
                    tick: r.get::<_, i64>(1)? as u64,
                    population: r.get::<_, i64>(2)? as usize,
                    total_births: r.get::<_, i64>(3)? as u64,
                    total_deaths: r.get::<_, i64>(4)? as u64,
                    total_migrations: r.get::<_, i64>(5)? as u64,
                    active_chunks: r.get::<_, i64>(6)? as usize,
                    mean_body_mass_kg: r.get::<_, f64>(7)? as f32,
                    mean_thermal_pref_c: r.get::<_, f64>(8)? as f32,
                    mean_homeothermy: r.get::<_, f64>(9)? as f32,
                    mean_affiliation_polarity: r.get::<_, f64>(10)? as f32,
                    mean_offspring_investment: r.get::<_, f64>(11)? as f32,
                    repro_counts: [
                        r.get::<_, i64>(12)? as u32,
                        r.get::<_, i64>(13)? as u32,
                        r.get::<_, i64>(14)? as u32,
                        r.get::<_, i64>(15)? as u32,
                    ],
                    loco_counts: [
                        r.get::<_, i64>(16)? as u32,
                        r.get::<_, i64>(17)? as u32,
                        r.get::<_, i64>(18)? as u32,
                    ],
                    live_assemblies: r.get::<_, i64>(19)? as usize,
                    max_assembly_nodes: r.get::<_, i64>(20)? as usize,
                    max_temp_c: r.get::<_, f64>(21)? as f32,
                    max_current_a: r.get::<_, f64>(22)? as f32,
                    max_altitude_m: r.get::<_, f64>(23)? as f32,
                    peak_pathogen_load: r.get::<_, f64>(24)? as f32,
                    active_marks: r.get::<_, i64>(25)? as usize,
                    distinct_options_active: r.get::<_, i64>(26)? as usize,
                    mean_option_depth: r.get::<_, f64>(27)? as f32,
                    grammar_nodes_total: r.get::<_, i64>(28)? as usize,
                    lexicon_bindings_total: r.get::<_, i64>(29)? as usize,
                    mean_dialect_divergence: r.get::<_, f64>(30)? as f32,
                    mean_valence: r.get::<_, f64>(31)? as f32,
                    mean_attachment: r.get::<_, f64>(32)? as f32,
                    mean_fear: r.get::<_, f64>(33)? as f32,
                },
            ))
        })?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (y, s) = row?;
            out.insert(y, s);
        }
        Ok(out)
    }

    pub fn read_peaks(&self) -> rusqlite::Result<BTreeMap<u32, YearlyPeakTelemetry>> {
        let mut stmt = self.conn.prepare(
            "SELECT year, max_temp_c, max_temp_x, max_temp_y, peak_pathogen, peak_pathogen_x, peak_pathogen_y,
                    max_current_a, max_current_x, max_current_y, max_current_asm_id,
                    max_altitude_m, max_altitude_x, max_altitude_y, max_altitude_asm_id
             FROM yearly_peaks ORDER BY year ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let year = r.get::<_, i64>(0)? as u32;
            Ok((
                year,
                YearlyPeakTelemetry {
                    max_temp_c: r.get::<_, f64>(1)? as f32,
                    max_temp_x: r.get::<_, i64>(2)? as u16,
                    max_temp_y: r.get::<_, i64>(3)? as u16,
                    peak_pathogen: r.get::<_, f64>(4)? as f32,
                    peak_pathogen_x: r.get::<_, i64>(5)? as u16,
                    peak_pathogen_y: r.get::<_, i64>(6)? as u16,
                    max_current_a: r.get::<_, f64>(7)? as f32,
                    max_current_x: r.get::<_, i64>(8)? as u16,
                    max_current_y: r.get::<_, i64>(9)? as u16,
                    max_current_asm_id: r.get::<_, Option<i64>>(10)?.map(|v| v as u64),
                    max_altitude_m: r.get::<_, f64>(11)? as f32,
                    max_altitude_x: r.get::<_, i64>(12)? as u16,
                    max_altitude_y: r.get::<_, i64>(13)? as u16,
                    max_altitude_asm_id: r.get::<_, Option<i64>>(14)?.map(|v| v as u64),
                },
            ))
        })?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (y, p) = row?;
            out.insert(y, p);
        }
        Ok(out)
    }

    /// Return `child_id -> (parent_a, Option<parent_b>)` for all recorded birth edges (`verb == MotorPrim::Mate as u8`).
    pub fn read_birth_edges(&self) -> rusqlite::Result<BTreeMap<u64, (u64, Option<u64>)>> {
        let mate_verb = unosim_mind::MotorPrim::Mate as i64;
        let mut stmt = self.conn.prepare(
            "SELECT actor_id, target_id, cause_edge_id FROM provenance_edges WHERE verb = ?1 ORDER BY edge_id ASC",
        )?;
        let rows = stmt.query_map([mate_verb], |r| {
            let parent_a = r.get::<_, i64>(0)? as u64;
            let child_id = r.get::<_, i64>(1)? as u64;
            let parent_b_raw = r.get::<_, i64>(2)? as u64;
            let parent_b = if parent_b_raw == 0 { None } else { Some(parent_b_raw) };
            Ok((child_id, (parent_a, parent_b)))
        })?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (child, parents) = row?;
            out.insert(child, parents);
        }
        Ok(out)
    }

    pub fn read_keyframe_blob(&self, year: u32) -> rusqlite::Result<Vec<u8>> {
        self.conn.query_row(
            "SELECT keyframe_blob FROM snapshots WHERE year = ?1",
            [year as i64],
            |r| r.get(0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::WorldSim;
    use unosim_core::ProfileConfig;
    use unosim_worldgen::WorldgenConfig;

    #[test]
    fn dynamic_keyframe_hydrates_bit_exact_world_hash() {
        let cfg = ProfileConfig::research_default(42, 64);
        let (mut sim, _) = WorldSim::new(cfg.clone(), 40);
        let mut due = Vec::new();
        for _ in 0..288 {
            sim.step_tick(false, &mut due, None);
        }
        let expected_hash = sim.canonical_hash();
        let kf = sim.to_dynamic_keyframe();
        let bytes = encode_keyframe_zst(&kf, 3).expect("encode");
        let decoded = decode_keyframe_zst(&bytes).expect("decode");
        let (base_grid, _) = unosim_worldgen::generate_world(&WorldgenConfig {
            width: cfg.grid_width as u16,
            height: cfg.grid_height as u16,
            seed: cfg.world_seed,
            valley_count: 4,
            seal_passes: cfg.ablations.ablate_passes,
            climate: sim.climate,
        });
        let hydrated = decoded.hydrate_with_base(base_grid.base, sim.portals.clone());
        assert_eq!(hydrated.canonical_hash(), expected_hash);
    }

    #[test]
    fn world_archive_roundtrips_all_five_tables_and_flushes_births() {
        let path = std::env::temp_dir().join(format!("unosim_arch_test_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let cfg = ProfileConfig::research_default(7, 64);
        let _ = crate::world::run_sweep_to_archive(cfg, 1, 40, false, &path, |_, _| {}).expect("sweep");
        let arch = WorldArchive::open_readonly(&path).expect("open archive");
        let meta = arch.read_meta().expect("meta");
        assert_eq!(meta.world_seed, 7);
        assert_eq!(meta.grid_width, 64);
        assert_eq!(arch.read_years().expect("years"), vec![0, 1]);
        assert_eq!(arch.read_summaries().expect("summaries").len(), 2);
        assert!(arch.read_peaks().expect("peaks").contains_key(&1));
        assert!(!arch.read_keyframe_blob(1).expect("blob").is_empty());
        assert!(
            !std::path::Path::new(&format!("{}-wal", path.display())).exists(),
            "finalized archive must not leave -wal sidecar"
        );
        assert!(
            !std::path::Path::new(&format!("{}-shm", path.display())).exists(),
            "finalized archive must not leave -shm sidecar"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn world_archive_create_overwrites_existing_without_stale_years_or_edges() {
        let path = std::env::temp_dir().join(format!("unosim_arch_overwrite_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);

        let cfg1 = ProfileConfig::research_default(42, 64);
        let (sim1, _) = WorldSim::new(cfg1, 20);
        let meta1 = ArchiveMeta::from_sim(&sim1, 20);
        let ys1 = sim1.collect_yearly_summary(0);
        let kf1 = encode_keyframe_zst(&sim1.to_dynamic_keyframe(), 1).expect("kf1");
        {
            let mut a1 = WorldArchive::create(&path, &meta1).expect("create1");
            let birth_verb = unosim_mind::MotorPrim::Mate as u8;
            a1.write_year_with_edges(
                0,
                &ys1,
                &YearlyPeakTelemetry::default(),
                &kf1,
                &[(1, ProvenanceEdge { tick: 10, actor_id: 100, verb: birth_verb, target_id: 200, cause_edge_id: 0 })],
            )
            .expect("w0");
            a1.write_year(1, &ys1, &YearlyPeakTelemetry::default(), &kf1).expect("w1");
            a1.write_year(2, &ys1, &YearlyPeakTelemetry::default(), &kf1).expect("w2");
        }

        // Overwrite the exact same file path with a shorter seed-99 archive and a different birth edge at id=1
        let cfg2 = ProfileConfig::research_default(99, 64);
        let (sim2, _) = WorldSim::new(cfg2, 15);
        let meta2 = ArchiveMeta::from_sim(&sim2, 15);
        let ys2 = sim2.collect_yearly_summary(0);
        let kf2 = encode_keyframe_zst(&sim2.to_dynamic_keyframe(), 1).expect("kf2");
        {
            let mut a2 = WorldArchive::create(&path, &meta2).expect("create2");
            let birth_verb = unosim_mind::MotorPrim::Mate as u8;
            a2.write_year_with_edges(
                0,
                &ys2,
                &YearlyPeakTelemetry::default(),
                &kf2,
                &[(1, ProvenanceEdge { tick: 5, actor_id: 777, verb: birth_verb, target_id: 888, cause_edge_id: 0 })],
            )
            .expect("w0-new");
        }

        let ro = WorldArchive::open_readonly(&path).expect("ro");
        assert_eq!(ro.read_meta().expect("m").world_seed, 99);
        assert_eq!(ro.read_years().expect("years"), vec![0], "stale years from overwritten archive must be gone");
        let births = ro.read_birth_edges().expect("births");
        assert_eq!(births.get(&888), Some(&(777, None)), "new birth edge at edge_id=1 must not collide with stale row");
        assert!(!births.contains_key(&200), "stale birth edge from previous run must be gone");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn write_provenance_batch_preserves_more_than_8192_edges_without_ring_loss() {
        let path = std::env::temp_dir().join(format!("unosim_arch_provbatch_{}.sqlite", std::process::id()));
        let cfg = ProfileConfig::research_default(11, 64);
        let (sim, _) = WorldSim::new(cfg, 10);
        let meta = ArchiveMeta::from_sim(&sim, 10);
        let mut arch = WorldArchive::create(&path, &meta).expect("create");
        let mut ring = crate::provenance::ProvenanceRing::new(8192, None);
        let birth_verb = unosim_mind::MotorPrim::Mate as u8;
        for i in 0..10_000_u64 {
            ring.record(unosim_core::Tick(i), 1000 + i, birth_verb, 20_000 + i, 0);
            if ring.ram_len() >= 4096 {
                arch.write_provenance_batch(&ring.drain_all()).expect("batch");
            }
        }
        arch.write_provenance_batch(&ring.drain_all()).expect("final batch");
        drop(arch);

        let ro = WorldArchive::open_readonly(&path).expect("ro");
        let births = ro.read_birth_edges().expect("births");
        assert_eq!(births.len(), 10_000, "all 10,000 birth edges must be preserved");
        assert_eq!(births.get(&20_000), Some(&(1000, None)));
        assert_eq!(births.get(&29_999), Some(&(10_999, None)));
        let _ = std::fs::remove_file(&path);
    }
}
