//! V5 Hot/Cold Agent Arena:
//! - `HotAgentState` (compile-time verified `<= 192 B` for L3 residency, with 2.5D `z`,
//!   `last_vital_tick`, `held_item`, `mounted_assembly`, active `TypedOption` execution,
//!   and separate `sleep_ticks` so options never collide with resting).
//! - `ColdAgentMind` (single contiguous heap allocation via `Box<ColdAgentMind>`, strictly
//!   bounded pools for `<= 16 GB` RAM at 15,000 organisms: `Episodes <= 512`,
//!   `ForwardModel <= 512`, `TypedOptions <= 64`, `GrammarExpr <= 256`,
//!   `Lexicon <= 128`, `TomModel <= 64`, `Genome64`, and fetal `Option<Genome64>`).

use crate::belief::{EPISODE_CAPACITY, Episode};
use crate::empowerment::{FORWARD_MODEL_CAPACITY, ForwardTransition};
use crate::grammar::{ExprNode, GRAMMAR_CAPACITY, LEXICON_CAPACITY, LexiconEntry};
use crate::options::{OPTION_CAPACITY, TypedOption};
use crate::social::{Genome64, TOM_CAPACITY, TomModel};
use serde::{Deserialize, Serialize};
use unosim_core::{AgentId, AssemblyId, ItemId};

/// Packed 8-byte (`u64`) Observable Surface for portable `u64::count_ones()` Meta-Contrast Ratio.
/// Bits `[0..16]` = bio phenotype & observable life-stage/mating cue,
/// `[16..32]` = signal/dialect cue, `[32..48]` = worn/carried visual,
/// `[48..64]` = postural/distress/solicitation arousal cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ObservableSurface(pub u64);

impl ObservableSurface {
    #[inline]
    pub const fn new(bio: u16, dialect: u16, carried: u16, posture: u16) -> Self {
        Self(
            (bio as u64)
                | ((dialect as u64) << 16)
                | ((carried as u64) << 32)
                | ((posture as u64) << 48),
        )
    }

    #[inline]
    pub fn with_dialect(self, dialect: u16) -> Self {
        Self((self.0 & !(0xFFFF_u64 << 16)) | ((dialect as u64) << 16))
    }

    #[inline]
    pub fn with_carried(self, carried: u16) -> Self {
        Self((self.0 & !(0xFFFF_u64 << 32)) | ((carried as u64) << 32))
    }

    #[inline]
    pub fn with_posture(self, posture: u16) -> Self {
        Self((self.0 & !(0xFFFF_u64 << 48)) | ((posture as u64) << 48))
    }

    /// Read observable posture/distress band `[48..64]` (non-telepathic external body state).
    #[inline]
    pub fn posture_u16(self) -> u16 {
        ((self.0 >> 48) & 0xFFFF) as u16
    }

    /// Encode visible non-telepathic body cues: bit 0 = juvenile size, bit 1 = visible emaciation/distress,
    /// bit 2 = visible injury/pain, bit 3 = reproductive readiness display, bits 4..6 = visible mating phenotype.
    #[inline]
    pub fn pack_posture(juvenile: bool, hungry_distress: bool, injured: bool, repro_display: bool, mating_cue: u8) -> u16 {
        (juvenile as u16)
            | ((hungry_distress as u16) << 1)
            | ((injured as u16) << 2)
            | ((repro_display as u16) << 3)
            | (((mating_cue as u16) & 0x07) << 4)
    }
}

/// Hot organism state (`~120 B`, strictly verified `<= 192 B`) kept contiguous for L3 residency.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HotAgentState {
    pub id: AgentId,
    pub surface: ObservableSurface,
    pub x: u16,
    pub y: u16,
    pub z: f32,
    pub age_ticks: u32,
    pub next_decision_tick: u32,
    pub last_vital_tick: u32,
    pub energy_kcal: f32,
    pub hydration: f32,
    pub core_temp_c: f32,
    pub tissue_integrity: f32,
    pub pain: f32,
    pub fatigue: f32,
    pub pathogen_load: f32,
    pub immune_response: f32,
    pub affiliation_stress: f32,
    pub gestation_progress: f32,
    pub held_item: Option<ItemId>,
    pub mounted_assembly: Option<AssemblyId>,
    /// Active multi-step `TypedOption` slot (`u16::MAX` = none).
    pub active_option: u16,
    /// Current step index inside `active_option` (`0..MAX_OPTION_STEPS`).
    pub option_cursor: u8,
    /// Dedicated rest/vital-skip countdown (never collides with `option_cursor`!).
    pub sleep_ticks: u8,
    pub alive: bool,
}

const _: () = assert!(std::mem::size_of::<HotAgentState>() <= 192);

impl Default for HotAgentState {
    fn default() -> Self {
        Self {
            id: AgentId::new(0, 1),
            surface: ObservableSurface::default(),
            x: 0,
            y: 0,
            z: 0.0,
            age_ticks: 0,
            next_decision_tick: 0,
            last_vital_tick: 0,
            energy_kcal: 2200.0,
            hydration: 1.0,
            core_temp_c: 26.0,
            tissue_integrity: 1.0,
            pain: 0.0,
            fatigue: 0.0,
            pathogen_load: 0.0,
            immune_response: 0.0,
            affiliation_stress: 0.0,
            gestation_progress: 0.0,
            held_item: None,
            mounted_assembly: None,
            active_option: u16::MAX,
            option_cursor: 0,
            sleep_ticks: 0,
            alive: true,
        }
    }
}

/// Serde helper for inline fixed-size arrays (`N > 32`) inside a single heap-allocated `Box<ColdAgentMind>`.
mod flat_array_serde {
    use serde::de::{SeqAccess, Visitor};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::marker::PhantomData;

    pub fn serialize<T, const N: usize, S>(arr: &[T; N], s: S) -> Result<S::Ok, S::Error>
    where
        T: Serialize,
        S: Serializer,
    {
        arr.as_slice().serialize(s)
    }

    pub fn deserialize<'de, T, const N: usize, D>(d: D) -> Result<[T; N], D::Error>
    where
        T: Deserialize<'de> + Default + Copy,
        D: Deserializer<'de>,
    {
        struct ArrayVisitor<T, const N: usize>(PhantomData<T>);
        impl<'de, T, const N: usize> Visitor<'de> for ArrayVisitor<T, N>
        where
            T: Deserialize<'de> + Default + Copy,
        {
            type Value = [T; N];
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "an array of length {N}")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = [T::default(); N];
                let mut i = 0usize;
                while let Some(v) = seq.next_element()? {
                    if i >= N {
                        return Err(serde::de::Error::custom("array too long"));
                    }
                    out[i] = v;
                    i += 1;
                }
                if i != N {
                    return Err(serde::de::Error::custom("array too short"));
                }
                Ok(out)
            }
        }
        d.deserialize_seq(ArrayVisitor(PhantomData))
    }
}

/// Cold cognitive arena (~55 KB/organism in a SINGLE contiguous `Box<ColdAgentMind>` allocation,
/// bounding 15,000 organisms to ~0.82 GiB total cognitive RAM with minimal heap fragmentation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColdAgentMind {
    pub genome: Genome64,
    /// Stored recombined fetal genome during gestation (kept out of `HotAgentState`).
    pub fetal_genome: Option<Genome64>,
    /// Optional co-parent provenance ID for gestation (neutral, never read as kinship).
    pub co_parent_id: Option<AgentId>,
    #[serde(with = "flat_array_serde")]
    pub episodes: [Episode; EPISODE_CAPACITY],
    pub episode_high_water: u16,
    #[serde(with = "flat_array_serde")]
    pub forward_model: [ForwardTransition; FORWARD_MODEL_CAPACITY],
    pub forward_high_water: u16,
    #[serde(with = "flat_array_serde")]
    pub options: [TypedOption; OPTION_CAPACITY],
    #[serde(with = "flat_array_serde")]
    pub grammar: [ExprNode; GRAMMAR_CAPACITY],
    #[serde(with = "flat_array_serde")]
    pub lexicon: [LexiconEntry; LEXICON_CAPACITY],
    #[serde(with = "flat_array_serde")]
    pub tom_models: [TomModel; TOM_CAPACITY],
    /// 8D continuous signaling/dialect vector drifting on heard signals.
    pub dialect_vec: [f32; 8],
    /// Last sensory context hash for compression-progress / empowerment updates.
    pub last_ctx_hash: u64,
    /// Rolling recent compression-progress curiosity signal feeding back into exploration.
    pub recent_cp_ema: f32,
    /// Optional multi-chunk migration goal `(cx, cy)` when traveling across basins (`u16::MAX` = none).
    pub goal_chunk_x: u16,
    pub goal_chunk_y: u16,
    /// Recent external action trace window (`(ext_pre_ctx, prim, param, ext_post_ctx)`) for multi-step imitation.
    pub recent_ext_trace: [(u64, u8, u8, u64); 4],
    pub recent_trace_len: u8,
}

impl Default for ColdAgentMind {
    fn default() -> Self {
        Self {
            genome: Genome64::default(),
            fetal_genome: None,
            co_parent_id: None,
            episodes: [Episode::default(); EPISODE_CAPACITY],
            episode_high_water: 0,
            forward_model: [ForwardTransition::default(); FORWARD_MODEL_CAPACITY],
            forward_high_water: 0,
            options: [TypedOption::default(); OPTION_CAPACITY],
            grammar: [ExprNode::Empty; GRAMMAR_CAPACITY],
            lexicon: [LexiconEntry::default(); LEXICON_CAPACITY],
            tom_models: [TomModel::default(); TOM_CAPACITY],
            dialect_vec: [0.0; 8],
            last_ctx_hash: 0,
            recent_cp_ema: 0.0,
            goal_chunk_x: u16::MAX,
            goal_chunk_y: u16::MAX,
            recent_ext_trace: [(0, 0, 0, 0); 4],
            recent_trace_len: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn hot_agent_fits_within_192_byte_budget() {
        let hot_bytes = size_of::<HotAgentState>();
        assert!(
            hot_bytes <= 192,
            "HotAgentState grew to {hot_bytes} B (budget <= 192 B)"
        );
    }
}
