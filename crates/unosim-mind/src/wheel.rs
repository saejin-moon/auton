//! Deterministic hierarchical timing wheel skipping idle sleep/craft agents
//! with exact target-tick tagging (zero horizon wrap-around aliasing!).

use serde::{Deserialize, Serialize};
use unosim_core::AgentId;

/// Ring-buffered timing wheel indexed by `target_tick % horizon`, storing exact
/// `(target_tick, AgentId)` pairs so schedules `>= horizon` ticks ahead never fire early.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimingWheel {
    buckets: Vec<Vec<(u64, AgentId)>>,
}

impl TimingWheel {
    pub fn new(horizon_ticks: usize) -> Self {
        Self {
            buckets: vec![Vec::new(); horizon_ticks.max(1)],
        }
    }

    pub fn schedule(&mut self, target_tick: u64, id: AgentId) {
        let idx = (target_tick as usize) % self.buckets.len();
        self.buckets[idx].push((target_tick, id));
    }

    /// Drain due agents at exact `tick` in deterministic sorted order.
    pub fn drain_tick(&mut self, tick: u64) -> Vec<AgentId> {
        let mut out = Vec::new();
        self.drain_tick_into(tick, &mut out);
        out
    }

    /// Zero-allocation drain into a caller-owned scratch buffer (retains future-horizon items safely).
    pub fn drain_tick_into(&mut self, tick: u64, out: &mut Vec<AgentId>) {
        out.clear();
        let idx = (tick as usize) % self.buckets.len();
        let bucket = &mut self.buckets[idx];
        let mut i = 0;
        while i < bucket.len() {
            let (t, id) = bucket[i];
            if t <= tick {
                out.push(id);
                bucket.swap_remove(i);
            } else {
                i += 1;
            }
        }
        out.sort_unstable();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_wheel_never_wraps_far_future_events_early() {
        let mut w = TimingWheel::new(16);
        let a = AgentId::new(1, 1);
        let b = AgentId::new(2, 1);
        w.schedule(5, a);
        w.schedule(21, b); // 21 % 16 == 5, MUST NOT fire at tick 5!
        assert_eq!(w.drain_tick(5), vec![a]);
        assert_eq!(w.drain_tick(21), vec![b]);
    }
}
