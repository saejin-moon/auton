use crate::{AgentId, WheelError};
use serde::{Deserialize, Serialize};

/// tagged timing wheel storing full target tick so far-future schedules never fire early
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimingWheel {
    buckets: Vec<Vec<(u64, AgentId)>>,
}

impl TimingWheel {
    pub fn new(horizon_ticks: usize) -> Result<Self, WheelError> {
        if horizon_ticks == 0 {
            return Err(WheelError::ZeroHorizon);
        }
        Ok(Self {
            buckets: vec![Vec::new(); horizon_ticks],
        })
    }
    pub fn validate(&self) -> Result<(), WheelError> {
        if self.buckets.is_empty() {
            return Err(WheelError::EmptyBuckets);
        }
        Ok(())
    }
    pub fn schedule(&mut self, target_tick: u64, id: AgentId) -> Result<(), WheelError> {
        self.validate()?;
        let idx = (target_tick as usize) % self.buckets.len();
        self.buckets[idx].push((target_tick, id));
        Ok(())
    }
    pub fn drain_tick(&mut self, tick: u64) -> Result<Vec<AgentId>, WheelError> {
        let mut out = Vec::new();
        self.drain_tick_into(tick, &mut out)?;
        Ok(out)
    }
    pub fn drain_tick_into(
        &mut self,
        tick: u64,
        out: &mut Vec<AgentId>,
    ) -> Result<(), WheelError> {
        self.validate()?;
        let idx = (tick as usize) % self.buckets.len();
        let bucket = &mut self.buckets[idx];
        let start_len = out.len();
        let mut keep = Vec::new();
        for (t, id) in bucket.drain(..) {
            if t == tick {
                out.push(id);
            } else {
                keep.push((t, id));
            }
        }
        *bucket = keep;
        let new_len = {
            let suffix = &mut out[start_len..];
            suffix.sort();
            let mut w = 0;
            for r in 0..suffix.len() {
                if w == 0 || suffix[r] != suffix[w - 1] {
                    suffix[w] = suffix[r];
                    w += 1;
                }
            }
            start_len + w
        };
        out.truncate(new_len);
        Ok(())
    }
}

/// compact 8-byte-entry chunk-local wheel (`(target_tick_lo, slot)`)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalWheel {
    buckets: Vec<Vec<(u32, u32)>>,
}

impl LocalWheel {
    pub fn new(horizon_ticks: usize) -> Result<Self, WheelError> {
        if horizon_ticks == 0 {
            return Err(WheelError::ZeroHorizon);
        }
        Ok(Self {
            buckets: vec![Vec::new(); horizon_ticks],
        })
    }
    pub fn validate(&self) -> Result<(), WheelError> {
        if self.buckets.is_empty() {
            return Err(WheelError::EmptyBuckets);
        }
        Ok(())
    }
    pub fn schedule(&mut self, target_tick: u32, slot: u32) -> Result<(), WheelError> {
        self.validate()?;
        let idx = (target_tick as usize) % self.buckets.len();
        self.buckets[idx].push((target_tick, slot));
        Ok(())
    }
    pub fn drain_tick_into(
        &mut self,
        tick: u32,
        out: &mut Vec<u32>,
    ) -> Result<(), WheelError> {
        self.validate()?;
        let idx = (tick as usize) % self.buckets.len();
        let bucket = &mut self.buckets[idx];
        let start_len = out.len();
        let mut keep = Vec::new();
        for (t, slot) in bucket.drain(..) {
            if t == tick {
                out.push(slot);
            } else {
                keep.push((t, slot));
            }
        }
        *bucket = keep;
        let new_len = {
            let suffix = &mut out[start_len..];
            suffix.sort();
            let mut w = 0;
            for r in 0..suffix.len() {
                if w == 0 || suffix[r] != suffix[w - 1] {
                    suffix[w] = suffix[r];
                    w += 1;
                }
            }
            start_len + w
        };
        out.truncate(new_len);
        Ok(())
    }
}
