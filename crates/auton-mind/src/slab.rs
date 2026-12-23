use crate::SlabError;
use crate::arena::AgentHandles;
use crate::belief::{EPISODE_CAPACITY, Episode};
use crate::empowerment::{FORWARD_MODEL_CAPACITY, ForwardTransition, rehash_forward_slice};
use crate::grammar::{ExprNode, GRAMMAR_CAPACITY, LEXICON_CAPACITY, LexiconEntry};
use crate::options::{OPTION_CAPACITY, TypedOption};
use crate::social::{TOM_CAPACITY, TomModel};
use serde::{Deserialize, Serialize};

/// 4-byte slab handle (bits[30..32] = tier 0..=3, bits[0..30] = slot, u32::MAX = null)
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SlabHandle(u32);

const _: () = assert!(core::mem::size_of::<SlabHandle>() == 4);

impl Default for SlabHandle {
    fn default() -> Self {
        Self::NULL
    }
}

impl SlabHandle {
    pub const NULL: Self = Self(u32::MAX);
    pub const MAX_TIER: u8 = 3;
    pub const MAX_INDEX: u32 = 0x3FFF_FFFF;

    pub fn try_new(tier: u8, idx: u32) -> Result<Self, SlabError> {
        if tier > Self::MAX_TIER {
            return Err(SlabError::InvalidTier { tier });
        }
        if idx > Self::MAX_INDEX {
            return Err(SlabError::IndexOverflow {
                index: idx as usize,
            });
        }
        if tier == Self::MAX_TIER && idx == Self::MAX_INDEX {
            return Err(SlabError::ReservedNullHandle);
        }
        Ok(Self(((tier as u32) << 30) | idx))
    }
    pub const fn is_null(self) -> bool {
        self.0 == u32::MAX
    }
    pub const fn tier(self) -> Option<u8> {
        if self.is_null() {
            None
        } else {
            Some(((self.0 >> 30) & 0x03) as u8)
        }
    }
    pub const fn index(self) -> Option<usize> {
        if self.is_null() {
            None
        } else {
            Some((self.0 & 0x3FFF_FFFF) as usize)
        }
    }
}

/// 4-tier contiguous slab pool with checked alloc and free-list validation
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: Deserialize<'de>"))]
pub struct TierPool<
    T: Copy + Default,
    const N0: usize,
    const N1: usize,
    const N2: usize,
    const N3: usize,
> {
    #[serde(with = "tier_serde")]
    b0: Vec<Box<[T; N0]>>,
    #[serde(with = "tier_serde")]
    b1: Vec<Box<[T; N1]>>,
    #[serde(with = "tier_serde")]
    b2: Vec<Box<[T; N2]>>,
    #[serde(with = "tier_serde")]
    b3: Vec<Box<[T; N3]>>,
    live0: Vec<bool>,
    live1: Vec<bool>,
    live2: Vec<bool>,
    live3: Vec<bool>,
    free0: Vec<u32>,
    free1: Vec<u32>,
    free2: Vec<u32>,
    free3: Vec<u32>,
}

mod tier_serde {
    use core::marker::PhantomData;
    use serde::de::{DeserializeSeed, Error as _, SeqAccess, Visitor};
    use serde::ser::SerializeSeq;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::fmt;

    struct SliceRef<'a, T>(&'a [T]);

    impl<T: Serialize> Serialize for SliceRef<'_, T> {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            let mut seq = s.serialize_seq(Some(self.0.len()))?;
            for item in self.0 {
                seq.serialize_element(item)?;
            }
            seq.end()
        }
    }

    pub fn serialize<T: Serialize, const N: usize, S: Serializer>(
        v: &[Box<[T; N]>],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(v.len()))?;
        for item in v {
            seq.serialize_element(&SliceRef(&item[..]))?;
        }
        seq.end()
    }

    struct BoxArraySeed<T, const N: usize>(PhantomData<T>);

    impl<'de, T: Deserialize<'de> + Default + Copy, const N: usize> DeserializeSeed<'de>
        for BoxArraySeed<T, N>
    {
        type Value = Box<[T; N]>;

        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            struct BoxArrayVisitor<T, const N: usize>(PhantomData<T>);

            impl<'de, T: Deserialize<'de> + Default + Copy, const N: usize> Visitor<'de>
                for BoxArrayVisitor<T, N>
            {
                type Value = Box<[T; N]>;

                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    write!(f, "a sequence of {N} elements")
                }

                fn visit_seq<A: SeqAccess<'de>>(
                    self,
                    mut seq: A,
                ) -> Result<Self::Value, A::Error> {
                    let mut v = Vec::with_capacity(N);
                    for _ in 0..N {
                        let elem = seq
                            .next_element()?
                            .ok_or_else(|| A::Error::custom("slab block too short"))?;
                        v.push(elem);
                    }
                    let boxed: Box<[T]> = v.into_boxed_slice();
                    boxed
                        .try_into()
                        .map_err(|_| A::Error::custom("slab block length mismatch"))
                }
            }

            d.deserialize_seq(BoxArrayVisitor::<T, N>(PhantomData))
        }
    }

    pub fn deserialize<
        'de,
        T: Deserialize<'de> + Default + Copy,
        const N: usize,
        D: Deserializer<'de>,
    >(
        d: D,
    ) -> Result<Vec<Box<[T; N]>>, D::Error> {
        struct OuterVisitor<T, const N: usize>(PhantomData<T>);

        impl<'de, T: Deserialize<'de> + Default + Copy, const N: usize> Visitor<'de>
            for OuterVisitor<T, N>
        {
            type Value = Vec<Box<[T; N]>>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a sequence of slab blocks")
            }

            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(block) = seq.next_element_seed(BoxArraySeed::<T, N>(PhantomData))?
                {
                    out.push(block);
                }
                Ok(out)
            }
        }

        d.deserialize_seq(OuterVisitor::<T, N>(PhantomData))
    }
}

impl<T: Copy + Default, const N0: usize, const N1: usize, const N2: usize, const N3: usize>
    Default for TierPool<T, N0, N1, N2, N3>
{
    fn default() -> Self {
        Self {
            b0: Vec::new(),
            b1: Vec::new(),
            b2: Vec::new(),
            b3: Vec::new(),
            live0: Vec::new(),
            live1: Vec::new(),
            live2: Vec::new(),
            live3: Vec::new(),
            free0: Vec::new(),
            free1: Vec::new(),
            free2: Vec::new(),
            free3: Vec::new(),
        }
    }
}

fn alloc_tier<T: Copy + Default, const N: usize>(
    tier: u8,
    buckets: &mut Vec<Box<[T; N]>>,
    live: &mut Vec<bool>,
    free: &mut Vec<u32>,
) -> Result<SlabHandle, SlabError> {
    if let Some(idx) = free.pop() {
        let i = idx as usize;
        let Some(is_live) = live.get_mut(i) else {
            return Err(SlabError::CorruptFreeList { tier, index: i });
        };
        if *is_live || i >= buckets.len() {
            return Err(SlabError::CorruptFreeList { tier, index: i });
        }
        buckets[i].fill(T::default());
        *is_live = true;
        return SlabHandle::try_new(tier, idx);
    }
    let idx = buckets.len();
    if idx > SlabHandle::MAX_INDEX as usize {
        return Err(SlabError::IndexOverflow { index: idx });
    }
    let h = SlabHandle::try_new(tier, idx as u32)?;
    let boxed: Box<[T]> = vec![T::default(); N].into_boxed_slice();
    let arr: Box<[T; N]> = boxed
        .try_into()
        .map_err(|_| SlabError::IndexOverflow { index: idx })?;
    buckets.push(arr);
    live.push(true);
    Ok(h)
}

fn free_tier<T: Copy + Default, const N: usize>(
    tier: u8,
    idx: usize,
    buckets: &[Box<[T; N]>],
    live: &mut [bool],
    free: &mut Vec<u32>,
) -> Result<(), SlabError> {
    if idx >= live.len() || idx >= buckets.len() {
        return Err(SlabError::InvalidHandle { tier, index: idx });
    }
    if !live[idx] {
        return Err(SlabError::AlreadyFree { tier, index: idx });
    }
    live[idx] = false;
    free.push(idx as u32);
    Ok(())
}

fn slice_tier<'a, T: Copy + Default, const N: usize>(
    tier: u8,
    idx: usize,
    buckets: &'a [Box<[T; N]>],
    live: &[bool],
) -> Result<&'a [T], SlabError> {
    if idx >= buckets.len() || idx >= live.len() {
        return Err(SlabError::InvalidHandle { tier, index: idx });
    }
    if !live[idx] {
        return Err(SlabError::StaleHandle { tier, index: idx });
    }
    Ok(&buckets[idx][..])
}

fn slice_mut_tier<'a, T: Copy + Default, const N: usize>(
    tier: u8,
    idx: usize,
    buckets: &'a mut [Box<[T; N]>],
    live: &[bool],
) -> Result<&'a mut [T], SlabError> {
    if idx >= buckets.len() || idx >= live.len() {
        return Err(SlabError::InvalidHandle { tier, index: idx });
    }
    if !live[idx] {
        return Err(SlabError::StaleHandle { tier, index: idx });
    }
    Ok(&mut buckets[idx][..])
}

fn validate_tier<T: Copy + Default, const N: usize>(
    tier: u8,
    buckets: &[Box<[T; N]>],
    live: &[bool],
    free: &[u32],
) -> Result<(), SlabError> {
    if buckets.len() != live.len() {
        return Err(SlabError::CorruptFreeList {
            tier,
            index: buckets.len(),
        });
    }
    let mut seen_free = vec![false; live.len()];
    for &idx in free {
        let i = idx as usize;
        if i >= live.len() || live[i] || seen_free[i] {
            return Err(SlabError::CorruptFreeList { tier, index: i });
        }
        seen_free[i] = true;
    }
    let dead_count = live.iter().filter(|&&v| !v).count();
    if dead_count != free.len() {
        return Err(SlabError::CorruptFreeList {
            tier,
            index: dead_count,
        });
    }
    Ok(())
}

impl<T: Copy + Default, const N0: usize, const N1: usize, const N2: usize, const N3: usize>
    TierPool<T, N0, N1, N2, N3>
{
    pub fn alloc(&mut self, tier: u8) -> Result<SlabHandle, SlabError> {
        match tier {
            0 => alloc_tier(0, &mut self.b0, &mut self.live0, &mut self.free0),
            1 => alloc_tier(1, &mut self.b1, &mut self.live1, &mut self.free1),
            2 => alloc_tier(2, &mut self.b2, &mut self.live2, &mut self.free2),
            3 => alloc_tier(3, &mut self.b3, &mut self.live3, &mut self.free3),
            _ => Err(SlabError::InvalidTier { tier }),
        }
    }
    pub fn free(&mut self, h: SlabHandle) -> Result<(), SlabError> {
        if h.is_null() {
            return Ok(());
        }
        let (Some(tier), Some(idx)) = (h.tier(), h.index()) else {
            return Err(SlabError::ReservedNullHandle);
        };
        match tier {
            0 => free_tier(0, idx, &self.b0, &mut self.live0, &mut self.free0),
            1 => free_tier(1, idx, &self.b1, &mut self.live1, &mut self.free1),
            2 => free_tier(2, idx, &self.b2, &mut self.live2, &mut self.free2),
            3 => free_tier(3, idx, &self.b3, &mut self.live3, &mut self.free3),
            _ => Err(SlabError::InvalidTier { tier }),
        }
    }
    pub fn slice(&self, h: SlabHandle) -> Result<&[T], SlabError> {
        let (Some(tier), Some(idx)) = (h.tier(), h.index()) else {
            return Err(SlabError::ReservedNullHandle);
        };
        match tier {
            0 => slice_tier(0, idx, &self.b0, &self.live0),
            1 => slice_tier(1, idx, &self.b1, &self.live1),
            2 => slice_tier(2, idx, &self.b2, &self.live2),
            3 => slice_tier(3, idx, &self.b3, &self.live3),
            _ => Err(SlabError::InvalidTier { tier }),
        }
    }
    pub fn slice_mut(&mut self, h: SlabHandle) -> Result<&mut [T], SlabError> {
        let (Some(tier), Some(idx)) = (h.tier(), h.index()) else {
            return Err(SlabError::ReservedNullHandle);
        };
        match tier {
            0 => slice_mut_tier(0, idx, &mut self.b0, &self.live0),
            1 => slice_mut_tier(1, idx, &mut self.b1, &self.live1),
            2 => slice_mut_tier(2, idx, &mut self.b2, &self.live2),
            3 => slice_mut_tier(3, idx, &mut self.b3, &self.live3),
            _ => Err(SlabError::InvalidTier { tier }),
        }
    }
    pub fn promote(&mut self, h: SlabHandle) -> Result<SlabHandle, SlabError> {
        if h.is_null() {
            return self.alloc(0);
        }
        let tier = h.tier().ok_or(SlabError::ReservedNullHandle)?;
        // verify handle is live before allocating
        let src_len = self.slice(h)?.len();
        if tier >= SlabHandle::MAX_TIER {
            return Ok(h);
        }
        let new_h = self.alloc(tier + 1)?;
        let src_copy: Vec<T> = self.slice(h)?.to_vec();
        let dst = self.slice_mut(new_h)?;
        let copy_len = src_len.min(dst.len());
        dst[..copy_len].copy_from_slice(&src_copy[..copy_len]);
        self.free(h)?;
        Ok(new_h)
    }
    pub fn demote_keep_tail(&mut self, h: SlabHandle) -> Result<SlabHandle, SlabError> {
        if h.is_null() {
            return Ok(SlabHandle::NULL);
        }
        let tier = h.tier().ok_or(SlabError::ReservedNullHandle)?;
        let src_copy: Vec<T> = self.slice(h)?.to_vec();
        if tier == 0 {
            return Ok(h);
        }
        let new_h = self.alloc(tier - 1)?;
        let dst = self.slice_mut(new_h)?;
        let dst_len = dst.len();
        if src_copy.len() >= dst_len {
            let start = src_copy.len() - dst_len;
            dst.copy_from_slice(&src_copy[start..]);
        } else {
            dst[..src_copy.len()].copy_from_slice(&src_copy);
        }
        self.free(h)?;
        Ok(new_h)
    }
    pub fn import_slice(&mut self, items: &[T]) -> Result<SlabHandle, SlabError> {
        let tier = if items.len() <= N0 {
            0
        } else if items.len() <= N1 {
            1
        } else if items.len() <= N2 {
            2
        } else if items.len() <= N3 {
            3
        } else {
            return Err(SlabError::SliceTooLarge {
                len: items.len(),
                max: N3,
            });
        };
        let h = self.alloc(tier)?;
        let dst = self.slice_mut(h)?;
        dst[..items.len()].copy_from_slice(items);
        Ok(h)
    }
    pub fn validate(&self) -> Result<(), SlabError> {
        validate_tier(0, &self.b0, &self.live0, &self.free0)?;
        validate_tier(1, &self.b1, &self.live1, &self.free1)?;
        validate_tier(2, &self.b2, &self.live2, &self.free2)?;
        validate_tier(3, &self.b3, &self.live3, &self.free3)?;
        Ok(())
    }
}

/// per-chunk slab storage for all six cold-mind tables
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MindSlab {
    pub episodes: TierPool<Episode, 16, 64, 256, EPISODE_CAPACITY>,
    pub forward: TierPool<ForwardTransition, 16, 64, 256, FORWARD_MODEL_CAPACITY>,
    pub options: TierPool<TypedOption, 8, 24, 48, OPTION_CAPACITY>,
    pub grammar: TierPool<ExprNode, 16, 64, 128, GRAMMAR_CAPACITY>,
    pub lexicon: TierPool<LexiconEntry, 16, 48, 96, LEXICON_CAPACITY>,
    pub toms: TierPool<TomModel, 8, 16, 32, TOM_CAPACITY>,
}

impl MindSlab {
    pub fn free_agent(&mut self, handles: AgentHandles) -> Result<(), SlabError> {
        self.episodes.free(handles.episodes)?;
        self.forward.free(handles.forward)?;
        self.options.free(handles.options)?;
        self.grammar.free(handles.grammar)?;
        self.lexicon.free(handles.lexicon)?;
        self.toms.free(handles.toms)?;
        Ok(())
    }
    /// shrink dormant episode/forward slabs to tier 0 and rehash forward into (4, 4)
    pub fn demote_dormant(
        &mut self,
        ep_h: &mut SlabHandle,
        fm_h: &mut SlabHandle,
    ) -> Result<(), SlabError> {
        while !ep_h.is_null() && ep_h.tier().unwrap_or(0) > 0 {
            *ep_h = self.episodes.demote_keep_tail(*ep_h)?;
        }
        if !fm_h.is_null() && fm_h.tier().unwrap_or(0) > 0 {
            let mut retained: Vec<ForwardTransition> = self
                .forward
                .slice(*fm_h)?
                .iter()
                .copied()
                .filter(|e| e.occupied())
                .collect();
            retained.sort_by(|a, b| {
                b.last_tick
                    .cmp(&a.last_tick)
                    .then_with(|| b.access_count.cmp(&a.access_count))
            });
            retained.truncate(16);

            let new_h = self.forward.alloc(0)?;
            {
                let dst = self.forward.slice_mut(new_h)?;
                dst.fill(ForwardTransition::default());
                let copy_len = retained.len().min(dst.len());
                dst[..copy_len].copy_from_slice(&retained[..copy_len]);
                let dst_len = dst.len();
                rehash_forward_slice(dst, dst_len).map_err(SlabError::Empowerment)?;
            }
            self.forward.free(*fm_h)?;
            *fm_h = new_h;
        }
        Ok(())
    }
    /// demote dormant slabs and clamp high-water marks to the shrunk slice lengths
    pub fn demote_dormant_with_hw(
        &mut self,
        ep_h: &mut SlabHandle,
        fm_h: &mut SlabHandle,
        ep_hw: &mut u16,
        fm_hw: &mut u16,
    ) -> Result<(), SlabError> {
        self.demote_dormant(ep_h, fm_h)?;
        if !ep_h.is_null() {
            let ep_len = self.episodes.slice(*ep_h)?.len() as u16;
            *ep_hw = (*ep_hw).min(ep_len);
        } else {
            *ep_hw = 0;
        }
        if !fm_h.is_null() {
            let fm_len = self.forward.slice(*fm_h)?.len() as u16;
            *fm_hw = (*fm_hw).min(fm_len);
        } else {
            *fm_hw = 0;
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<(), SlabError> {
        self.episodes.validate()?;
        self.forward.validate()?;
        self.options.validate()?;
        self.grammar.validate()?;
        self.lexicon.validate()?;
        self.toms.validate()?;
        Ok(())
    }
}
