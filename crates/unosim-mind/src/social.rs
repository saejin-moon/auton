//! V5 Polygenic 64-byte `Genome64` (evolvable Kleiber allometry, ectotherm/endotherm
//! thermoregulation, reproductive modes, life-history, sensory & cognitive traits),
//! species-agnostic `TomModel` (strictly interaction-driven), Turner et al. (1987)
//! portable `u64::count_ones()` Meta-Contrast Ratio, and multi-modal non-telepathic
//! `SignalPacket`s.

use crate::arena::ObservableSurface;
use serde::{Deserialize, Serialize};
use unosim_core::math::{clamp_finite, expf, powf, sqrtf};
use unosim_core::{AgentId, DetRng};

pub const TOM_CAPACITY: usize = 64;

/// Evolvable social-learning bias encoded in `Genome64` (Boyd & Richerson, 1985).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ImitationBias {
    SoloExplorer = 0,
    Conformist = 1,
    SuccessBiased = 2,
    AntiConformist = 3,
    SimilarityGated = 4,
}

/// Evolvable biological reproduction mode (eliminating obligate binary two-sex bias).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ReproMode {
    AsexualFission = 0,
    Hermaphrodite = 1,
    MultiMatingType = 2,
    BinarySexual = 3,
}

/// Evolvable locomotive morphology (eliminating terrestrial human wading/climbing bias).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum LocomotionMode {
    Terrestrial = 0,
    Amphibious = 1,
    Climbing = 2,
}

/// Physical sensory/signaling modality for multi-modal non-telepathic `SignalPacket`s.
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

/// Polygenic 64-byte diploid genome (all 64 bytes active across physiological,
/// life-history, sensory, cognitive, and neutral appearance/chemosensory loci).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Genome64(#[serde(with = "serde_bytes_64")] pub [u8; 64]);

impl Default for Genome64 {
    fn default() -> Self {
        Self([128u8; 64])
    }
}

mod serde_bytes_64 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &[u8; 64], s: S) -> Result<S::Ok, S::Error> {
        v.as_slice().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 64], D::Error> {
        let vec = Vec::<u8>::deserialize(d)?;
        vec.try_into()
            .map_err(|_| serde::de::Error::custom("expected 64 bytes for Genome64"))
    }
}

impl Genome64 {
    pub fn random(rng: &mut DetRng, region_seed: u16) -> Self {
        let mut b = [0u8; 64];
        for slot in &mut b {
            *slot = (rng.next_u32() & 0xFF) as u8;
        }
        // Mild regional founder variation in neutral surface & immune alleles
        b[0] = ((region_seed as u8).wrapping_mul(37)).wrapping_add(b[0] & 0x3F);
        b[8] = ((region_seed as u8).wrapping_mul(53)).wrapping_add(b[8] & 0x3F);
        Self(b)
    }

    /// Two-parent meiotic recombination with 2-point crossover & low point mutation (`1.5%/byte`).
    pub fn recombine(a: &Self, b: &Self, rng: &mut DetRng) -> Self {
        let mut child = [0u8; 64];
        let c1 = rng.gen_range_u32(64) as usize;
        let c2 = rng.gen_range_u32(64) as usize;
        let (lo, hi) = if c1 <= c2 { (c1, c2) } else { (c2, c1) };
        for i in 0..64 {
            let mut val = if i >= lo && i < hi { b.0[i] } else { a.0[i] };
            if rng.gen_bool(0.015) {
                val ^= 1u8 << (rng.gen_range_u32(8) as u8);
            }
            child[i] = val;
        }
        // Independent segregation of mating-type bits
        let mt_bits = (rng.next_u32() & 0x03) as u8;
        child[2] = (child[2] & !0x03) | mt_bits;
        Self(child)
    }

    /// Clonal/asexual mutation helper for `ReproMode::AsexualFission`.
    pub fn clone_with_mutation(&self, rng: &mut DetRng) -> Self {
        let mut child = self.0;
        for b in &mut child {
            if rng.gen_bool(0.02) {
                *b ^= 1u8 << (rng.gen_range_u32(8) as u8);
            }
        }
        Self(child)
    }

    /// Uniform `[0.0, 1.0]` locus decoder using a 2-byte `u16` (prevents Irwin-Hall variance collapse!).
    #[inline]
    fn uniform_u16(&self, idx: usize) -> f32 {
        let v = u16::from_le_bytes([self.0[idx], self.0[idx + 1]]);
        (v as f32) / 65535.0
    }

    /// Biological mating-type index (`0..4`, `byte[2]` low bits).
    #[inline]
    pub fn mating_type(&self) -> u8 {
        self.0[2] & 0x03
    }

    /// Binary compatibility helper (true when `mating_type` parity differs).
    #[inline]
    pub fn sex_locus(&self) -> bool {
        (self.0[2] & 1) == 1
    }

    /// Evolvable reproductive mode (`byte[2]` bits 2..4): spans asexual, hermaphroditic,
    /// multi-mating-type, and binary sexual reproduction.
    #[inline]
    pub fn repro_mode(&self) -> ReproMode {
        match (self.0[2] >> 2) & 0x03 {
            0 => ReproMode::AsexualFission,
            1 => ReproMode::Hermaphrodite,
            2 => ReproMode::MultiMatingType,
            _ => ReproMode::BinarySexual,
        }
    }

    /// Check biological compatibility between two genomes according to `self.repro_mode()`.
    #[inline]
    pub fn compatible_mate(&self, other: &Self) -> bool {
        match self.repro_mode() {
            ReproMode::AsexualFission => false,
            ReproMode::Hermaphrodite => true,
            ReproMode::MultiMatingType => self.mating_type() != other.mating_type(),
            ReproMode::BinarySexual => self.sex_locus() != other.sex_locus(),
        }
    }

    /// Evolvable locomotive morphology (`byte[2]` bits 4..6).
    #[inline]
    pub fn locomotion_mode(&self) -> LocomotionMode {
        match (self.0[2] >> 4) % 3 {
            0 => LocomotionMode::Terrestrial,
            1 => LocomotionMode::Amphibious,
            _ => LocomotionMode::Climbing,
        }
    }

    /// Neutral heritable appearance bits (`bytes[0..2]`).
    #[inline]
    pub fn bio_pheno_u16(&self) -> u16 {
        u16::from_le_bytes([self.0[0], self.0[1]])
    }

    /// Adult body mass in kg (`15.0..120.0 kg`, `bytes[3..5]`), driving Kleiber allometry ($B \propto M^{0.75}$).
    #[inline]
    pub fn body_mass_kg(&self) -> f32 {
        15.0 + 105.0 * self.uniform_u16(3)
    }

    /// Basal metabolic rate multiplier (`0.82..1.18`, `byte[5]`).
    #[inline]
    pub fn basal_metabolism(&self) -> f32 {
        0.82 + 0.36 * (self.0[5] as f32 / 255.0)
    }

    /// Kleiber-scaled daily basal energy burn (`kcal/day`, Kleiber 1932: $70\,M^{0.75}$).
    #[inline]
    pub fn basal_kcal_per_day(&self) -> f32 {
        let ecto_scale = 0.35 + 0.65 * self.thermoregulation_homeothermy();
        70.0 * powf(self.body_mass_kg(), 0.75) * self.basal_metabolism() * ecto_scale
    }

    /// Allometric adult energy reserve capacity (`kcal`, ~3.5 days basal reserve).
    #[inline]
    pub fn energy_capacity_kcal(&self) -> f32 {
        (self.basal_kcal_per_day() * 3.5).clamp(900.0, 9500.0)
    }

    /// Daily hydration turnover (`0.10..0.24 / day`, scaling inversely with mass^0.22).
    #[inline]
    pub fn hydration_loss_per_day(&self) -> f32 {
        clamp_finite(0.32 / powf(self.body_mass_kg(), 0.22), 0.10, 0.24)
    }

    /// Physical strength & force multiplier (`0.65..1.45`, `bytes[6..8]`).
    #[inline]
    pub fn muscle_strength(&self) -> f32 {
        0.65 + 0.80 * self.uniform_u16(6)
    }

    /// Multi-locus immune resistance (`0.30..0.95`, `bytes[8..16]`).
    #[inline]
    pub fn immune_strength(&self) -> f32 {
        let sum: u32 = self.0[8..16].iter().map(|&x| x as u32).sum();
        let u = (sum as f32) / (8.0 * 255.0);
        // Stretch mild Irwin-Hall central band smoothly across [0.30, 0.95]
        clamp_finite(0.30 + 0.65 * clamp_finite((u - 0.25) / 0.50, 0.0, 1.0), 0.30, 0.95)
    }

    /// Preferred core/ambient temperature (C) (`8.0..38.0`, `bytes[16..18]`, no hardcoded 37 C!).
    #[inline]
    pub fn thermal_pref_c(&self) -> f32 {
        8.0 + 30.0 * self.uniform_u16(16)
    }

    /// Thermoregulation mode (`0.0` ectotherm -> `1.0` endotherm/homeotherm, `bytes[18..20]`).
    #[inline]
    pub fn thermoregulation_homeothermy(&self) -> f32 {
        self.uniform_u16(18)
    }

    /// Thermal tolerance half-width (C) (`14.0..30.0`, `bytes[20..22]`).
    #[inline]
    pub fn thermal_tolerance_span_c(&self) -> f32 {
        14.0 + 16.0 * self.uniform_u16(20)
    }

    /// Collective / inclusive homeostatic valence weight (`0.0` individualist -> `0.45` eusocial/collective, `bytes[22..24]`).
    #[inline]
    pub fn collective_valence_weight(&self) -> f32 {
        0.45 * self.uniform_u16(22)
    }

    /// Senescence rate multiplier (`0.75..1.35`, `bytes[24..26]`).
    #[inline]
    pub fn senescence_rate(&self) -> f32 {
        0.75 + 0.60 * self.uniform_u16(24)
    }

    /// Life-history onset of senescence (years, `20.0..60.0`, `bytes[26..28]`).
    #[inline]
    pub fn senescence_onset_years(&self) -> f32 {
        20.0 + 40.0 * self.uniform_u16(26)
    }

    /// Solar-coupled circadian preference (`-1.0` nocturnal -> `0.0` flexible -> `+1.0` diurnal, `bytes[28..30]`).
    #[inline]
    pub fn circadian_light_coupling(&self) -> f32 {
        -1.0 + 2.0 * self.uniform_u16(28)
    }

    /// Primary signaling modality preference (`bytes[30..32]`): spans acoustic, chemical, visual, tactile.
    #[inline]
    pub fn preferred_signal_channel(&self) -> SignalChannel {
        match self.0[30] % 4 {
            0 => SignalChannel::Acoustic,
            1 => SignalChannel::Chemical,
            2 => SignalChannel::VisualDisplay,
            _ => SignalChannel::Tactile,
        }
    }

    /// Fertility seasonality (`0.0` continuous -> `1.0` strongly seasonal, `bytes[32..34]`).
    #[inline]
    pub fn fertility_seasonality(&self) -> f32 {
        self.uniform_u16(32)
    }

    /// Gestation / incubation duration in days (`45.0..270.0`, `bytes[34..36]`, scales with investment).
    #[inline]
    pub fn gestation_days(&self) -> f32 {
        45.0 + 225.0 * self.uniform_u16(34)
    }

    /// Offspring investment (`0.0` precocial -> `1.0` highly altricial, `bytes[36..38]`).
    #[inline]
    pub fn offspring_investment(&self) -> f32 {
        self.uniform_u16(36)
    }

    /// Reproductive maturity age in years (`1.5..10.0`, `bytes[38..40]`).
    #[inline]
    pub fn maturity_years(&self) -> f32 {
        1.5 + 8.5 * self.uniform_u16(38)
    }

    /// Dependent-care window in years (0 for precocial -> up to ~55% of maturity for altricial).
    #[inline]
    pub fn dependent_years(&self) -> f32 {
        self.maturity_years() * 0.55 * self.offspring_investment()
    }

    /// Clutch / brood size per birth (`1..=3`, inversely coupled to `offspring_investment`).
    #[inline]
    pub fn clutch_size(&self) -> u8 {
        let inv = self.offspring_investment();
        if inv < 0.25 {
            3
        } else if inv < 0.55 {
            2
        } else {
            1
        }
    }

    /// Social contact polarity (`-1.0` strictly solitary/territorial -> `0.0` indifferent -> `+1.0` contact-seeking, `bytes[40..42]`).
    #[inline]
    pub fn affiliation_polarity(&self) -> f32 {
        let u = self.uniform_u16(40);
        if u < 0.22 {
            // Solitary/territorial spectrum: negative values cause crowding stress rather than isolation stress
            -1.0 + (u / 0.22)
        } else if u < 0.34 {
            0.0
        } else {
            (u - 0.34) / 0.66
        }
    }

    /// Compression-progress curiosity weight (`0.1..1.0`, `bytes[44..46]`).
    #[inline]
    pub fn curiosity_weight(&self) -> f32 {
        0.10 + 0.90 * self.uniform_u16(44)
    }

    /// Neophobia / habituation balance against control seeking (`0.0..1.0`, `bytes[48..50]`).
    #[inline]
    pub fn neophobia_habituation(&self) -> f32 {
        self.uniform_u16(48)
    }

    /// Social imitation strategy (`bytes[52..54]`).
    #[inline]
    pub fn imitation_bias(&self) -> ImitationBias {
        match (self.0[52] as u16 + self.0[53] as u16) % 5 {
            0 => ImitationBias::SoloExplorer,
            1 => ImitationBias::Conformist,
            2 => ImitationBias::SuccessBiased,
            3 => ImitationBias::AntiConformist,
            _ => ImitationBias::SimilarityGated,
        }
    }

    /// ACT-R forgetting exponent (`0.35..0.65`, `bytes[54..56]`).
    #[inline]
    pub fn memory_decay_exp(&self) -> f32 {
        0.35 + 0.30 * self.uniform_u16(54)
    }

    /// Neutral heritable biological scent cue (`bytes[56..64]`).
    #[inline]
    pub fn scent_signature(&self) -> u64 {
        u64::from_le_bytes([
            self.0[56], self.0[57], self.0[58], self.0[59],
            self.0[60], self.0[61], self.0[62], self.0[63],
        ])
    }
}

/// Species-agnostic peer associative model (`<= 64` peers/agent), updated strictly from
/// experienced physical interactions (zero genetic kinship reading, zero economic presets).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TomModel {
    pub occupied: bool,
    pub agent: Option<AgentId>,
    /// Associative interaction valence (`-1.0` aversive -> `+1.0` positive).
    pub valence_ema: f32,
    /// Learned care/proximity attachment (`0.0..1.0`).
    pub attachment: f32,
    /// Learned threat/injury avoidance (`0.0..1.0`).
    pub fear: f32,
    /// Learned pathogen/noxious avoidance (`0.0..1.0`).
    pub avoidance: f32,
    /// Running matter/energy transfer balance (`-1.0..+1.0`).
    pub transfer_balance: f32,
    /// Interaction familiarity / predictability (`0.0..1.0`).
    pub familiarity: f32,
    pub last_seen_tick: u32,
}

/// Update `TomModel` strictly from physical interaction outcomes (zero genome kinship reading).
#[allow(clippy::too_many_arguments)]
pub fn record_social_outcome(
    tom: &mut [TomModel; TOM_CAPACITY],
    other: AgentId,
    d_valence: f32,
    d_attachment: f32,
    d_fear: f32,
    d_avoidance: f32,
    d_transfer: f32,
    d_familiarity: f32,
    now_tick: u32,
) {
    let mut free_idx = None;
    let mut oldest_idx = 0usize;
    let mut oldest_tick = u32::MAX;

    for (i, m) in tom.iter_mut().enumerate() {
        if !m.occupied {
            free_idx = Some(i);
            break;
        }
        if m.agent == Some(other) {
            m.valence_ema = clamp_finite(m.valence_ema + d_valence, -1.0, 1.0);
            m.attachment = clamp_finite(m.attachment + d_attachment, 0.0, 1.0);
            m.fear = clamp_finite(m.fear + d_fear, 0.0, 1.0);
            m.avoidance = clamp_finite(m.avoidance + d_avoidance, 0.0, 1.0);
            m.transfer_balance = clamp_finite(m.transfer_balance + d_transfer, -1.0, 1.0);
            m.familiarity = clamp_finite(m.familiarity + d_familiarity, 0.0, 1.0);
            m.last_seen_tick = now_tick;
            return;
        }
        if m.last_seen_tick < oldest_tick {
            oldest_tick = m.last_seen_tick;
            oldest_idx = i;
        }
    }

    let slot = free_idx.unwrap_or(oldest_idx);
    tom[slot] = TomModel {
        occupied: true,
        agent: Some(other),
        valence_ema: clamp_finite(d_valence, -1.0, 1.0),
        attachment: clamp_finite(d_attachment, 0.0, 1.0),
        fear: clamp_finite(d_fear, 0.0, 1.0),
        avoidance: clamp_finite(d_avoidance, 0.0, 1.0),
        transfer_balance: clamp_finite(d_transfer, -1.0, 1.0),
        familiarity: clamp_finite(d_familiarity, 0.0, 1.0),
        last_seen_tick: now_tick,
    };
}

/// True Turner et al. (1987) Meta-Contrast Ratio (`mean_between / mean_within`) computed
/// via portable POPCNT (`u64::count_ones()`) across the 4 16-bit bands of `ObservableSurface`.
pub fn meta_contrast_salience(self_surf: ObservableSurface, peers: &[ObservableSurface]) -> [f32; 4] {
    if peers.len() < 2 {
        return [0.0; 4];
    }
    let mut ratios = [0.0_f32; 4];
    for band in 0..4 {
        let shift = band * 16;
        let mut dists = [0u32; 16];
        let n = peers.len().min(16);
        let mut sum = 0u32;
        for k in 0..n {
            let d = (((self_surf.0 ^ peers[k].0) >> shift) & 0xFFFF).count_ones();
            dists[k] = d;
            sum += d;
        }
        let mean = (sum as f32) / (n as f32);
        let mut in_sum = 0.0_f32;
        let mut in_cnt = 0.0_f32;
        let mut out_sum = 0.0_f32;
        let mut out_cnt = 0.0_f32;
        for &d in &dists[..n] {
            let df = d as f32;
            if df <= mean {
                in_sum += df;
                in_cnt += 1.0;
            } else {
                out_sum += df;
                out_cnt += 1.0;
            }
        }
        if in_cnt > 0.0 && out_cnt > 0.0 {
            let d_in = in_sum / in_cnt;
            let d_out = out_sum / out_cnt;
            ratios[band] = clamp_finite(d_out / (d_in + 0.5), 0.0, 8.0);
        }
    }
    ratios
}

/// Multi-modal non-telepathic physical signal packet (ZERO internal AST/mind pointers!).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SignalPacket {
    pub sender: AgentId,
    pub channel: SignalChannel,
    pub sender_surface: ObservableSurface,
    pub sender_scent: u64,
    /// Stable arbitrary waveform/display/chemical pattern (`u64`), grounded strictly by listener's own lexicon.
    pub waveform_bits: u64,
    pub dialect: [f32; 8],
    pub arousal: f32,
}

/// Decoding fidelity (`0.05..1.0`) between two 8D signal/dialect vectors using deterministic `libm`.
#[inline]
pub fn dialect_intelligibility(a: &[f32; 8], b: &[f32; 8]) -> f32 {
    let sq_dist: f32 = a.iter().zip(b.iter()).map(|(x, y)| (x - y) * (x - y)).sum();
    clamp_finite(expf(-0.55 * sqrtf(sq_dist)), 0.05, 1.0)
}

/// Drift signal vector `a` gently toward a heard partner vector `b` (listener-only adaptation!).
pub fn drift_dialect(a: &mut [f32; 8], b: &[f32; 8], rate: f32) -> u16 {
    for i in 0..8 {
        a[i] = clamp_finite(a[i] + rate * (b[i] - a[i]), -3.0, 3.0);
    }
    dialect_quantized_u16(a)
}

/// Quantize 8D dialect vector into 16-bit surface band `[16..32]`.
#[inline]
pub fn dialect_quantized_u16(a: &[f32; 8]) -> u16 {
    let hi = ((clamp_finite(a[0], -2.0, 2.0) + 2.0) * 63.0) as u16;
    let lo = ((clamp_finite(a[1], -2.0, 2.0) + 2.0) * 63.0) as u16;
    (hi << 8) | lo
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genome64_spans_solitary_ectotherm_and_diverse_repro_without_variance_collapse() {
        let mut rng = DetRng::new(42, 0, 1);
        let mut solitary_count = 0usize;
        let mut mode_mask = 0u8;
        for i in 0..200u16 {
            let g = Genome64::random(&mut rng, i);
            if g.affiliation_polarity() <= 0.0 {
                solitary_count += 1;
            }
            mode_mask |= 1u8 << (g.repro_mode() as u8);
            assert!(g.basal_kcal_per_day().is_finite() && g.basal_kcal_per_day() > 100.0);
            assert!(g.thermal_pref_c() >= 8.0 && g.thermal_pref_c() <= 38.0);
        }
        assert!(
            solitary_count >= 40,
            "uniform 2-byte decoding must yield realistic solitary/indifferent frequency (~34%), got {solitary_count}/200"
        );
        assert_eq!(mode_mask.count_ones(), 4, "all 4 reproductive modes must appear");
    }

    #[test]
    fn meta_contrast_salience_detects_bimodal_clusters() {
        let me = ObservableSurface::new(0x0000, 0, 0, 0);
        let peers = [
            ObservableSurface::new(0x0001, 0, 0, 0),
            ObservableSurface::new(0x0003, 0, 0, 0),
            ObservableSurface::new(0xFFFF, 0, 0, 0),
            ObservableSurface::new(0xFFFE, 0, 0, 0),
        ];
        let mcr = meta_contrast_salience(me, &peers);
        assert!(mcr[0] > 4.0, "bimodal bio band should have high between/within contrast ratio: {}", mcr[0]);
        assert_eq!(mcr[1], 0.0, "identical dialect band should have zero contrast");
    }
}
