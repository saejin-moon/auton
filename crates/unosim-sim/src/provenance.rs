//! Bounded in-RAM causal ring buffer + direct bundled SQLite (`rusqlite`) cold spill.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::Path;
use unosim_core::Tick;

/// Hard upper bound on buffered spill records so persistent SQLite errors never leak RAM.
const MAX_PENDING_SPILL: usize = 65_536;

/// One causal provenance edge recorded by the simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceEdge {
    pub tick: u64,
    pub actor_id: u64,
    pub verb: u8,
    pub target_id: u64,
    pub cause_edge_id: u64,
}

/// Optional bundled SQLite cold chronicle archive (`--no-chronicle-db` skips creation).
pub struct ChronicleDb {
    conn: Connection,
}

impl ChronicleDb {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS provenance_edges (
                 edge_id INTEGER PRIMARY KEY,
                 tick INTEGER NOT NULL,
                 actor_id INTEGER NOT NULL,
                 verb INTEGER NOT NULL,
                 target_id INTEGER NOT NULL,
                 cause_edge_id INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_prov_tick ON provenance_edges(tick);
             CREATE INDEX IF NOT EXISTS idx_prov_actor ON provenance_edges(actor_id);",
        )?;
        Ok(Self { conn })
    }

    pub fn insert_batch(&mut self, batch: &[(u64, ProvenanceEdge)]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO provenance_edges (edge_id, tick, actor_id, verb, target_id, cause_edge_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (id, e) in batch {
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

    pub fn count_edges(&self) -> rusqlite::Result<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM provenance_edges", [], |r| r.get(0))
    }
}

/// Bounded in-RAM causal ring buffer spilling oldest edges to `ChronicleDb` when enabled.
pub struct ProvenanceRing {
    capacity: usize,
    next_edge_id: u64,
    ring: VecDeque<(u64, ProvenanceEdge)>,
    pending_spill: Vec<(u64, ProvenanceEdge)>,
    db: Option<ChronicleDb>,
    spill_drops: u64,
}

impl ProvenanceRing {
    pub fn new(capacity: usize, db: Option<ChronicleDb>) -> Self {
        Self {
            capacity: capacity.max(1),
            next_edge_id: 1,
            ring: VecDeque::with_capacity(capacity.min(4096)),
            pending_spill: Vec::new(),
            db,
            spill_drops: 0,
        }
    }

    pub fn record(&mut self, tick: Tick, actor_id: u64, verb: u8, target_id: u64, cause_edge_id: u64) -> u64 {
        let id = self.next_edge_id;
        self.next_edge_id += 1;
        let edge = ProvenanceEdge {
            tick: tick.0,
            actor_id,
            verb,
            target_id,
            cause_edge_id,
        };
        if self.ring.len() >= self.capacity {
            if let Some(evicted) = self.ring.pop_front() {
                if self.db.is_some() {
                    if self.pending_spill.len() >= MAX_PENDING_SPILL {
                        // Drop oldest pending spill chunk if disk is persistently failing (bounded RAM!)
                        let drop_n = MAX_PENDING_SPILL / 4;
                        self.pending_spill.drain(..drop_n);
                        self.spill_drops += drop_n as u64;
                    }
                    self.pending_spill.push(evicted);
                }
            }
        }
        self.ring.push_back((id, edge));
        if self.pending_spill.len() >= 1024 && self.flush_spill().is_err() {
            // Bounded retry: retain within MAX_PENDING_SPILL without unbounded RAM growth
            if self.pending_spill.len() > MAX_PENDING_SPILL / 2 {
                let trim = self.pending_spill.len() - MAX_PENDING_SPILL / 2;
                self.pending_spill.drain(..trim);
                self.spill_drops += trim as u64;
            }
        }
        id
    }

    pub fn flush_spill(&mut self) -> rusqlite::Result<()> {
        if let Some(db) = self.db.as_mut() {
            if !self.pending_spill.is_empty() {
                db.insert_batch(&self.pending_spill)?;
                self.pending_spill.clear();
            }
        } else {
            self.pending_spill.clear();
        }
        Ok(())
    }

    /// Flush both `pending_spill` and the in-RAM `ring` into `ChronicleDb` so small runs
    /// preserve 100% of birth & assembly provenance edges on disk.
    pub fn flush_all(&mut self) -> rusqlite::Result<()> {
        let mut all = self.drain_all();
        if let Some(db) = self.db.as_mut() {
            if !all.is_empty() {
                db.insert_batch(&all)?;
                all.clear();
            }
        }
        Ok(())
    }

    /// Drain all buffered edges (both `pending_spill` and `ring`) in canonical order for direct
    /// archival into `WorldArchive`.
    pub fn drain_all(&mut self) -> Vec<(u64, ProvenanceEdge)> {
        let mut out = Vec::with_capacity(self.pending_spill.len() + self.ring.len());
        out.append(&mut self.pending_spill);
        while let Some(item) = self.ring.pop_front() {
            out.push(item);
        }
        out
    }

    #[inline]
    pub fn ram_len(&self) -> usize {
        self.ring.len()
    }

    #[inline]
    pub fn spill_drops(&self) -> u64 {
        self.spill_drops
    }
}

impl Drop for ProvenanceRing {
    fn drop(&mut self) {
        let _ = self.flush_spill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_spills_overflow_to_sqlite_chronicle() {
        let path = std::env::temp_dir().join(format!("unosim_prov_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let db = ChronicleDb::open(&path).expect("open sqlite");
            let mut ring = ProvenanceRing::new(4, Some(db));
            for i in 0..10u64 {
                ring.record(Tick(i), 100 + i, 1, 200, 0);
            }
            assert_eq!(ring.ram_len(), 4);
            // Drop flushes remaining pending_spill cleanly
        }
        let db_check = ChronicleDb::open(&path).expect("reopen");
        assert_eq!(db_check.count_edges().expect("count"), 6);
        let _ = std::fs::remove_file(&path);
    }
}
