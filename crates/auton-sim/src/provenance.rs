//! causal provenance ring buffer and sqlite chronicle store

use crate::{MAX_PENDING_SPILL, ProvenanceEdge, ProvenanceError};
use auton_core::Tick;
use rusqlite::{Connection, params};
use std::collections::VecDeque;
use std::path::Path;

pub struct ChronicleDbInner {
    conn: Connection,
}

impl ChronicleDbInner {
    pub fn open(path: &Path) -> Result<Self, ProvenanceError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| {
                ProvenanceError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
            })?;
        }
        let conn = Connection::open(path).map_err(ProvenanceError::Sqlite)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;
             CREATE TABLE IF NOT EXISTS provenance_edges (
                 edge_id       INTEGER PRIMARY KEY,
                 tick          INTEGER NOT NULL,
                 actor_id      INTEGER NOT NULL,
                 verb          INTEGER NOT NULL,
                 target_id     INTEGER NOT NULL,
                 cause_edge_id INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_prov_tick ON provenance_edges(tick);
             CREATE INDEX IF NOT EXISTS idx_prov_actor ON provenance_edges(actor_id);",
        )
        .map_err(ProvenanceError::Sqlite)?;
        Ok(Self { conn })
    }

    pub fn insert_batch(&mut self, batch: &[(u64, ProvenanceEdge)]) -> Result<(), ProvenanceError> {
        if batch.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction().map_err(ProvenanceError::Sqlite)?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO provenance_edges
                     (edge_id, tick, actor_id, verb, target_id, cause_edge_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(ProvenanceError::Sqlite)?;
            for &(edge_id, edge) in batch {
                stmt.execute(params![
                    edge_id as i64,
                    edge.tick as i64,
                    edge.actor_id as i64,
                    edge.verb as i64,
                    edge.target_id as i64,
                    edge.cause_edge_id as i64,
                ])
                .map_err(ProvenanceError::Sqlite)?;
            }
        }
        tx.commit().map_err(ProvenanceError::Sqlite)?;
        Ok(())
    }

    pub fn count_edges(&self) -> Result<u64, ProvenanceError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM provenance_edges", [], |row| row.get(0))
            .map_err(ProvenanceError::Sqlite)?;
        Ok(count.max(0) as u64)
    }
}

pub struct ProvenanceRingInner {
    capacity: usize,
    next_edge_id: u64,
    ring: VecDeque<(u64, ProvenanceEdge)>,
    pending_spill: Vec<(u64, ProvenanceEdge)>,
    spill_drops: u64,
    db: Option<ChronicleDbInner>,
}

impl ProvenanceRingInner {
    pub fn new(capacity: usize, db: Option<ChronicleDbInner>) -> Self {
        Self::with_start_id(capacity, db, 1)
    }

    pub fn with_start_id(capacity: usize, db: Option<ChronicleDbInner>, start_edge_id: u64) -> Self {
        let cap = capacity.max(1);
        let start = start_edge_id.max(1);
        Self {
            capacity: cap,
            next_edge_id: start,
            ring: VecDeque::with_capacity(cap.min(4096)),
            pending_spill: Vec::new(),
            spill_drops: 0,
            db,
        }
    }

    pub fn record(
        &mut self,
        tick: Tick,
        actor_id: u64,
        verb: u8,
        target_id: u64,
        cause_edge_id: u64,
    ) -> Result<u64, ProvenanceError> {
        let edge_id = self.next_edge_id;
        self.next_edge_id = self
            .next_edge_id
            .checked_add(1)
            .ok_or(ProvenanceError::EdgeIdOverflow)?;

        let edge = ProvenanceEdge {
            tick: tick.get(),
            actor_id,
            verb,
            target_id,
            cause_edge_id,
        };

        if self.ring.len() >= self.capacity
            && let Some(evicted) = self.ring.pop_front()
        {
            if self.db.is_some() {
                if self.pending_spill.len() >= MAX_PENDING_SPILL {
                    let drop_count = (MAX_PENDING_SPILL / 4).max(1).min(self.pending_spill.len());
                    self.pending_spill.drain(0..drop_count);
                    self.spill_drops = self.spill_drops.saturating_add(drop_count as u64);
                }
                self.pending_spill.push(evicted);
                if self.pending_spill.len() >= 1024 {
                    let _ = self.flush_spill();
                }
            } else {
                // dropped edge because no backing db is attached
                self.spill_drops = self.spill_drops.saturating_add(1);
            }
        }
        self.ring.push_back((edge_id, edge));
        Ok(edge_id)
    }

    pub fn flush_spill(&mut self) -> Result<(), ProvenanceError> {
        if self.pending_spill.is_empty() {
            return Ok(());
        }
        if let Some(ref mut db) = self.db {
            db.insert_batch(&self.pending_spill)?;
            self.pending_spill.clear();
        }
        Ok(())
    }

    pub fn flush_all(&mut self) -> Result<(), ProvenanceError> {
        if let Some(ref mut db) = self.db {
            if !self.pending_spill.is_empty() {
                db.insert_batch(&self.pending_spill)?;
                self.pending_spill.clear();
            }
            if !self.ring.is_empty() {
                let batch: Vec<(u64, ProvenanceEdge)> = self.ring.iter().copied().collect();
                db.insert_batch(&batch)?;
                self.ring.clear();
            }
        }
        Ok(())
    }

    pub fn drain_all(&mut self) -> Vec<(u64, ProvenanceEdge)> {
        let mut out = Vec::with_capacity(self.pending_spill.len() + self.ring.len());
        out.append(&mut self.pending_spill);
        out.extend(self.ring.drain(..));
        out.sort_by_key(|(id, _)| *id);
        out
    }

    pub fn ram_len(&self) -> usize {
        self.ring.len()
    }

    pub fn spill_drops(&self) -> u64 {
        self.spill_drops
    }
}
