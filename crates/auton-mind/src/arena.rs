use crate::belief::ChunkTile;
use crate::slab::SlabHandle;
use crate::social::{CachedPhenotype, Genome64};
use crate::{AgentId, ArenaError, is_valid_f32};
use auton_core::math::clamp_finite;
use serde::{Deserialize, Serialize};

pub const HOT_FLAG_ALIVE: u8 = 1 << 0;
pub const HOT_FLAG_HELD_ITEM: u8 = 1 << 1;
pub const HOT_FLAG_MOUNTED: u8 = 1 << 2;
pub const HOT_FLAGS_MASK: u8 = HOT_FLAG_ALIVE | HOT_FLAG_HELD_ITEM | HOT_FLAG_MOUNTED;

#[inline]
fn pack_unit(v: f32) -> u16 {
    (clamp_finite(v, 0.0, 1.0) * 65_535.0).round() as u16
}

#[inline]
fn unpack_unit(q: u16) -> f32 {
    (q as f32) * (1.0 / 65_535.0)
}

#[inline]
fn pack_temp_c(c: f32) -> i16 {
    (clamp_finite(c, -300.0, 300.0) * (32_767.0 / 300.0)).round() as i16
}

#[inline]
fn unpack_temp_c(q: i16) -> f32 {
    (q as f32) * (300.0 / 32_767.0)
}

/// 8-byte observable surface `[0..16 bio | 16..32 dialect | 32..48 carried | 48..64 posture]`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ObservableSurface(pub u64);

const _: () = assert!(core::mem::size_of::<ObservableSurface>() == 8);

impl ObservableSurface {
    pub const fn new(bio: u16, dialect: u16, carried: u16, posture: u16) -> Self {
        Self(
            (bio as u64)
                | ((dialect as u64) << 16)
                | ((carried as u64) << 32)
                | ((posture as u64) << 48),
        )
    }
    pub fn with_dialect(self, dialect: u16) -> Self {
        Self((self.0 & !(0xFFFF_u64 << 16)) | ((dialect as u64) << 16))
    }
    pub fn with_carried(self, carried: u16) -> Self {
        Self((self.0 & !(0xFFFF_u64 << 32)) | ((carried as u64) << 32))
    }
    pub fn with_posture(self, posture: u16) -> Self {
        Self((self.0 & !(0xFFFF_u64 << 48)) | ((posture as u64) << 48))
    }
    pub fn posture_u16(self) -> u16 {
        ((self.0 >> 48) & 0xFFFF) as u16
    }
    pub fn try_pack_posture(
        juvenile: bool,
        hungry_distress: bool,
        injured: bool,
        repro_display: bool,
        mating_cue: u8,
    ) -> Result<u16, ArenaError> {
        if mating_cue > 7 {
            return Err(ArenaError::InvalidMatingCue { value: mating_cue });
        }
        let mut bits = 0u16;
        if juvenile {
            bits |= 1 << 0;
        }
        if hungry_distress {
            bits |= 1 << 1;
        }
        if injured {
            bits |= 1 << 2;
        }
        if repro_display {
            bits |= 1 << 3;
        }
        bits |= (mating_cue as u16) << 4;
        Ok(bits)
    }
}

/// 64-byte single-cache-line hot agent state with quantized normalized vitals.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HotAgentState {
    pub id: AgentId,
    pub surface: ObservableSurface,
    pub age_ticks: u32,
    pub next_decision_tick: u32,
    pub last_vital_tick: u32,
    pub energy_kcal: f32,
    pub z: f32,
    pub x: u16,
    pub y: u16,
    pub active_option: u16,
    pub hydration_q: u16,
    pub temp_q: i16,
    pub integrity_q: u16,
    pub pain_q: u16,
    pub fatigue_q: u16,
    pub pathogen_q: u16,
    pub immune_q: u16,
    pub aff_stress_q: u16,
    pub gestation_q: u16,
    pub option_cursor: u8,
    pub sleep_ticks: u8,
    pub flags: u8,
    pub _pad: u8,
}

const _: () = assert!(core::mem::size_of::<HotAgentState>() == 64);

impl HotAgentState {
    pub fn new(id: AgentId) -> Self {
        Self {
            id,
            surface: ObservableSurface::default(),
            age_ticks: 0,
            next_decision_tick: 0,
            last_vital_tick: 0,
            energy_kcal: 2000.0,
            z: 0.0,
            x: 0,
            y: 0,
            active_option: 0,
            hydration_q: u16::MAX,
            temp_q: pack_temp_c(37.0),
            integrity_q: u16::MAX,
            pain_q: 0,
            fatigue_q: 0,
            pathogen_q: 0,
            immune_q: u16::MAX,
            aff_stress_q: 0,
            gestation_q: 0,
            option_cursor: 0,
            sleep_ticks: 0,
            flags: HOT_FLAG_ALIVE,
            _pad: 0,
        }
    }
    pub fn validate(&self) -> Result<(), ArenaError> {
        if !is_valid_f32(self.energy_kcal) {
            return Err(ArenaError::NonFiniteField {
                field: "energy_kcal",
            });
        }
        if !is_valid_f32(self.z) {
            return Err(ArenaError::NonFiniteField { field: "z" });
        }
        if (self.flags & !HOT_FLAGS_MASK) != 0 {
            return Err(ArenaError::InvalidFlags { flags: self.flags });
        }
        Ok(())
    }
    pub fn alive(&self) -> bool {
        (self.flags & HOT_FLAG_ALIVE) != 0
    }
    pub fn set_alive(&mut self, v: bool) {
        if v {
            self.flags |= HOT_FLAG_ALIVE;
        } else {
            self.flags &= !HOT_FLAG_ALIVE;
        }
    }
    pub fn has_held_item(&self) -> bool {
        (self.flags & HOT_FLAG_HELD_ITEM) != 0
    }
    pub fn set_has_held_item(&mut self, v: bool) {
        if v {
            self.flags |= HOT_FLAG_HELD_ITEM;
        } else {
            self.flags &= !HOT_FLAG_HELD_ITEM;
        }
    }
    pub fn is_mounted(&self) -> bool {
        (self.flags & HOT_FLAG_MOUNTED) != 0
    }
    pub fn set_mounted(&mut self, v: bool) {
        if v {
            self.flags |= HOT_FLAG_MOUNTED;
        } else {
            self.flags &= !HOT_FLAG_MOUNTED;
        }
    }
    pub fn hydration(&self) -> f32 {
        unpack_unit(self.hydration_q)
    }
    pub fn set_hydration(&mut self, v: f32) {
        self.hydration_q = pack_unit(v);
    }
    pub fn core_temp_c(&self) -> f32 {
        unpack_temp_c(self.temp_q)
    }
    pub fn set_core_temp_c(&mut self, c: f32) {
        self.temp_q = pack_temp_c(c);
    }
    pub fn tissue_integrity(&self) -> f32 {
        unpack_unit(self.integrity_q)
    }
    pub fn set_tissue_integrity(&mut self, v: f32) {
        self.integrity_q = pack_unit(v);
    }
    pub fn pain(&self) -> f32 {
        unpack_unit(self.pain_q)
    }
    pub fn set_pain(&mut self, v: f32) {
        self.pain_q = pack_unit(v);
    }
    pub fn fatigue(&self) -> f32 {
        unpack_unit(self.fatigue_q)
    }
    pub fn set_fatigue(&mut self, v: f32) {
        self.fatigue_q = pack_unit(v);
    }
    pub fn pathogen_load(&self) -> f32 {
        unpack_unit(self.pathogen_q)
    }
    pub fn set_pathogen_load(&mut self, v: f32) {
        self.pathogen_q = pack_unit(v);
    }
    pub fn immune_response(&self) -> f32 {
        unpack_unit(self.immune_q)
    }
    pub fn set_immune_response(&mut self, v: f32) {
        self.immune_q = pack_unit(v);
    }
    pub fn affiliation_stress(&self) -> f32 {
        unpack_unit(self.aff_stress_q)
    }
    pub fn set_affiliation_stress(&mut self, v: f32) {
        self.aff_stress_q = pack_unit(v);
    }
    pub fn gestation_progress(&self) -> f32 {
        unpack_unit(self.gestation_q)
    }
    pub fn set_gestation_progress(&mut self, v: f32) {
        self.gestation_q = pack_unit(v);
    }
}

/// Named bundle of the six per-agent slab handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct AgentHandles {
    pub episodes: SlabHandle,
    pub forward: SlabHandle,
    pub options: SlabHandle,
    pub grammar: SlabHandle,
    pub lexicon: SlabHandle,
    pub toms: SlabHandle,
}

/// Compact per-agent mind header storing genome, slab handles, cached phenotype, and indices.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMind {
    pub genome: Genome64,
    pub dialect_vec: [f32; 8],
    pub recent_ext_trace: [(u16, u8, u8, u16); 4],
    pub opt_mask: u64,
    pub tom_bloom: u64,
    pub handles: AgentHandles,
    pub salient_pos: Option<(ChunkTile, i16)>,
    pub salient_neg: Option<(ChunkTile, i16)>,
    pub last_ctx_hash: u32,
    pub recent_cp_ema: f32,
    pub goal_chunk_x: u16,
    pub goal_chunk_y: u16,
    pub ep_hw: u16,
    pub fm_hw: u16,
    pub lex_len: u8,
    pub recent_trace_len: u8,
    #[serde(skip)]
    pheno: CachedPhenotype,
}

impl AgentMind {
    pub fn new(genome: Genome64, dialect_vec: [f32; 8]) -> Result<Self, ArenaError> {
        for &v in &dialect_vec {
            if !is_valid_f32(v) {
                return Err(ArenaError::NonFiniteField {
                    field: "dialect_vec",
                });
            }
        }
        let pheno = CachedPhenotype::from_genome(&genome);
        Ok(Self {
            genome,
            dialect_vec,
            recent_ext_trace: [(0, 0, 0, 0); 4],
            opt_mask: 0,
            tom_bloom: 0,
            handles: AgentHandles::default(),
            salient_pos: None,
            salient_neg: None,
            last_ctx_hash: 0,
            recent_cp_ema: 0.0,
            goal_chunk_x: 0,
            goal_chunk_y: 0,
            ep_hw: 0,
            fm_hw: 0,
            lex_len: 0,
            recent_trace_len: 0,
            pheno,
        })
    }
    pub fn validate(&self) -> Result<(), ArenaError> {
        for &v in &self.dialect_vec {
            if !is_valid_f32(v) {
                return Err(ArenaError::NonFiniteField {
                    field: "dialect_vec",
                });
            }
        }
        if !is_valid_f32(self.recent_cp_ema) {
            return Err(ArenaError::NonFiniteField {
                field: "recent_cp_ema",
            });
        }
        Ok(())
    }
    pub fn pheno(&self) -> CachedPhenotype {
        self.pheno
    }
    pub fn rebuild_pheno(&mut self) {
        self.pheno = CachedPhenotype::from_genome(&self.genome);
    }
}
