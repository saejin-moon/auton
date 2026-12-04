//! Counter-based deterministic ChaCha8 PRNG keyed by `(world_seed, tick, domain_id)`.
//!
//! Eliminates shared mutable RNG state so 4-color Rayon parallelism is bit-for-bit
//! deterministic regardless of OS thread scheduling order.

use serde::{Deserialize, Serialize};

/// Counter-based ChaCha8 PRNG stream for a specific `(world_seed, tick, domain_id)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetRng {
    key: [u32; 8],
    counter: u64,
    block_words: [u32; 16],
    word_idx: usize,
}

impl DetRng {
    /// Create a deterministic stream scoped to `(world_seed, tick, domain_id)`.
    pub fn new(world_seed: u64, tick: u64, domain_id: u64) -> Self {
        let s0 = splitmix64(world_seed ^ 0x9E37_79B9_7F4A_7C15);
        let s1 = splitmix64(tick ^ 0xBF58_476D_1CE4_E5B9);
        let s2 = splitmix64(domain_id ^ 0x94D0_49BB_1331_11EB);
        let s3 = splitmix64(s0 ^ s1.rotate_left(17) ^ s2.rotate_right(13));

        let key = [
            s0 as u32,
            (s0 >> 32) as u32,
            s1 as u32,
            (s1 >> 32) as u32,
            s2 as u32,
            (s2 >> 32) as u32,
            s3 as u32,
            (s3 >> 32) as u32,
        ];

        Self {
            key,
            counter: 0,
            block_words: [0; 16],
            word_idx: 16,
        }
    }

    /// Derive an independent deterministic sub-stream from the current state.
    pub fn fork(&mut self, sub_domain: u64) -> Self {
        let seed = self.next_u64();
        Self::new(seed, self.counter, sub_domain)
    }

    /// Draw the next deterministic `u32`.
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        if self.word_idx >= 16 {
            self.refill();
        }
        let w = self.block_words[self.word_idx];
        self.word_idx += 1;
        w
    }

    /// Draw the next deterministic `u64`.
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let lo = self.next_u32() as u64;
        let hi = self.next_u32() as u64;
        lo | (hi << 32)
    }

    /// Uniform `f32` in `[0.0, 1.0)`.
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        // Use top 24 bits for exact IEEE-754 mantissa precision.
        let bits = self.next_u32() >> 8;
        (bits as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    /// Uniform `u32` in `0..upper` (unbiased Lemire fast-range).
    #[inline]
    pub fn gen_range_u32(&mut self, upper: u32) -> u32 {
        if upper <= 1 {
            return 0;
        }
        let mut x = self.next_u32();
        let mut m = (x as u64) * (upper as u64);
        let mut l = m as u32;
        if l < upper {
            let t = upper.wrapping_neg() % upper;
            while l < t {
                x = self.next_u32();
                m = (x as u64) * (upper as u64);
                l = m as u32;
            }
        }
        (m >> 32) as u32
    }

    /// Bernoulli trial returning `true` with probability `p` clamped to `[0.0, 1.0]`.
    #[inline]
    pub fn gen_bool(&mut self, p: f32) -> bool {
        if !p.is_finite() || p <= 0.0 {
            false
        } else if p >= 1.0 {
            true
        } else {
            self.next_f32() < p
        }
    }

    fn refill(&mut self) {
        self.block_words = chacha8_block(&self.key, self.counter);
        self.counter = self.counter.wrapping_add(1);
        self.word_idx = 0;
    }
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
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
    const CONSTANTS: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];
    let init = [
        CONSTANTS[0],
        CONSTANTS[1],
        CONSTANTS[2],
        CONSTANTS[3],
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
    let mut state = init;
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
        state[i] = state[i].wrapping_add(init[i]);
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn determinism_identical_streams() {
        let mut a = DetRng::new(42, 100, 7);
        let mut b = DetRng::new(42, 100, 7);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn domain_separation() {
        let mut a = DetRng::new(42, 100, 7);
        let mut b = DetRng::new(42, 100, 8);
        assert_ne!(a.next_u64(), b.next_u64());
    }
}
