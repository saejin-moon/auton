use crate::arena::ObservableSurface;
use crate::{AgentId, SocialError};
use auton_core::math::{clamp_finite, expf, powf, sanitize_f32, sqrtf};
use auton_core::rng::DetRng;
use serde::{Deserialize, Serialize};

pub const TOM_CAPACITY: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ImitationBias {
    #[default]
    SoloExplorer = 0,
    Conformist = 1,
    SuccessBiased = 2,
    AntiConformist = 3,
    SimilarityGated = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ReproMode {
    #[default]
    AsexualFission = 0,
    Hermaphrodite = 1,
    MultiMatingType = 2,
    BinarySexual = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum LocomotionMode {
    #[default]
    Terrestrial = 0,
    Amphibious = 1,
    Climbing = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum SignalChannel {
    #[default]
    Acoustic = 0,
    Chemical = 1,
    VisualDisplay = 2,
    Tactile = 3,
    ElectroMagnetic = 4,
}

/// 64-byte immutable agent genome.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Genome64(#[serde(with = "serde_genome64")] pub [u8; 64]);

const _: () = assert!(core::mem::size_of::<Genome64>() == 64);

mod serde_genome64 {
    use serde::de::{Error as _, SeqAccess, Visitor};
    use serde::ser::SerializeTuple;
    use serde::{Deserializer, Serializer};
    use std::fmt;

    pub fn serialize<S: Serializer>(v: &[u8; 64], s: S) -> Result<S::Ok, S::Error> {
        let mut tup = s.serialize_tuple(64)?;
        for &b in v {
            tup.serialize_element(&b)?;
        }
        tup.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 64], D::Error> {
        struct Bytes64Visitor;

        impl<'de> Visitor<'de> for Bytes64Visitor {
            type Value = [u8; 64];

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("64 bytes")
            }

            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut arr = [0u8; 64];
                for slot in &mut arr {
                    *slot = seq
                        .next_element()?
                        .ok_or_else(|| A::Error::custom("genome shorter than 64 bytes"))?;
                }
                Ok(arr)
            }
        }

        d.deserialize_tuple(64, Bytes64Visitor)
    }
}

impl Default for Genome64 {
    fn default() -> Self {
        Self([128u8; 64])
    }
}

impl Genome64 {
    pub fn random(rng: &mut DetRng, region_seed: u16) -> Result<Self, SocialError> {
        let mut bytes = [0u8; 64];
        let mix = region_seed as u8;
        for (i, chunk) in bytes.chunks_mut(4).enumerate() {
            let w = rng.next_u32();
            let b = w.to_le_bytes();
            chunk[0] = b[0] ^ mix.wrapping_add(i as u8);
            chunk[1] = b[1];
            chunk[2] = b[2];
            chunk[3] = b[3];
        }
        Ok(Self(bytes))
    }
    pub fn recombine(a: &Self, b: &Self, rng: &mut DetRng) -> Result<Self, SocialError> {
        let mut child = [0u8; 64];
        for i in 0..64 {
            let pick = rng.gen_range_u32(2).map_err(SocialError::Rng)?;
            child[i] = if pick == 0 { a.0[i] } else { b.0[i] };
        }
        // Small deterministic point mutation (excluding mating-type byte 2 to preserve inheritance).
        let mut_idx = rng.gen_range_u32(64).map_err(SocialError::Rng)? as usize;
        if mut_idx != 2 {
            let delta = (rng.gen_range_u32(9).map_err(SocialError::Rng)? as i32) - 4;
            child[mut_idx] = (child[mut_idx] as i32 + delta).clamp(0, 255) as u8;
        }
        Ok(Self(child))
    }
    pub fn clone_with_mutation(&self, rng: &mut DetRng) -> Result<Self, SocialError> {
        let mut child = self.0;
        for _ in 0..2 {
            let idx = rng.gen_range_u32(64).map_err(SocialError::Rng)? as usize;
            let delta = (rng.gen_range_u32(11).map_err(SocialError::Rng)? as i32) - 5;
            child[idx] = (child[idx] as i32 + delta).clamp(0, 255) as u8;
        }
        Ok(Self(child))
    }
    pub fn mating_type(&self) -> u8 {
        self.0[2] & 0x03
    }
    pub fn sex_locus(&self) -> bool {
        (self.0[2] & 0x04) != 0
    }
    pub fn repro_mode(&self) -> ReproMode {
        match self.0[32] & 0x03 {
            0 => ReproMode::AsexualFission,
            1 => ReproMode::Hermaphrodite,
            2 => ReproMode::MultiMatingType,
            _ => ReproMode::BinarySexual,
        }
    }
    pub fn compatible_mate(&self, other: &Self) -> bool {
        match self.repro_mode() {
            ReproMode::AsexualFission => false,
            ReproMode::Hermaphrodite => other.repro_mode() == ReproMode::Hermaphrodite,
            ReproMode::MultiMatingType => {
                other.repro_mode() == ReproMode::MultiMatingType
                    && self.mating_type() != other.mating_type()
            }
            ReproMode::BinarySexual => {
                other.repro_mode() == ReproMode::BinarySexual
                    && self.sex_locus() != other.sex_locus()
            }
        }
    }
    pub fn locomotion_mode(&self) -> LocomotionMode {
        match self.0[3] % 3 {
            0 => LocomotionMode::Terrestrial,
            1 => LocomotionMode::Amphibious,
            _ => LocomotionMode::Climbing,
        }
    }
    pub fn bio_pheno_u16(&self) -> u16 {
        u16::from_le_bytes([self.0[0], self.0[1]])
    }
    pub fn body_mass_kg(&self) -> f32 {
        5.0 + (self.0[4] as f32) * (195.0 / 255.0)
    }
    pub fn basal_metabolism(&self) -> f32 {
        0.7 + (self.0[5] as f32) * (0.6 / 255.0)
    }
    pub fn basal_kcal_per_day(&self) -> f32 {
        70.0 * powf(self.body_mass_kg(), 0.75) * self.basal_metabolism()
    }
    pub fn energy_capacity_kcal(&self) -> f32 {
        self.basal_kcal_per_day() * (4.0 + (self.0[6] as f32) * (12.0 / 255.0))
    }
    pub fn hydration_loss_per_day(&self) -> f32 {
        0.15 + (self.0[7] as f32) * (0.35 / 255.0)
    }
    pub fn muscle_strength(&self) -> f32 {
        0.5 + (self.0[3] as f32) * (1.0 / 255.0)
    }
    pub fn immune_strength(&self) -> f32 {
        0.3 + (self.0[8] as f32) * (0.7 / 255.0)
    }
    pub fn thermal_pref_c(&self) -> f32 {
        8.0 + (self.0[16] as f32) * (30.0 / 255.0)
    }
    pub fn thermoregulation_homeothermy(&self) -> f32 {
        (self.0[17] as f32) * (1.0 / 255.0)
    }
    pub fn thermal_tolerance_span_c(&self) -> f32 {
        6.0 + (self.0[18] as f32) * (24.0 / 255.0)
    }
    pub fn collective_valence_weight(&self) -> f32 {
        (self.0[22] as f32) * (1.0 / 255.0)
    }
    pub fn senescence_rate(&self) -> f32 {
        0.001 + (self.0[24] as f32) * (0.02 / 255.0)
    }
    pub fn senescence_onset_years(&self) -> f32 {
        5.0 + (self.0[25] as f32) * (50.0 / 255.0)
    }
    pub fn circadian_light_coupling(&self) -> f32 {
        (self.0[28] as f32) * (1.0 / 255.0)
    }
    pub fn preferred_signal_channel(&self) -> SignalChannel {
        match self.0[30] % 5 {
            0 => SignalChannel::Acoustic,
            1 => SignalChannel::Chemical,
            2 => SignalChannel::VisualDisplay,
            3 => SignalChannel::Tactile,
            _ => SignalChannel::ElectroMagnetic,
        }
    }
    pub fn fertility_seasonality(&self) -> f32 {
        (self.0[33] as f32) * (1.0 / 255.0)
    }
    pub fn gestation_days(&self) -> f32 {
        5.0 + (self.0[34] as f32) * (180.0 / 255.0)
    }
    pub fn offspring_investment(&self) -> f32 {
        (self.0[35] as f32) * (1.0 / 255.0)
    }
    pub fn maturity_years(&self) -> f32 {
        0.5 + (self.0[36] as f32) * (10.0 / 255.0)
    }
    pub fn dependent_years(&self) -> f32 {
        0.2 + (self.0[37] as f32) * (5.0 / 255.0)
    }
    pub fn clutch_size(&self) -> u8 {
        1 + (self.0[38] % 4)
    }
    pub fn affiliation_polarity(&self) -> f32 {
        (self.0[40] as f32) * (2.0 / 255.0) - 1.0
    }
    pub fn curiosity_weight(&self) -> f32 {
        (self.0[44] as f32) * (1.0 / 255.0)
    }
    pub fn neophobia_habituation(&self) -> f32 {
        (self.0[48] as f32) * (1.0 / 255.0)
    }
    pub fn imitation_bias(&self) -> ImitationBias {
        match self.0[52] % 5 {
            0 => ImitationBias::SoloExplorer,
            1 => ImitationBias::Conformist,
            2 => ImitationBias::SuccessBiased,
            3 => ImitationBias::AntiConformist,
            _ => ImitationBias::SimilarityGated,
        }
    }
    pub fn memory_decay_exp(&self) -> f32 {
        0.2 + (self.0[54] as f32) * (0.6 / 255.0)
    }
    pub fn scent_signature(&self) -> u64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.0[56..64]);
        u64::from_le_bytes(b)
    }
}

/// Cached decoded traits derived from immutable `Genome64`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CachedPhenotype {
    pub basal_kcal: f32,
    pub energy_cap: f32,
    pub hyd_loss: f32,
    pub thermal_pref_c: f32,
    pub thermal_span_c: f32,
    pub homeothermy: f32,
    pub immune_strength: f32,
    pub aff_polarity: f32,
    pub curiosity: f32,
    pub neophobia: f32,
    pub mem_decay: f32,
    pub maturity_years: f32,
    pub dependent_years: f32,
    pub offspring_investment: f32,
    pub muscle_strength: f32,
    pub senescence_rate: f32,
    pub senescence_onset_years: f32,
    pub collective_weight: f32,
    pub circadian_coupling: f32,
    pub seasonality: f32,
    pub gestation_days: f32,
    pub body_mass_kg: f32,
    pub bio_pheno: u16,
    pub clutch_size: u8,
    pub loco_mode: LocomotionMode,
    pub repro_mode: ReproMode,
    pub imitation_bias: ImitationBias,
    pub signal_channel: SignalChannel,
}

impl CachedPhenotype {
    pub fn from_genome(g: &Genome64) -> Self {
        Self {
            basal_kcal: g.basal_kcal_per_day(),
            energy_cap: g.energy_capacity_kcal(),
            hyd_loss: g.hydration_loss_per_day(),
            thermal_pref_c: g.thermal_pref_c(),
            thermal_span_c: g.thermal_tolerance_span_c(),
            homeothermy: g.thermoregulation_homeothermy(),
            immune_strength: g.immune_strength(),
            aff_polarity: g.affiliation_polarity(),
            curiosity: g.curiosity_weight(),
            neophobia: g.neophobia_habituation(),
            mem_decay: g.memory_decay_exp(),
            maturity_years: g.maturity_years(),
            dependent_years: g.dependent_years(),
            offspring_investment: g.offspring_investment(),
            muscle_strength: g.muscle_strength(),
            senescence_rate: g.senescence_rate(),
            senescence_onset_years: g.senescence_onset_years(),
            collective_weight: g.collective_valence_weight(),
            circadian_coupling: g.circadian_light_coupling(),
            seasonality: g.fertility_seasonality(),
            gestation_days: g.gestation_days(),
            body_mass_kg: g.body_mass_kg(),
            bio_pheno: g.bio_pheno_u16(),
            clutch_size: g.clutch_size(),
            loco_mode: g.locomotion_mode(),
            repro_mode: g.repro_mode(),
            imitation_bias: g.imitation_bias(),
            signal_channel: g.preferred_signal_channel(),
        }
    }
}

/// 20-byte quantized peer associative model arranged in 4-way hash sets.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TomModel {
    pub agent: Option<AgentId>,
    pub last_seen_tick: u32,
    pub valence_q: i8,
    pub attachment_q: u8,
    pub fear_q: u8,
    pub avoidance_q: u8,
    pub transfer_q: i8,
    pub familiarity_q: u8,
    pub occupied: bool,
    pub _pad: u8,
}

const _: () = assert!(core::mem::size_of::<TomModel>() == 20);

impl TomModel {
    pub fn valence_ema(self) -> f32 {
        (self.valence_q as f32) * (1.0 / 127.0)
    }
    pub fn attachment(self) -> f32 {
        (self.attachment_q as f32) * (1.0 / 255.0)
    }
    pub fn fear(self) -> f32 {
        (self.fear_q as f32) * (1.0 / 255.0)
    }
    pub fn avoidance(self) -> f32 {
        (self.avoidance_q as f32) * (1.0 / 255.0)
    }
    pub fn transfer_balance(self) -> f32 {
        (self.transfer_q as f32) * (1.0 / 127.0)
    }
    pub fn familiarity(self) -> f32 {
        (self.familiarity_q as f32) * (1.0 / 255.0)
    }
}

#[inline]
fn tom_sets(len: usize) -> Result<usize, SocialError> {
    if len < 4 || !len.is_multiple_of(4) || !(len / 4).is_power_of_two() {
        return Err(SocialError::InvalidGeometry { len });
    }
    Ok(len / 4)
}

#[inline]
fn tom_set_index(id: AgentId, sets: usize) -> usize {
    (id.index().wrapping_mul(0x9E37_79B1) as usize) & (sets - 1)
}

#[inline]
fn tom_bloom_bit(id: AgentId) -> u64 {
    1u64 << ((id.index().wrapping_mul(0x9E37_79B1) >> 26) & 63)
}

#[inline]
fn clamp_i8_delta(cur: i8, delta: f32) -> i8 {
    let next = clamp_finite(
        sanitize_f32((cur as f32) * (1.0 / 127.0) + sanitize_f32(delta, 0.0), 0.0),
        -1.0,
        1.0,
    );
    (next * 127.0).round() as i8
}

#[inline]
fn clamp_u8_delta(cur: u8, delta: f32) -> u8 {
    let next = clamp_finite((cur as f32) * (1.0 / 255.0) + delta, 0.0, 1.0);
    (next * 255.0).round() as u8
}

#[allow(clippy::needless_lifetimes)]
pub fn find_tom<'a>(
    toms: &'a [TomModel],
    tom_bloom: u64,
    other: AgentId,
) -> Result<Option<&'a TomModel>, SocialError> {
    let sets = tom_sets(toms.len())?;
    if (tom_bloom & tom_bloom_bit(other)) == 0 {
        return Ok(None);
    }
    let base = tom_set_index(other, sets) * 4;
    for m in &toms[base..base + 4] {
        if m.occupied && m.agent == Some(other) {
            return Ok(Some(m));
        }
    }
    Ok(None)
}

pub fn rehash_tom_slice(buf: &mut [TomModel], old_len: usize) -> Result<usize, SocialError> {
    let sets = tom_sets(buf.len())?;
    if old_len > buf.len() {
        return Err(SocialError::InvalidGeometry { len: old_len });
    }
    let entries: Vec<TomModel> = buf[..old_len]
        .iter()
        .copied()
        .filter(|m| m.occupied && m.agent.is_some())
        .collect();
    buf.fill(TomModel::default());
    let mut dropped = 0usize;
    for m in entries {
        let Some(id) = m.agent else { continue };
        let base = tom_set_index(id, sets) * 4;
        if let Some(pos) = buf[base..base + 4].iter().position(|s| !s.occupied) {
            buf[base + pos] = m;
        } else {
            dropped += 1;
        }
    }
    Ok(dropped)
}

#[allow(clippy::too_many_arguments)]
pub fn record_social_slice(
    tom: &mut [TomModel],
    tom_bloom: &mut u64,
    other: AgentId,
    d_valence: f32,
    d_attachment: f32,
    d_fear: f32,
    d_avoidance: f32,
    d_transfer: f32,
    d_familiarity: f32,
    now_tick: u32,
) -> Result<bool, SocialError> {
    let sets = tom_sets(tom.len())?;
    *tom_bloom |= tom_bloom_bit(other);
    let base = tom_set_index(other, sets) * 4;

    for m in &mut tom[base..base + 4] {
        if m.occupied && m.agent == Some(other) {
            m.valence_q = clamp_i8_delta(m.valence_q, d_valence);
            m.attachment_q = clamp_u8_delta(m.attachment_q, d_attachment);
            m.fear_q = clamp_u8_delta(m.fear_q, d_fear);
            m.avoidance_q = clamp_u8_delta(m.avoidance_q, d_avoidance);
            m.transfer_q = clamp_i8_delta(m.transfer_q, d_transfer);
            m.familiarity_q = clamp_u8_delta(m.familiarity_q, d_familiarity);
            m.last_seen_tick = now_tick;
            return Ok(false);
        }
    }

    let new_entry = TomModel {
        agent: Some(other),
        last_seen_tick: now_tick,
        valence_q: clamp_i8_delta(0, d_valence),
        attachment_q: clamp_u8_delta(0, d_attachment),
        fear_q: clamp_u8_delta(0, d_fear),
        avoidance_q: clamp_u8_delta(0, d_avoidance),
        transfer_q: clamp_i8_delta(0, d_transfer),
        familiarity_q: clamp_u8_delta(0, d_familiarity),
        occupied: true,
        _pad: 0,
    };

    if let Some(pos) = tom[base..base + 4].iter().position(|s| !s.occupied) {
        tom[base + pos] = new_entry;
        return Ok(false);
    }

    let mut victim = 0usize;
    let mut oldest = u32::MAX;
    for (i, m) in tom[base..base + 4].iter().enumerate() {
        if m.last_seen_tick < oldest {
            oldest = m.last_seen_tick;
            victim = i;
        }
    }
    tom[base + victim] = new_entry;
    Ok(tom.len() < TOM_CAPACITY)
}

pub fn meta_contrast_salience(
    self_surf: ObservableSurface,
    peers: &[ObservableSurface],
) -> [f32; 4] {
    if peers.is_empty() {
        return [0.0; 4];
    }
    let mut out = [0.0f32; 4];
    for (band, slot) in out.iter_mut().enumerate() {
        let shift = band * 16;
        let self_b = ((self_surf.0 >> shift) & 0xFFFF) as u16;
        let mut sum = 0.0f32;
        for p in peers {
            let pb = ((p.0 >> shift) & 0xFFFF) as u16;
            sum += (self_b ^ pb).count_ones() as f32;
        }
        let mean = sum / (peers.len() as f32);
        let mut in_sum = 0.0f32;
        let mut in_cnt = 0u32;
        let mut out_sum = 0.0f32;
        let mut out_cnt = 0u32;
        for p in peers {
            let pb = ((p.0 >> shift) & 0xFFFF) as u16;
            let d = (self_b ^ pb).count_ones() as f32;
            if d <= mean {
                in_sum += d;
                in_cnt += 1;
            } else {
                out_sum += d;
                out_cnt += 1;
            }
        }
        if in_cnt > 0 && out_cnt > 0 {
            let ratio = (out_sum / out_cnt as f32) - (in_sum / in_cnt as f32);
            *slot = clamp_finite(ratio, 0.0, 8.0);
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SignalPacket {
    pub sender: AgentId,
    pub channel: SignalChannel,
    pub sender_surface: ObservableSurface,
    pub sender_scent: u64,
    pub waveform_bits: u64,
    pub dialect: [f32; 8],
    pub arousal: f32,
}

pub fn dialect_intelligibility(a: &[f32; 8], b: &[f32; 8]) -> f32 {
    let mut sq_dist = 0.0f32;
    for i in 0..8 {
        let d = a[i] - b[i];
        sq_dist += d * d;
    }
    if !sq_dist.is_finite() || sq_dist > 29.67 {
        return 0.05;
    }
    clamp_finite(expf(-0.55 * sqrtf(sq_dist)), 0.05, 1.0)
}

pub fn drift_dialect(
    a: &mut [f32; 8],
    b: &[f32; 8],
    rate: f32,
) -> Result<u16, SocialError> {
    if !rate.is_finite() {
        return Err(SocialError::NonFiniteRate);
    }
    let r = clamp_finite(rate, 0.0, 1.0);
    for i in 0..8 {
        if !a[i].is_finite() || !b[i].is_finite() {
            return Err(SocialError::NonFiniteDialect);
        }
        a[i] = clamp_finite(a[i] + r * (b[i] - a[i]), -2.0, 2.0);
    }
    Ok(dialect_quantized_u16(a))
}

pub fn dialect_quantized_u16(a: &[f32; 8]) -> u16 {
    let d0 = ((clamp_finite(sanitize_f32(a[0], 0.0), -2.0, 2.0) + 2.0) * (255.0 / 4.0)).round() as u16;
    let d1 = ((clamp_finite(sanitize_f32(a[1], 0.0), -2.0, 2.0) + 2.0) * (255.0 / 4.0)).round() as u16;
    (d0 & 0xFF) | ((d1 & 0xFF) << 8)
}
