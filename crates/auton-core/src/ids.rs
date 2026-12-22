//! Typed generational handles and index-ordered slot pool.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::num::NonZeroU32;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AgentMarker;
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ItemMarker;
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ChunkMarker;
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AssemblyMarker;

/// Errors produced by [`GenId`] construction and [`SlotPool`] operations or validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PoolError {
    /// Generation `0` is reserved as the `Option::None` niche.
    ZeroGeneration,
    /// Pool cannot allocate more than `u32::MAX` distinct slot indices.
    CapacityExhausted,
    /// Slot generation reached `u32::MAX` and cannot be reused without ABA aliasing.
    GenerationExhausted { index: u32 },
    /// Deserialized or internal pool state violated structural invariants.
    InvalidState(String),
}

impl fmt::Display for PoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroGeneration => f.write_str("generational handle cannot have generation 0"),
            Self::CapacityExhausted => f.write_str("slot pool capacity exhausted (u32::MAX)"),
            Self::GenerationExhausted { index } => {
                write!(f, "slot {index} exhausted generation counter")
            }
            Self::InvalidState(msg) => write!(f, "invalid slot pool state: {msg}"),
        }
    }
}

impl std::error::Error for PoolError {}

/// Typed generational handle using `NonZeroU32` so `Option<GenId<T>>` packs into 8 bytes.
#[derive(Serialize, Deserialize)]
pub struct GenId<T> {
    index: u32,
    generation: NonZeroU32,
    #[serde(skip)]
    _marker: PhantomData<fn() -> T>,
}

impl<T> fmt::Debug for GenId<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GenId({}:g{})", self.index, self.generation.get())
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
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<T> Ord for GenId<T> {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.index
            .cmp(&other.index)
            .then_with(|| self.generation.cmp(&other.generation))
    }
}

impl<T> Hash for GenId<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.index.hash(state);
        self.generation.hash(state);
    }
}

impl<T> GenId<T> {
    /// Constructs a handle from raw `(index, generation)`, rejecting `generation == 0`.
    pub fn try_new(index: u32, generation: u32) -> Result<Self, PoolError> {
        let generation = NonZeroU32::new(generation).ok_or(PoolError::ZeroGeneration)?;
        Ok(Self::from_non_zero(index, generation))
    }

    /// Constructs a handle from a non-zero generation.
    #[inline]
    pub const fn from_non_zero(index: u32, generation: NonZeroU32) -> Self {
        Self {
            index,
            generation,
            _marker: PhantomData,
        }
    }

    /// Returns the slot index.
    #[inline]
    pub const fn index(self) -> u32 {
        self.index
    }

    /// Returns the non-zero slot generation.
    #[inline]
    pub const fn generation(self) -> NonZeroU32 {
        self.generation
    }

    /// Packs `(generation << 32) | index` for hashing and RNG domain separation.
    #[inline]
    pub const fn to_u64(self) -> u64 {
        ((self.generation.get() as u64) << 32) | (self.index as u64)
    }
}

const _: () = assert!(core::mem::size_of::<Option<GenId<AgentMarker>>>() == 8);

pub type AgentId = GenId<AgentMarker>;
pub type ItemId = GenId<ItemMarker>;
pub type ChunkId = GenId<ChunkMarker>;
pub type AssemblyId = GenId<AssemblyMarker>;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

/// Index-ordered generational slot pool preserving slot stability across snapshots.
///
/// Removing a live slot whose generation is `u32::MAX` returns
/// [`PoolError::GenerationExhausted`] and leaves the slot unchanged.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlotPool<M, T> {
    slots: Vec<Slot<T>>,
    free_list: Vec<u32>,
    live_count: usize,
    #[serde(skip)]
    _marker: PhantomData<fn() -> M>,
}

impl<M, T> Default for SlotPool<M, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M, T> SlotPool<M, T> {
    /// Creates an empty pool.
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free_list: Vec::new(),
            live_count: 0,
            _marker: PhantomData,
        }
    }

    /// Creates an empty pool with preallocated slot capacity.
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            slots: Vec::with_capacity(cap),
            free_list: Vec::new(),
            live_count: 0,
            _marker: PhantomData,
        }
    }

    /// Inserts `value`, returning [`PoolError::CapacityExhausted`] if `u32::MAX` slots exist.
    pub fn insert(&mut self, value: T) -> Result<GenId<M>, PoolError> {
        if let Some(&index) = self.free_list.last() {
            let slots_len = self.slots.len();
            let slot = self.slots.get_mut(index as usize).ok_or_else(|| {
                PoolError::InvalidState(format!(
                    "free_list index {index} out of bounds (len={slots_len})"
                ))
            })?;
            if slot.value.is_some() {
                return Err(PoolError::InvalidState(format!(
                    "free_list index {index} points to live slot"
                )));
            }
            let generation = NonZeroU32::new(slot.generation).ok_or_else(|| {
                PoolError::InvalidState(format!("free slot {index} has generation 0"))
            })?;
            let next_live = self.live_count.checked_add(1).ok_or_else(|| {
                PoolError::InvalidState("live_count overflow on insert".to_string())
            })?;
            slot.value = Some(value);
            self.free_list.pop();
            self.live_count = next_live;
            return Ok(GenId::from_non_zero(index, generation));
        }

        if self.slots.len() >= u32::MAX as usize {
            return Err(PoolError::CapacityExhausted);
        }
        let index = u32::try_from(self.slots.len()).map_err(|_| PoolError::CapacityExhausted)?;
        let next_live = self.live_count.checked_add(1).ok_or_else(|| {
            PoolError::InvalidState("live_count overflow on insert".to_string())
        })?;
        let generation = NonZeroU32::MIN;
        self.slots.push(Slot {
            generation: generation.get(),
            value: Some(value),
        });
        self.live_count = next_live;
        Ok(GenId::from_non_zero(index, generation))
    }

    /// Removes the value identified by `id`, returning `Ok(None)` if stale or absent.
    ///
    /// If the live slot's generation is `u32::MAX`, returns
    /// [`PoolError::GenerationExhausted`] and leaves the slot unchanged.
    pub fn remove(&mut self, id: GenId<M>) -> Result<Option<T>, PoolError> {
        let Some(slot) = self.slots.get_mut(id.index as usize) else {
            return Ok(None);
        };
        if slot.generation != id.generation.get() || slot.value.is_none() {
            return Ok(None);
        }
        if slot.generation == u32::MAX {
            return Err(PoolError::GenerationExhausted { index: id.index });
        }
        let next_live = self.live_count.checked_sub(1).ok_or_else(|| {
            PoolError::InvalidState("live_count underflow on remove".to_string())
        })?;
        let val = slot.value.take();
        slot.generation += 1;
        self.free_list.push(id.index);
        self.live_count = next_live;
        Ok(val)
    }

    /// Returns a shared reference to the live value for `id`, or `None` if stale/absent.
    pub fn get(&self, id: GenId<M>) -> Option<&T> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation == id.generation.get() {
            slot.value.as_ref()
        } else {
            None
        }
    }

    /// Returns a mutable reference to the live value for `id`, or `None` if stale/absent.
    pub fn get_mut(&mut self, id: GenId<M>) -> Option<&mut T> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation == id.generation.get() {
            slot.value.as_mut()
        } else {
            None
        }
    }

    /// Returns `true` if `id` refers to a currently live slot.
    pub fn contains(&self, id: GenId<M>) -> bool {
        self.get(id).is_some()
    }

    /// Returns the number of live entries.
    pub fn len(&self) -> usize {
        self.live_count
    }

    /// Returns `true` if there are no live entries.
    pub fn is_empty(&self) -> bool {
        self.live_count == 0
    }

    /// Validates structural invariants (e.g., after deserialization from a snapshot).
    pub fn validate(&self) -> Result<(), PoolError> {
        if self.slots.len() > u32::MAX as usize {
            return Err(PoolError::InvalidState(format!(
                "slots length {} exceeds u32::MAX",
                self.slots.len()
            )));
        }
        let mut actual_live = 0usize;
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.generation == 0 {
                return Err(PoolError::InvalidState(format!(
                    "slot {i} has zero generation"
                )));
            }
            if slot.value.is_some() {
                actual_live += 1;
            }
        }
        if actual_live != self.live_count {
            return Err(PoolError::InvalidState(format!(
                "live_count mismatch: stored {}, actual {}",
                self.live_count, actual_live
            )));
        }
        let mut seen_free = vec![false; self.slots.len()];
        for &idx in &self.free_list {
            let i = idx as usize;
            if i >= self.slots.len() {
                return Err(PoolError::InvalidState(format!(
                    "free_list index {idx} out of bounds (len={})",
                    self.slots.len()
                )));
            }
            if seen_free[i] {
                return Err(PoolError::InvalidState(format!(
                    "duplicate free_list index {idx}"
                )));
            }
            if self.slots[i].value.is_some() {
                return Err(PoolError::InvalidState(format!(
                    "free_list index {idx} refers to live slot"
                )));
            }
            seen_free[i] = true;
        }
        if self.free_list.len().saturating_add(self.live_count) != self.slots.len() {
            return Err(PoolError::InvalidState(format!(
                "vacant slots not accounted for: len={}, live={}, free={}",
                self.slots.len(),
                self.live_count,
                self.free_list.len()
            )));
        }
        Ok(())
    }

    /// Iterates over live `(id, &value)` pairs in strictly ascending slot-index order.
    pub fn iter(&self) -> Iter<'_, M, T> {
        Iter {
            inner: self.slots.iter().enumerate(),
            _marker: PhantomData,
        }
    }

    /// Iterates over live `(id, &mut value)` pairs in strictly ascending slot-index order.
    pub fn iter_mut(&mut self) -> IterMut<'_, M, T> {
        IterMut {
            inner: self.slots.iter_mut().enumerate(),
            _marker: PhantomData,
        }
    }
}

/// Shared iterator over live entries of a [`SlotPool`] in ascending slot-index order.
pub struct Iter<'a, M, T> {
    inner: core::iter::Enumerate<core::slice::Iter<'a, Slot<T>>>,
    _marker: PhantomData<fn() -> M>,
}

impl<'a, M, T> Iterator for Iter<'a, M, T> {
    type Item = (GenId<M>, &'a T);

    fn next(&mut self) -> Option<Self::Item> {
        for (idx, slot) in self.inner.by_ref() {
            if let (Some(value), Some(generation)) =
                (slot.value.as_ref(), NonZeroU32::new(slot.generation))
                && let Ok(index) = u32::try_from(idx)
            {
                return Some((GenId::from_non_zero(index, generation), value));
            }
        }
        None
    }
}

/// Mutable iterator over live entries of a [`SlotPool`] in ascending slot-index order.
pub struct IterMut<'a, M, T> {
    inner: core::iter::Enumerate<core::slice::IterMut<'a, Slot<T>>>,
    _marker: PhantomData<fn() -> M>,
}

impl<'a, M, T> Iterator for IterMut<'a, M, T> {
    type Item = (GenId<M>, &'a mut T);

    fn next(&mut self) -> Option<Self::Item> {
        for (idx, slot) in self.inner.by_ref() {
            if let (Some(value), Some(generation)) =
                (slot.value.as_mut(), NonZeroU32::new(slot.generation))
                && let Ok(index) = u32::try_from(idx)
            {
                return Some((GenId::from_non_zero(index, generation), value));
            }
        }
        None
    }
}
