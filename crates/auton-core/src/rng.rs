//! Safe pure-Rust counter-based ChaCha8 PRNG and stateless hash helpers.

use core::fmt;
use serde::{Deserialize, Serialize};

/// Errors returned by [`DetRng`] validation or bounded sampling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RngError {
    /// Deserialized `word_idx` exceeds ChaCha8 block width (`0..=16`).
    InvalidWordIndex { index: u8 },
    /// `gen_range_u32` was called with `upper == 0`.
    ZeroUpperBound,
}

impl fmt::Display for RngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWordIndex { index } => {
                write!(f, "invalid PRNG word index {index} (expected 0..=16)")
            }
            Self::ZeroUpperBound => f.write_str("gen_range_u32 requires upper >= 1"),
        }
    }
}

impl std::error::Error for RngError {}

/// Counter-based ChaCha8 PRNG stream scoped to `(world_seed, tick, domain_id)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetRng {
    key: [u32; 8],
    counter: u64,
    block_words: [u32; 16],
    word_idx: u8,
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] = (state[d] ^ state[a]).rotate_left(16);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_left(12);

    state[a] = state[a].wrapping_add(state[b]);
    state[d] = (state[d] ^ state[a]).rotate_left(8);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_left(7);
}

fn chacha8_block(key: &[u32; 8], counter: u64) -> [u32; 16] {
    let initial: [u32; 16] = [
        0x6170_7865,
        0x3320_646E,
        0x7962_2D32,
        0x6B20_6574,
        key[0],
        key[1],
        key[2],
        key[3],
        key[4],
        key[5],
        key[6],
        key[7],
        counter as u32,
        (counter >> 32) as u32,
        0,
        0,
    ];
    let mut state = initial;
    for _ in 0..4 {
        // Column rounds
        quarter_round(&mut state, 0, 4, 8, 12);
        quarter_round(&mut state, 1, 5, 9, 13);
        quarter_round(&mut state, 2, 6, 10, 14);
        quarter_round(&mut state, 3, 7, 11, 15);
        // Diagonal rounds
        quarter_round(&mut state, 0, 5, 10, 15);
        quarter_round(&mut state, 1, 6, 11, 12);
        quarter_round(&mut state, 2, 7, 8, 13);
        quarter_round(&mut state, 3, 4, 9, 14);
    }
    for i in 0..16 {
        state[i] = state[i].wrapping_add(initial[i]);
    }
    state
}

fn derive_key(world_seed: u64, tick: u64, domain_id: u64) -> [u32; 8] {
    let s0 = splitmix64(world_seed ^ 0xA076_1D64_78BD_642F);
    let s1 = splitmix64(tick ^ s0.rotate_left(17) ^ 0xE703_7ED1_A0B4_28DB);
    let s2 = splitmix64(domain_id ^ s1.rotate_left(29) ^ 0x8EBC_6AF0_9C88_C6E3);
    let mut key = [0u32; 8];
    let mut st = s2;
    for pair in key.as_chunks_mut::<2>().0 {
        st = splitmix64(st ^ s0.rotate_left(13) ^ s1.rotate_left(41));
        pair[0] = st as u32;
        pair[1] = (st >> 32) as u32;
    }
    key
}

impl DetRng {
    /// Creates a new deterministic stream for `(world_seed, tick, domain_id)`.
    pub fn new(world_seed: u64, tick: u64, domain_id: u64) -> Self {
        Self {
            key: derive_key(world_seed, tick, domain_id),
            counter: 0,
            block_words: [0; 16],
            word_idx: 16,
        }
    }

    /// Derives a child stream while advancing `self` (order-dependent).
    pub fn fork(&mut self, sub_domain: u64) -> Self {
        let child = self.derive_child(sub_domain);
        self.counter = self.counter.wrapping_add(1);
        self.word_idx = 16;
        child
    }

    /// Derives a child stream without mutating `self` (order-independent).
    pub fn derive_child(&self, sub_domain: u64) -> Self {
        let k0 = (self.key[0] as u64) | ((self.key[1] as u64) << 32);
        let k1 = (self.key[2] as u64) | ((self.key[3] as u64) << 32);
        let k2 = (self.key[4] as u64) | ((self.key[5] as u64) << 32);
        let k3 = (self.key[6] as u64) | ((self.key[7] as u64) << 32);
        let seed = splitmix64(k0 ^ k1.rotate_left(19) ^ k2.rotate_left(37) ^ k3.rotate_left(53));
        let pos = self.counter ^ ((self.word_idx as u64) << 56);
        Self::new(seed, pos, sub_domain)
    }

    /// Returns the current 64-bit ChaCha8 block counter.
    pub fn counter(&self) -> u64 {
        self.counter
    }

    /// Validates internal invariants (e.g., after deserialization).
    pub fn validate(&self) -> Result<(), RngError> {
        if self.word_idx > 16 {
            return Err(RngError::InvalidWordIndex {
                index: self.word_idx,
            });
        }
        Ok(())
    }

    /// Draws the next uniform `u32`.
    pub fn next_u32(&mut self) -> u32 {
        if self.word_idx >= 16 {
            self.block_words = chacha8_block(&self.key, self.counter);
            self.counter = self.counter.wrapping_add(1);
            self.word_idx = 0;
        }
        let w = self.block_words[self.word_idx as usize];
        self.word_idx += 1;
        w
    }

    /// Draws the next uniform `u64` (little-endian pair of `next_u32`).
    pub fn next_u64(&mut self) -> u64 {
        let lo = self.next_u32() as u64;
        let hi = self.next_u32() as u64;
        lo | (hi << 32)
    }

    /// Draws the next uniform `f32` in `[0.0, 1.0)` using 24 bits of precision.
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u32() >> 8) as f32) * (1.0 / 16_777_216.0)
    }

    /// Draws a uniform integer in `0..upper`, rejecting `upper == 0`.
    pub fn gen_range_u32(&mut self, upper: u32) -> Result<u32, RngError> {
        if upper == 0 {
            return Err(RngError::ZeroUpperBound);
        }
        if upper == 1 {
            return Ok(0);
        }
        let zone = u32::MAX - (u32::MAX % upper);
        loop {
            let r = self.next_u32();
            if r < zone {
                return Ok(r % upper);
            }
        }
    }

    /// Returns `true` with probability `p` (`NaN` / `<= 0.0` -> `false`, `>= 1.0` -> `true`).
    pub fn gen_bool(&mut self, p: f32) -> bool {
        if p.is_nan() || p <= 0.0 {
            return false;
        }
        if p >= 1.0 {
            return true;
        }
        self.next_f32() < p
    }
}

/// Stateless 64-bit hash mixing `(seed, tick, tag)` via `splitmix64`.
pub fn quick_hash(seed: u64, tick: u64, tag: u64) -> u64 {
    let a = splitmix64(seed);
    let b = splitmix64(tick ^ a.rotate_left(17));
    splitmix64(tag ^ b.rotate_left(31))
}

/// Stateless uniform `f32` in `[0.0, 1.0)` derived from `(seed, tick, tag)`.
pub fn fast_unit_f32(seed: u64, tick: u64, tag: u64) -> f32 {
    let h = quick_hash(seed, tick, tag);
    ((h >> 40) as u32 as f32) * (1.0 / 16_777_216.0)
}

/// Extracts a unit float `[0.0, 1.0)` and a `0..8` parameter from a single `splitmix64` hash.
pub fn quick_unit_and_param(seed: u64, tick: u64, tag: u64) -> (f32, u8) {
    let h = quick_hash(seed, tick, tag);
    let u = ((h >> 40) as u32 as f32) * (1.0 / 16_777_216.0);
    let p = (h & 7) as u8;
    (u, p)
}
