//! sqlite/wal archive store, checkpoints, and async writer thread

use super::codec::{
    FRAME_HEADER_LEN, HEADER_MAGIC, SHARD_MAGIC, decode_framed_zst, decode_shard_raw,
};
use crate::world::WorldSimInner;
use crate::{
    ARCHIVE_SCHEMA_VERSION, ArchiveClimateMeta, ArchiveError, ArchiveLimits, ArchiveMeta,
    DynamicWorldKeyframe, ProvenanceEdge, ShardData, ShardedYearPayload, SnapshotHeader,
    YearlyPeakTelemetry, YearlySummary,
};
use auton_core::{AblationConfig, ProfileKind, TICKS_PER_YEAR};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::mpsc::{self, SyncSender};
use std::thread::JoinHandle;

const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS world_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS yearly_summaries (
    year                      INTEGER PRIMARY KEY,
    tick                      INTEGER NOT NULL,
    population                INTEGER NOT NULL,
    total_births              INTEGER NOT NULL,
    total_deaths              INTEGER NOT NULL,
    total_migrations          INTEGER NOT NULL,
    active_chunks             INTEGER NOT NULL,
    mean_body_mass_kg         REAL NOT NULL,
    mean_thermal_pref_c       REAL NOT NULL,
    mean_homeothermy          REAL NOT NULL,
    mean_affiliation_polarity REAL NOT NULL,
    mean_offspring_investment REAL NOT NULL,
    repro_0                   INTEGER NOT NULL,
    repro_1                   INTEGER NOT NULL,
    repro_2                   INTEGER NOT NULL,
    repro_3                   INTEGER NOT NULL,
    loco_0                    INTEGER NOT NULL,
    loco_1                    INTEGER NOT NULL,
    loco_2                    INTEGER NOT NULL,
    live_assemblies           INTEGER NOT NULL,
    max_assembly_nodes        INTEGER NOT NULL,
    max_temp_c                REAL NOT NULL,
    max_current_a             REAL NOT NULL,
    max_altitude_m            REAL NOT NULL,
    peak_pathogen_load        REAL NOT NULL,
    active_marks              INTEGER NOT NULL,
    distinct_options_active   INTEGER NOT NULL,
    mean_option_depth         REAL NOT NULL,
    grammar_nodes_total       INTEGER NOT NULL,
    lexicon_bindings_total    INTEGER NOT NULL,
    mean_dialect_divergence   REAL NOT NULL,
    mean_valence              REAL NOT NULL,
    mean_attachment           REAL NOT NULL,
    mean_fear                 REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS yearly_peaks (
    year                 INTEGER PRIMARY KEY,
    max_temp_c           REAL NOT NULL,
    max_temp_x           INTEGER NOT NULL,
    max_temp_y           INTEGER NOT NULL,
    peak_pathogen        REAL NOT NULL,
    peak_pathogen_x      INTEGER NOT NULL,
    peak_pathogen_y      INTEGER NOT NULL,
    max_current_a        REAL NOT NULL,
    max_current_x        INTEGER NOT NULL,
    max_current_y        INTEGER NOT NULL,
    max_current_asm_id   INTEGER,
    max_altitude_m       REAL NOT NULL,
    max_altitude_x       INTEGER NOT NULL,
    max_altitude_y       INTEGER NOT NULL,
    max_altitude_asm_id  INTEGER
);
CREATE TABLE IF NOT EXISTS provenance_edges (
    edge_id       INTEGER PRIMARY KEY,
    tick          INTEGER NOT NULL,
    actor_id      INTEGER NOT NULL,
    verb          INTEGER NOT NULL,
    target_id     INTEGER NOT NULL,
    cause_edge_id INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_prov_tick ON provenance_edges(tick);
CREATE INDEX IF NOT EXISTS idx_prov_birth ON provenance_edges(target_id) WHERE verb = 14;
CREATE TABLE IF NOT EXISTS snapshots (
    year          INTEGER PRIMARY KEY,
    keyframe_blob BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS snapshot_headers (
    year        INTEGER PRIMARY KEY,
    header_blob BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS shard_blobs (
    content_hash BLOB PRIMARY KEY,
    raw_len      INTEGER NOT NULL,
    zstd_blob    BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS snapshot_shards (
    year         INTEGER NOT NULL,
    shard_id     INTEGER NOT NULL,
    is_delta     INTEGER NOT NULL,
    base_year    INTEGER NOT NULL,
    content_hash BLOB NOT NULL,
    PRIMARY KEY (year, shard_id)
);
CREATE TABLE IF NOT EXISTS checkpoint_state (
    id            INTEGER PRIMARY KEY CHECK (id = 0),
    tick          INTEGER NOT NULL,
    year          INTEGER NOT NULL,
    keyframe_blob BLOB NOT NULL
);
";

fn remove_file_if_exists(path: &Path) -> Result<(), ArchiveError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(ArchiveError::CleanupFailed {
            path: path.display().to_string(),
            message: e.to_string(),
        }),
    }
}

fn wal_sidecar_path(db_path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push(suffix);
    std::path::PathBuf::from(os)
}

pub struct WorldArchiveInner {
    conn: Connection,
}

impl WorldArchiveInner {
    pub fn create(path: &Path, meta: &ArchiveMeta) -> Result<Self, ArchiveError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(ArchiveError::Io)?;
        }
        remove_file_if_exists(path)?;
        remove_file_if_exists(&wal_sidecar_path(path, "-wal"))?;
        remove_file_if_exists(&wal_sidecar_path(path, "-shm"))?;

        let conn = Connection::open(path).map_err(ArchiveError::Sqlite)?;
        conn.execute_batch(
            "PRAGMA page_size = 65536;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;",
        )
        .map_err(ArchiveError::Sqlite)?;
        conn.execute_batch(SCHEMA_SQL)
            .map_err(ArchiveError::Sqlite)?;

        let mut arch = Self { conn };
        arch.write_meta(meta)?;
        Ok(arch)
    }

    pub fn open_for_resume(path: &Path) -> Result<Self, ArchiveError> {
        let conn = Connection::open(path).map_err(ArchiveError::Sqlite)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;",
        )
        .map_err(ArchiveError::Sqlite)?;
        let arch = Self { conn };
        let _ = arch.read_meta()?; // checks schema_version == ARCHIVE_SCHEMA_VERSION
        Ok(arch)
    }

    pub fn open_readonly(path: &Path) -> Result<Self, ArchiveError> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags).map_err(ArchiveError::Sqlite)?;
        let arch = Self { conn };
        let _ = arch.read_meta()?; // checks schema_version == ARCHIVE_SCHEMA_VERSION
        Ok(arch)
    }

    fn write_meta(&mut self, meta: &ArchiveMeta) -> Result<(), ArchiveError> {
        let profile_str = match meta.profile {
            ProfileKind::ResearchSweep => "ResearchSweep",
            ProfileKind::PersistentWorld => "PersistentWorld",
        };
        let abl_json = bincode::serialize(&meta.ablations)
            .map(|b| {
                let mut s = String::with_capacity(b.len() * 2);
                for byte in b {
                    use core::fmt::Write;
                    let _ = write!(&mut s, "{byte:02x}");
                }
                s
            })
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;

        let tx = self.conn.transaction().map_err(ArchiveError::Sqlite)?;
        let pairs: [(&str, String); 13] = [
            ("schema_version", ARCHIVE_SCHEMA_VERSION.to_string()),
            ("world_seed", meta.world_seed.to_string()),
            ("grid_width", meta.grid_width.to_string()),
            ("grid_height", meta.grid_height.to_string()),
            ("tile_meters", meta.tile_meters.to_string()),
            ("profile", profile_str.to_string()),
            ("initial_agents", meta.initial_agents.to_string()),
            ("warm_edge_temp_c", meta.climate.warm_edge_temp_c.to_string()),
            ("lat_temp_span_c", meta.climate.lat_temp_span_c.to_string()),
            ("wind_from_east", meta.climate.wind_from_east.to_string()),
            ("axial_tilt_deg", meta.climate.axial_tilt_deg.to_string()),
            ("ablations_hex", abl_json),
            ("created_v2", "1".to_string()),
        ];
        for (k, v) in pairs {
            tx.execute(
                "INSERT OR REPLACE INTO world_meta (key, value) VALUES (?1, ?2)",
                params![k, v],
            )
            .map_err(ArchiveError::Sqlite)?;
        }
        tx.commit().map_err(ArchiveError::Sqlite)?;
        Ok(())
    }

    fn get_meta_str(&self, key: &str) -> Result<String, ArchiveError> {
        self.conn
            .query_row(
                "SELECT value FROM world_meta WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(ArchiveError::Sqlite)?
            .ok_or_else(|| ArchiveError::MissingMetaKey {
                key: key.to_string(),
            })
    }

    fn get_meta_parse<T: core::str::FromStr>(&self, key: &str) -> Result<T, ArchiveError> {
        let value = self.get_meta_str(key)?;
        value
            .parse::<T>()
            .map_err(|_| ArchiveError::InvalidMetaValue {
                key: key.to_string(),
                value,
            })
    }

    pub fn read_meta(&self) -> Result<ArchiveMeta, ArchiveError> {
        let schema_version: u32 = self.get_meta_parse("schema_version")?;
        if schema_version != ARCHIVE_SCHEMA_VERSION {
            return Err(ArchiveError::UnsupportedSchemaVersion {
                found: schema_version,
                expected: ARCHIVE_SCHEMA_VERSION,
            });
        }
        let world_seed: u64 = self.get_meta_parse("world_seed")?;
        let grid_width: u32 = self.get_meta_parse("grid_width")?;
        let grid_height: u32 = self.get_meta_parse("grid_height")?;
        let tile_meters: f32 = self.get_meta_parse("tile_meters")?;
        let profile_str = self.get_meta_str("profile")?;
        let profile = match profile_str.as_str() {
            "ResearchSweep" => ProfileKind::ResearchSweep,
            "PersistentWorld" => ProfileKind::PersistentWorld,
            _ => {
                return Err(ArchiveError::InvalidMetaValue {
                    key: "profile".to_string(),
                    value: profile_str,
                });
            }
        };
        let initial_agents: usize = self.get_meta_parse("initial_agents")?;
        let warm_edge_temp_c: f32 = self.get_meta_parse("warm_edge_temp_c")?;
        let lat_temp_span_c: f32 = self.get_meta_parse("lat_temp_span_c")?;
        let wind_from_east: bool = self.get_meta_parse("wind_from_east")?;
        let axial_tilt_deg: f32 = self.get_meta_parse("axial_tilt_deg")?;
        let abl_hex = self.get_meta_str("ablations_hex")?;
        let abl_bytes = decode_hex(&abl_hex).ok_or_else(|| ArchiveError::InvalidMetaValue {
            key: "ablations_hex".to_string(),
            value: abl_hex.clone(),
        })?;
        let ablations: AblationConfig = bincode::deserialize(&abl_bytes)
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;

        Ok(ArchiveMeta {
            schema_version,
            world_seed,
            grid_width,
            grid_height,
            tile_meters,
            profile,
            initial_agents,
            climate: ArchiveClimateMeta {
                warm_edge_temp_c,
                lat_temp_span_c,
                wind_from_east,
                axial_tilt_deg,
            },
            ablations,
        })
    }

    fn insert_summary_tx(
        tx: &rusqlite::Transaction<'_>,
        year: u32,
        s: &YearlySummary,
    ) -> Result<(), ArchiveError> {
        tx.execute(
            "INSERT OR REPLACE INTO yearly_summaries VALUES (
                ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,
                ?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31,?32,?33,?34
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
        )
        .map_err(ArchiveError::Sqlite)?;
        Ok(())
    }

    fn insert_peaks_tx(
        tx: &rusqlite::Transaction<'_>,
        year: u32,
        p: &YearlyPeakTelemetry,
    ) -> Result<(), ArchiveError> {
        tx.execute(
            "INSERT OR REPLACE INTO yearly_peaks VALUES (
                ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15
            )",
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
        )
        .map_err(ArchiveError::Sqlite)?;
        Ok(())
    }

    fn insert_edges_tx(
        tx: &rusqlite::Transaction<'_>,
        edges: &[(u64, ProvenanceEdge)],
    ) -> Result<(), ArchiveError> {
        if edges.is_empty() {
            return Ok(());
        }
        let mut stmt = tx
            .prepare_cached(
                "INSERT OR REPLACE INTO provenance_edges
                 (edge_id, tick, actor_id, verb, target_id, cause_edge_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .map_err(ArchiveError::Sqlite)?;
        for &(edge_id, e) in edges {
            stmt.execute(params![
                edge_id as i64,
                e.tick as i64,
                e.actor_id as i64,
                e.verb as i64,
                e.target_id as i64,
                e.cause_edge_id as i64,
            ])
            .map_err(ArchiveError::Sqlite)?;
        }
        Ok(())
    }

    pub fn write_year_with_edges(
        &mut self,
        year: u32,
        summary: &YearlySummary,
        peaks: &YearlyPeakTelemetry,
        keyframe_blob: &[u8],
        edges: &[(u64, ProvenanceEdge)],
    ) -> Result<(), ArchiveError> {
        let tx = self.conn.transaction().map_err(ArchiveError::Sqlite)?;
        Self::insert_summary_tx(&tx, year, summary)?;
        Self::insert_peaks_tx(&tx, year, peaks)?;
        tx.execute(
            "INSERT OR REPLACE INTO snapshots (year, keyframe_blob) VALUES (?1, ?2)",
            params![year as i64, keyframe_blob],
        )
        .map_err(ArchiveError::Sqlite)?;
        Self::insert_edges_tx(&tx, edges)?;
        tx.execute("DELETE FROM checkpoint_state WHERE id = 0", [])
            .map_err(ArchiveError::Sqlite)?;
        tx.commit().map_err(ArchiveError::Sqlite)?;
        Ok(())
    }

    pub fn write_sharded_year_with_edges(
        &mut self,
        year: u32,
        summary: &YearlySummary,
        peaks: &YearlyPeakTelemetry,
        payload: &ShardedYearPayload,
        edges: &[(u64, ProvenanceEdge)],
    ) -> Result<(), ArchiveError> {
        let tx = self.conn.transaction().map_err(ArchiveError::Sqlite)?;
        Self::insert_summary_tx(&tx, year, summary)?;
        Self::insert_peaks_tx(&tx, year, peaks)?;
        tx.execute(
            "INSERT OR REPLACE INTO snapshot_headers (year, header_blob) VALUES (?1, ?2)",
            params![year as i64, &payload.header_blob],
        )
        .map_err(ArchiveError::Sqlite)?;
        for s in &payload.shards {
            if !s.zstd_blob.is_empty() {
                tx.execute(
                    "INSERT OR IGNORE INTO shard_blobs (content_hash, raw_len, zstd_blob)
                     VALUES (?1, ?2, ?3)",
                    params![&s.content_hash[..], s.raw_len as i64, &s.zstd_blob],
                )
                .map_err(ArchiveError::Sqlite)?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO snapshot_shards
                 (year, shard_id, is_delta, base_year, content_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    year as i64,
                    s.shard_id as i64,
                    if s.is_delta { 1i64 } else { 0i64 },
                    s.base_year as i64,
                    &s.content_hash[..],
                ],
            )
            .map_err(ArchiveError::Sqlite)?;
        }
        Self::insert_edges_tx(&tx, edges)?;
        tx.execute("DELETE FROM checkpoint_state WHERE id = 0", [])
            .map_err(ArchiveError::Sqlite)?;
        tx.commit().map_err(ArchiveError::Sqlite)?;
        Ok(())
    }

    pub fn write_provenance_batch(
        &mut self,
        edges: &[(u64, ProvenanceEdge)],
    ) -> Result<(), ArchiveError> {
        let tx = self.conn.transaction().map_err(ArchiveError::Sqlite)?;
        Self::insert_edges_tx(&tx, edges)?;
        tx.commit().map_err(ArchiveError::Sqlite)?;
        Ok(())
    }

    pub fn write_checkpoint(
        &mut self,
        tick: u64,
        year: u32,
        blob: &[u8],
    ) -> Result<(), ArchiveError> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO checkpoint_state (id, tick, year, keyframe_blob)
                 VALUES (0, ?1, ?2, ?3)",
                params![tick as i64, year as i64, blob],
            )
            .map_err(ArchiveError::Sqlite)?;
        Ok(())
    }

    pub fn read_checkpoint(&self) -> Result<Option<(u64, u32, Vec<u8>)>, ArchiveError> {
        self.conn
            .query_row(
                "SELECT tick, year, keyframe_blob FROM checkpoint_state WHERE id = 0",
                [],
                |row| {
                    let tick: i64 = row.get(0)?;
                    let year: i64 = row.get(1)?;
                    let blob: Vec<u8> = row.get(2)?;
                    Ok((tick.max(0) as u64, year.max(0) as u32, blob))
                },
            )
            .optional()
            .map_err(ArchiveError::Sqlite)
    }

    pub fn clear_checkpoint(&mut self) -> Result<(), ArchiveError> {
        self.conn
            .execute("DELETE FROM checkpoint_state WHERE id = 0", [])
            .map_err(ArchiveError::Sqlite)?;
        Ok(())
    }

    pub fn read_years(&self) -> Result<Vec<u32>, ArchiveError> {
        let mut stmt = self
            .conn
            .prepare("SELECT year FROM yearly_summaries ORDER BY year ASC")
            .map_err(ArchiveError::Sqlite)?;
        let rows = stmt
            .query_map([], |r| Ok(r.get::<_, i64>(0)? as u32))
            .map_err(ArchiveError::Sqlite)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(ArchiveError::Sqlite)?);
        }
        Ok(out)
    }

    pub fn read_summaries(&self) -> Result<BTreeMap<u32, YearlySummary>, ArchiveError> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM yearly_summaries ORDER BY year ASC")
            .map_err(ArchiveError::Sqlite)?;
        let rows = stmt
            .query_map([], |r| {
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
            })
            .map_err(ArchiveError::Sqlite)?;
        let mut map = BTreeMap::new();
        for r in rows {
            let (y, s) = r.map_err(ArchiveError::Sqlite)?;
            map.insert(y, s);
        }
        Ok(map)
    }

    pub fn read_peaks(&self) -> Result<BTreeMap<u32, YearlyPeakTelemetry>, ArchiveError> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM yearly_peaks ORDER BY year ASC")
            .map_err(ArchiveError::Sqlite)?;
        let rows = stmt
            .query_map([], |r| {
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
            })
            .map_err(ArchiveError::Sqlite)?;
        let mut map = BTreeMap::new();
        for r in rows {
            let (y, p) = r.map_err(ArchiveError::Sqlite)?;
            map.insert(y, p);
        }
        Ok(map)
    }

    pub fn read_birth_edges(&self) -> Result<BTreeMap<u64, (u64, Option<u64>)>, ArchiveError> {
        let mut stmt = self
            .conn
            .prepare("SELECT target_id, actor_id, cause_edge_id FROM provenance_edges WHERE verb = 14")
            .map_err(ArchiveError::Sqlite)?;
        let rows = stmt
            .query_map([], |r| {
                let child = r.get::<_, i64>(0)? as u64;
                let pa = r.get::<_, i64>(1)? as u64;
                let pb = r.get::<_, i64>(2)? as u64;
                Ok((child, (pa, if pb == 0 { None } else { Some(pb) })))
            })
            .map_err(ArchiveError::Sqlite)?;
        let mut map = BTreeMap::new();
        for r in rows {
            let (c, p) = r.map_err(ArchiveError::Sqlite)?;
            map.insert(c, p);
        }
        Ok(map)
    }

    pub fn read_max_edge_id(&self) -> Result<u64, ArchiveError> {
        let max_id: Option<i64> = self
            .conn
            .query_row("SELECT MAX(edge_id) FROM provenance_edges", [], |r| r.get(0))
            .map_err(ArchiveError::Sqlite)?;
        Ok(max_id.unwrap_or(0).max(0) as u64)
    }

    pub fn read_year_header(&self, year: u32) -> Result<SnapshotHeader, ArchiveError> {
        let blob: Vec<u8> = self
            .conn
            .query_row(
                "SELECT header_blob FROM snapshot_headers WHERE year = ?1",
                params![year as i64],
                |r| r.get(0),
            )
            .optional()
            .map_err(ArchiveError::Sqlite)?
            .ok_or(ArchiveError::MissingShard { year, shard_id: 0 })?;
        decode_framed_zst(HEADER_MAGIC, &blob, ArchiveLimits::default())
    }

    fn read_shard_raw_bytes(
        &self,
        year: u32,
        shard_id: u32,
        limits: ArchiveLimits,
    ) -> Result<Vec<u8>, ArchiveError> {
        let row: Option<(i64, i64, Vec<u8>)> = self
            .conn
            .query_row(
                "SELECT is_delta, base_year, content_hash FROM snapshot_shards
                 WHERE year = ?1 AND shard_id = ?2",
                params![year as i64, shard_id as i64],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(ArchiveError::Sqlite)?;
        let (is_delta_i, base_year_i, content_hash) =
            row.ok_or(ArchiveError::MissingShard { year, shard_id })?;
        let is_delta = is_delta_i != 0;
        let base_year = base_year_i as u32;

        let framed: Vec<u8> = self
            .conn
            .query_row(
                "SELECT zstd_blob FROM shard_blobs WHERE content_hash = ?1",
                params![&content_hash],
                |r| r.get(0),
            )
            .optional()
            .map_err(ArchiveError::Sqlite)?
            .ok_or(ArchiveError::MissingShard { year, shard_id })?;

        if framed.len() < FRAME_HEADER_LEN || framed[0..8] != SHARD_MAGIC {
            return Err(ArchiveError::InvalidMagic);
        }
        let found_ver = u32::from_le_bytes([framed[8], framed[9], framed[10], framed[11]]);
        if found_ver != ARCHIVE_SCHEMA_VERSION {
            return Err(ArchiveError::UnsupportedSchemaVersion {
                found: found_ver,
                expected: ARCHIVE_SCHEMA_VERSION,
            });
        }
        let mut expected_hash = [0u8; 32];
        expected_hash.copy_from_slice(&framed[12..44]);

        let raw = if is_delta {
            let base_raw = self
                .read_shard_raw_bytes(base_year, shard_id, limits)
                .map_err(|_| ArchiveError::MissingBaseShard {
                    base_year,
                    shard_id,
                })?;
            decode_shard_raw(&framed[FRAME_HEADER_LEN..], Some(&base_raw), limits)?
        } else {
            decode_shard_raw(&framed[FRAME_HEADER_LEN..], None, limits)?
        };

        let actual_hash = *blake3::hash(&raw).as_bytes();
        if actual_hash != expected_hash {
            return Err(ArchiveError::ChecksumMismatch);
        }

        Ok(raw)
    }

    pub fn read_year_shard(&self, year: u32, shard_id: u32) -> Result<ShardData, ArchiveError> {
        let raw = self.read_shard_raw_bytes(year, shard_id, ArchiveLimits::default())?;
        let mut cursor = Cursor::new(&raw);
        let sd: ShardData = bincode::deserialize_from(&mut cursor)
            .map_err(|e| ArchiveError::Codec(e.to_string()))?;
        let consumed = cursor.position() as usize;
        if consumed < raw.len() {
            return Err(ArchiveError::TrailingBytes {
                count: raw.len() - consumed,
            });
        }
        Ok(sd)
    }

    pub fn read_year_shards(
        &self,
        year: u32,
        shard_ids: Option<&[u32]>,
    ) -> Result<Vec<ShardData>, ArchiveError> {
        let ids: Vec<u32> = if let Some(filter) = shard_ids {
            filter.to_vec()
        } else {
            let mut stmt = self
                .conn
                .prepare("SELECT shard_id FROM snapshot_shards WHERE year = ?1 ORDER BY shard_id ASC")
                .map_err(ArchiveError::Sqlite)?;
            let rows = stmt
                .query_map(params![year as i64], |r| Ok(r.get::<_, i64>(0)? as u32))
                .map_err(ArchiveError::Sqlite)?;
            let mut out = Vec::new();
            for r in rows {
                out.push(r.map_err(ArchiveError::Sqlite)?);
            }
            out
        };
        let mut shards = Vec::with_capacity(ids.len());
        for sid in ids {
            shards.push(self.read_year_shard(year, sid)?);
        }
        Ok(shards)
    }

    pub fn read_year_keyframe(&self, year: u32) -> Result<DynamicWorldKeyframe, ArchiveError> {
        let header = self.read_year_header(year)?;
        let shards = self.read_year_shards(year, None)?;
        let sim = WorldSimInner::hydrate_from_header_and_shards(&header, &shards)?;
        sim.to_dynamic_keyframe()
            .map_err(|e| ArchiveError::Codec(e.to_string()))
    }

    pub fn resume_latest_sim(&self) -> Result<(WorldSimInner, u32, u64, bool), ArchiveError> {
        let years = self.read_years()?;
        let latest_year_opt = years.last().copied();

        if let Some((ckpt_tick, ckpt_year, blob)) = self.read_checkpoint()? {
            let year_floor = latest_year_opt
                .map(|y| (y as u64).saturating_mul(TICKS_PER_YEAR))
                .unwrap_or(0);
            if latest_year_opt.is_none() || ckpt_tick > year_floor {
                let sim = crate::world::decode_checkpoint_to_sim(&blob)?;
                return Ok((sim, ckpt_year, ckpt_tick, true));
            }
        }

        let latest_year = latest_year_opt.ok_or(ArchiveError::EmptyArchive)?;
        let header = self.read_year_header(latest_year)?;
        let shards = self.read_year_shards(latest_year, None)?;
        let sim = WorldSimInner::hydrate_from_header_and_shards(&header, &shards)?;
        let tick = sim.tick().get();
        Ok((sim, latest_year, tick, false))
    }

    pub fn finalize(self) -> Result<(), ArchiveError> {
        self.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;")
            .map_err(ArchiveError::Sqlite)?;
        drop(self.conn);
        Ok(())
    }
}

#[allow(clippy::large_enum_variant)]
enum WriterCmd {
    ProvBatch(Vec<(u64, ProvenanceEdge)>),
    Year {
        year: u32,
        summary: YearlySummary,
        peaks: YearlyPeakTelemetry,
        payload: ShardedYearPayload,
        edges: Vec<(u64, ProvenanceEdge)>,
    },
    Checkpoint {
        tick: u64,
        year: u32,
        blob: Vec<u8>,
    },
    Finalize,
}

pub struct AsyncArchiveWriterInner {
    tx: SyncSender<WriterCmd>,
    handle: JoinHandle<Result<(), ArchiveError>>,
}

impl AsyncArchiveWriterInner {
    pub fn spawn(mut arch: WorldArchiveInner) -> Self {
        let (tx, rx) = mpsc::sync_channel::<WriterCmd>(2);
        let handle = std::thread::spawn(move || {
            let mut first_err: Option<ArchiveError> = None;
            while let Ok(cmd) = rx.recv() {
                let res = match cmd {
                    WriterCmd::ProvBatch(edges) => arch.write_provenance_batch(&edges),
                    WriterCmd::Year {
                        year,
                        summary,
                        peaks,
                        payload,
                        edges,
                    } => arch.write_sharded_year_with_edges(year, &summary, &peaks, &payload, &edges),
                    WriterCmd::Checkpoint { tick, year, blob } => {
                        arch.write_checkpoint(tick, year, &blob)
                    }
                    WriterCmd::Finalize => break,
                };
                if let Err(e) = res
                    && first_err.is_none()
                {
                    first_err = Some(e);
                }
            }
            let fin_res = arch.finalize();
            if let Some(e) = first_err {
                return Err(e);
            }
            fin_res
        });
        Self { tx, handle }
    }

    pub fn send_prov_batch(&self, edges: Vec<(u64, ProvenanceEdge)>) -> Result<(), ArchiveError> {
        self.tx
            .send(WriterCmd::ProvBatch(edges))
            .map_err(|_| ArchiveError::WriterStopped)
    }

    pub fn send_year(
        &self,
        year: u32,
        summary: YearlySummary,
        peaks: YearlyPeakTelemetry,
        payload: ShardedYearPayload,
        edges: Vec<(u64, ProvenanceEdge)>,
    ) -> Result<(), ArchiveError> {
        self.tx
            .send(WriterCmd::Year {
                year,
                summary,
                peaks,
                payload,
                edges,
            })
            .map_err(|_| ArchiveError::WriterStopped)
    }

    pub fn send_checkpoint(&self, tick: u64, year: u32, blob: Vec<u8>) -> Result<(), ArchiveError> {
        self.tx
            .send(WriterCmd::Checkpoint { tick, year, blob })
            .map_err(|_| ArchiveError::WriterStopped)
    }

    pub fn finalize(self) -> Result<(), ArchiveError> {
        let _ = self.tx.send(WriterCmd::Finalize);
        drop(self.tx);
        match self.handle.join() {
            Ok(res) => res,
            Err(_) => Err(ArchiveError::WriterPanicked),
        }
    }
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.as_chunks::<2>().0 {
        let hi = from_hex_digit(chunk[0])?;
        let lo = from_hex_digit(chunk[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn from_hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
