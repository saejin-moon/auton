//! Typed generational IDs and deterministic SoA-friendly backing pools.

use serde::{Deserialize, Serialize};
use std::marker::PhantomData;

/// Marker type for organism agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AgentMarker;
/// Marker type for physical matter stacks / composite items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ItemMarker;
/// Marker type for $32 \times 32$ spatial chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ChunkMarker;
/// Marker type for sparse multi-node `StructuralAssembly` physical contraptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AssemblyMarker;

/// Typed generational identifier (`index` + `generation`) preventing ABA stale-handle bugs.
#[derive(Serialize, Deserialize)]
pub struct GenId<T> {
    pub index: u32,
    pub generation: u32,
    #[serde(skip)]
    _marker: PhantomData<fn() -> T>,
}

impl<T> std::fmt::Debug for GenId<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GenId({}:g{})", self.index, self.generation)
    }
}

impl<T> Clone for GenId<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for GenId<T> {}

impl<T> PartialEq for GenId<T> {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.generation == other.generation
    }
}

impl<T> Eq for GenId<T> {}

impl<T> PartialOrd for GenId<T> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<T> Ord for GenId<T> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.index
            .cmp(&other.index)
            .then_with(|| self.generation.cmp(&other.generation))
    }
}

impl<T> std::hash::Hash for GenId<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.index.hash(state);
        self.generation.hash(state);
    }
}

impl<T> GenId<T> {
    /// Construct a generational handle.
    #[inline]
    pub const fn new(index: u32, generation: u32) -> Self {
        Self {
            index,
            generation,
            _marker: PhantomData,
        }
    }

    /// Pack into a `u64` (`generation << 32 | index`) for deterministic hashing/PRNG domains.
    #[inline]
    pub const fn as_u64(self) -> u64 {
        ((self.generation as u64) << 32) | (self.index as u64)
    }
}

pub type AgentId = GenId<AgentMarker>;
pub type ItemId = GenId<ItemMarker>;
pub type ChunkId = GenId<ChunkMarker>;
pub type AssemblyId = GenId<AssemblyMarker>;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

/// Deterministic generational pool replacing generic ECS archetypes.
/// Preserves stable slot ordering across snapshots and parallel traversals.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoaPool<M, T> {
    slots: Vec<Slot<T>>,
    free_list: Vec<u32>,
    live_count: usize,
    #[serde(skip)]
    _marker: PhantomData<fn() -> M>,
}

impl<M, T> Default for SoaPool<M, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M, T> SoaPool<M, T> {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free_list: Vec::new(),
            live_count: 0,
            _marker: PhantomData,
        }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            slots: Vec::with_capacity(cap),
            free_list: Vec::new(),
            live_count: 0,
            _marker: PhantomData,
        }
    }

    pub fn insert(&mut self, value: T) -> GenId<M> {
        self.live_count += 1;
        if let Some(idx) = self.free_list.pop() {
            let slot = &mut self.slots[idx as usize];
            slot.value = Some(value);
            GenId::new(idx, slot.generation)
        } else {
            let idx = self.slots.len() as u32;
            self.slots.push(Slot {
                generation: 1,
                value: Some(value),
            });
            GenId::new(idx, 1)
        }
    }

    pub fn remove(&mut self, id: GenId<M>) -> Option<T> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation || slot.value.is_none() {
            return None;
        }
        let val = slot.value.take();
        slot.generation = slot.generation.wrapping_add(1).max(1);
        self.free_list.push(id.index);
        self.live_count -= 1;
        val
    }

    #[inline]
    pub fn get(&self, id: GenId<M>) -> Option<&T> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation == id.generation {
            slot.value.as_ref()
        } else {
            None
        }
    }

    #[inline]
    pub fn get_mut(&mut self, id: GenId<M>) -> Option<&mut T> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation == id.generation {
            slot.value.as_mut()
        } else {
            None
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.live_count
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.live_count == 0
    }

    /// Deterministic index-ordered iteration over live `(GenId<M>, &T)`.
    pub fn iter(&self) -> impl Iterator<Item = (GenId<M>, &T)> {
        self.slots.iter().enumerate().filter_map(|(i, s)| {
            s.value
                .as_ref()
                .map(|v| (GenId::new(i as u32, s.generation), v))
        })
    }

    /// Deterministic index-ordered mutable iteration over live `(GenId<M>, &mut T)`.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (GenId<M>, &mut T)> {
        self.slots.iter_mut().enumerate().filter_map(|(i, s)| {
            let gen_id = GenId::new(i as u32, s.generation);
            s.value.as_mut().map(|v| (gen_id, v))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generational_reuse_rejects_stale_id() {
        let mut pool: SoaPool<AgentMarker, u32> = SoaPool::new();
        let id1 = pool.insert(10);
        assert_eq!(pool.remove(id1), Some(10));
        let id2 = pool.insert(20);
        assert_eq!(id1.index, id2.index);
        assert_ne!(id1.generation, id2.generation);
        assert_eq!(pool.get(id1), None);
        assert_eq!(pool.get(id2), Some(&20));
    }
}
