# `auton-core` Clean-Slate Specification (Stage 0B)

- **Scope**: `/home/moose/git/auton/crates/auton-core`
- **Legacy reference (read-only)**: `/home/moose/git/auton/legacy_ref/auton-core`
- **Compatibility mode**: `clean-slate`
- **Public facade stub**: [lib.rs](file:///home/moose/git/auton/crates/auton-core/src/lib.rs)

---

## 1. Extracted Domain Concepts & Public Surface

`auton-core` provides six deterministic foundation modules with no global mutable state and no implicit I/O:

1. **`time` — Deterministic Simulation Clock**
   - Constants: `MINUTES_PER_TICK = 10`, `TICKS_PER_HOUR = 6`, `TICKS_PER_DAY = 144`, `DAYS_PER_YEAR = 365`, `TICKS_PER_YEAR = 52_560`.
   - `Tick(u64)`: monotonic tick counter (`Tick::ZERO`, `Tick::MAX`).
   - Transitions: `checked_next`, `saturating_next`, `checked_add` (eliminating unchecked `+ 1` overflow/panic).
   - Queries: `is_hour_boundary`, `is_day_boundary`, `is_year_boundary`, `year`, `day_of_year` (`0..365`), `tick_of_day` (`0..144`).

2. **`ids` — Typed Generational Handles & Slot Pool**
   - Marker types: `AgentMarker`, `ItemMarker`, `ChunkMarker`, `AssemblyMarker`.
   - `GenId<T>`: `(index: u32, generation: NonZeroU32)` with `PhantomData<fn() -> T>`, guaranteeing niche optimization `size_of::<Option<GenId<T>>>() == 8`.
   - Packing: `to_u64()` encodes `(generation << 32) | index` for hashing and RNG domain separation.
   - `SlotPool<M, T>` *(renamed from legacy `SoaPool`, which is actually an AoS slot table)*:
     - `insert` returns `Result<GenId<M>, PoolError>` (guards against `u32::MAX` index overflow).
     - `remove` returns `Result<Option<T>, PoolError>`. Returning `Err(PoolError::GenerationExhausted { index })` when a live slot is at `generation == u32::MAX` leaves the slot unchanged (no ABA stale-ID aliasing, no silent data loss).
     - `validate` checks deserialized structural invariants (`live_count`, `free_list` bounds & uniqueness, non-zero generations).
     - Named iterators `Iter<'a, M, T>` and `IterMut<'a, M, T>` yield `(GenId<M>, &T)` / `(GenId<M>, &mut T)` in ascending slot-index order.

3. **`math` — Deterministic `f32` Primitives**
   - Workspace build enforces `-C llvm-args=-fp-contract=off` (and `target-cpu=x86-64-v3` on `x86_64-unknown-linux-gnu`) to prevent FMA contraction drift.
   - `sanitize_f32(x, fallback)` canonicalizes `NaN`, `±Inf`, and `-0.0` (to `+0.0`).
   - `clamp_finite(x, lo, hi)` clamps finite values without `NaN` propagation.
   - `lnf_u16(k)` computes `ln(max(k, 1))` (internal lookup optimization replaces public exposure of raw `LN_INT_64` table).
   - Pure-Rust deterministic `expf`, `exp2f_det`, `lnf`; `libm`-backed `sinf`, `cosf`, `atan2f`, `ln_1pf`, `powf`, `cbrtf`; hardware `sqrtf` (`>= 0.0` only).
   - Checked fallible variants: `checked_lnf`, `checked_ln_1pf`, `checked_sqrtf`, and `checked_powf` return `Option<f32>` (`None` on out-of-domain or non-finite inputs/outputs) alongside the total `0.0`-fallback functions.

4. **`rng` — Counter-Based Keyed PRNG (100% Safe Pure Rust)**
   - `DetRng`: 100% safe pure-Rust ChaCha8 counter-based stream keyed from `(world_seed, tick, domain_id)` (legacy `unsafe` SSE2 intrinsics dropped; no `[high-assurance]` tag needed). Historical replay parity with legacy `splitmix64`/ChaCha8 constants is NOT required—only strict determinism across calls and platforms with fixed constants.
   - Uses `word_idx: u8` instead of `usize` for compact, platform-independent serialization.
   - Provides both `fork(&mut self, sub_domain)` (stream-advancing fork) and `derive_child(&self, sub_domain)` (order-independent, non-mutating derivation).
   - `gen_range_u32(upper)` returns `Result<u32, RngError>`, rejecting `upper == 0` instead of silently returning `0`.
   - `gen_bool(p)` treats non-finite or `p <= 0.0` as `false`, `p >= 1.0` as `true`, otherwise `next_f32() < p`.
   - Stateless mixing helpers: `quick_hash`, `fast_unit_f32`, `quick_unit_and_param`.

5. **`config` — Simulation, Ablation, and Scale Configuration**
   - `ScaleConfig`: `tile_meters: f32` (default `4.0`), `chunk_size: u16` (default `32`), `max_move_tiles_per_tick: u16` (default `16`).
   - `AblationConfig`: 10 boolean counterfactual toggles (`ablate_empowerment`, `ablate_curiosity`, `ablate_grammar`, `ablate_signals`, `ablate_imitation`, `ablate_tom`, `ablate_affiliation`, `ablate_pathogens`, `ablate_passes`, `ablate_beacon`).
   - `ProfileKind`: `ResearchSweep | PersistentWorld`.
   - `ProfileConfig`: world seed, grid dimensions, `disable_chronicle_db`, `scale`, `ablations`, plus `validate(&self) -> Result<(), ConfigError>`.

6. **`snapshot` — Canonical Snapshot Framing & State Hashing (`v2` only)**
   - Framing constants: `SNAPSHOT_MAGIC = *b"AUTON001"`, `SNAPSHOT_SCHEMA_VERSION = 2` (no legacy `v1` decoder).
   - Framed layout: `[8-byte magic][4-byte LE schema_version][32-byte payload BLAKE3 digest][zstd-compressed bincode payload]`.
   - Stream-level `encode_snapshot` / `decode_snapshot` decoupled from filesystem I/O for deterministic unit/property testing.
   - `save_snapshot` performs atomic write-to-temp + `sync_all` + `rename` + parent-directory sync (no global `AtomicU64` sequence counter).
   - `load_snapshot_with_limits` enforces `SnapshotLimits::max_decompressed_bytes` (default `1 GiB`), verifies the BLAKE3 digest, and rejects trailing uncompressed bytes.
   - `state_hash<T: Serialize>(state)` computes the canonical `blake3::Hash` of `bincode`-encoded `state`.
   - Structured `SnapshotError` variants replace untyped `InvalidHeader(String)`.

---

## 2. Legacy Hazards & Defects Found in `legacy_ref/auton-core`

| Module | File | Hazard | Severity |
| --- | --- | --- | --- |
| `rng` | `rng.rs` | `unsafe fn chacha8_block_sse2` uses x86_64 SSE2 intrinsics and raw pointer casts (`as *mut __m128i`, `.add(4/8/12)`) without formal/sanitizer check | High |
| `rng` | `rng.rs` | `DetRng::fork(&mut self, ..)` mutates `self` and mixes `self.counter`, creating implicit ordering dependencies across callers | Medium |
| `rng` | `rng.rs` | `DetRng::refill` uses silent `self.counter.wrapping_add(1)` on `u64` | Low |
| `rng` | `rng.rs` | `DetRng::gen_range_u32(0)` silently returns `0` instead of signaling invalid bound | Medium |
| `rng` | `rng.rs` | `DetRng::word_idx` is `usize` (platform width) and unvalidated after deserialization | Low |
| `ids` | `ids.rs` | `GenId::new(index, 0)` silently coerces generation `0` to `1` (with `unreachable!()` branch), hiding invalid inputs | Medium |
| `ids` | `ids.rs` | `SoaPool::insert` casts `self.slots.len() as u32` without bounds checking, silently truncating and corrupting slot `0` above `u32::MAX` | High |
| `ids` | `ids.rs` | `SoaPool::remove` does `slot.generation.wrapping_add(1).max(1)`, allowing ABA stale-ID aliasing after `u32::MAX` removals | High |
| `ids` | `ids.rs` | `SoaPool` has no post-deserialization invariant check (`live_count`, duplicate/OOB `free_list`, zero generation) | High |
| `ids` | `ids.rs` | `SoaPool` is misnamed (it is AoS `Vec<Slot<T>>`, not SoA) | Low |
| `ids` | `ids.rs` | `live_count += 1` / `-= 1` uses unchecked arithmetic | Low |
| `time` | `time.rs` | `Tick::next` does unchecked `self.0 + 1` (panic in debug, silent wrap in release at `u64::MAX`) | Medium |
| `math` | `math.rs` | `sanitize_f32(x, fallback)` returns `fallback` unsanitized if `fallback` is `NaN`, `±Inf`, or `-0.0` | Medium |
| `math` | `math.rs` | `clamp_finite(x, lo, hi)` does not handle `lo > hi` or non-finite `lo`/`hi` | Medium |
| `math` | `math.rs` | `lnf`, `ln_1pf`, `powf`, `sqrtf` silently return `0.0` for out-of-domain or non-finite inputs | Medium |
| `math` | `math.rs` | `expf`/`exp2f_det` compute IEEE exponent bits via `((ki + 127) as u32) << 23`, safe only under the exact `[-80, 80]` / `[-120, 120]` clamps | Low |
| `config` | `config.rs` | Invariant `max_move_tiles_per_tick <= 16` is only a doc comment; never validated | High |
| `config` | `config.rs` | No validation for `tile_meters` (`<= 0`, `NaN`, `Inf`), `chunk_size == 0`, or zero grid dimensions | Medium |
| `snapshot` | `snapshot.rs` | Global mutable state: `static TMP_SEQ: AtomicU64` for temp filenames | Medium |
| `snapshot` | `snapshot.rs` | Swallowed cleanup errors: `let _ = std::fs::remove_file(&tmp_path)` | Medium |
| `snapshot` | `snapshot.rs` | No BLAKE3 payload integrity checksum in snapshot framing | High |
| `snapshot` | `snapshot.rs` | No decompression size cap or bounded `bincode` deserialization (OOM / decompression bomb risk with `panic = "abort"` in release) | High |
| `snapshot` | `snapshot.rs` | No trailing-byte rejection on decompressed stream | Medium |
| `snapshot` | `snapshot.rs` | Missing parent-directory fsync after `rename` (POSIX crash-safety gap) | Medium |
| `snapshot` | `snapshot.rs` | Untyped `SnapshotError::InvalidHeader(String)` merges magic, version, and truncation failures | Low |
| `snapshot` | `snapshot.rs` | `.to_str().unwrap_or("snapshot")` silently collapses non-UTF-8 filenames during temp file naming | Low |
| `snapshot` | `snapshot.rs` | Test `roundtrip_hash` uses process-global temp path (not thread-unique) and ignores deletion errors | Low |

**Dead / Obsolete Code Paths**: None strictly unused inside `auton-core` itself; however `LN_INT_64` is an implementation lookup cache leaking into the public API, and `SoaPool` is misnamed relative to its actual layout.

---

## 3. Whitelisted Differential Oracles (for Stage 1B PBT)

The following pure functions in `legacy_ref/auton-core/` may be referenced **read-only** as temporary differential oracles during Stage 1B property-based testing:

- `/home/moose/git/auton/legacy_ref/auton-core/src/math.rs`:
  - `expf`
  - `exp2f_det`
  - `lnf`

*(PRNG legacy constants are intentionally not whitelisted—`DetRng` and hash helpers only require fixed-constant self-determinism in safe pure Rust.)*

---

## 4. Quantitative Invariants & Regression Floor

1. **Clock (`time`)**:
   - `TICKS_PER_DAY == 144`, `TICKS_PER_HOUR == 6`, `TICKS_PER_YEAR == 52_560`.
   - `Tick(u64::MAX).checked_next() == Err(TimeError::Overflow)`.
   - `Tick(u64::MAX).saturating_next() == Tick(u64::MAX)`.
   - For all `t`: `t.tick_of_day() < TICKS_PER_DAY`, `t.day_of_year() < DAYS_PER_YEAR`, and `t.year() * TICKS_PER_YEAR + t.day_of_year() * TICKS_PER_DAY + t.tick_of_day() == t.get()`.

2. **Generational IDs & Pool (`ids`)**:
   - `core::mem::size_of::<Option<GenId<AgentMarker>>>() == 8`.
   - `GenId::try_new(idx, 0) == Err(PoolError::ZeroGeneration)`.
   - Removing `id` invalidates all subsequent `get(id)`, `get_mut(id)`, and `remove(id)` calls even after the slot index is reused.
   - Removing a live slot at `generation == u32::MAX` returns `Err(PoolError::GenerationExhausted { index })` and leaves the slot unchanged.
   - `SlotPool::iter()` yields live entries in strictly ascending `index` order.
   - `SlotPool::validate()` rejects desynced `live_count`, duplicate or out-of-bounds `free_list` entries, and `generation == 0` slots.

3. **Deterministic Math (`math`)**:
   - Bit-exactness: for every finite `x`, `sanitize_f32(x, fb).to_bits()` never equals `(-0.0f32).to_bits()` (`0x8000_0000`).
   - Output of every public function in `math` is finite and never `-0.0` for all `f32` inputs including `NaN`, `+Inf`, `-Inf`, `-0.0`, and subnormals.
   - `expf(0.0) == 1.0`, `exp2f_det(0.0) == 1.0`, `lnf(1.0) == 0.0`, `sqrtf(9.0) == 3.0`.
   - Relative error floor vs `libm::expf`: `< 2e-6` for `x in [-20.0, 20.0]` (step `0.05`).
   - Absolute error floor vs `libm::logf`: `< 1e-5` for `x in [0.037, 18.5]`.
   - `lnf` handles all positive subnormal `f32` inputs without producing `NaN` or `Inf`.
   - Checked variants: `checked_lnf(x)` is `None` for `x <= 0.0` or non-finite; `checked_ln_1pf(x)` is `None` for `x <= -1.0` or non-finite; `checked_sqrtf(x)` is `None` for `x < 0.0` or non-finite; `checked_powf(b, e)` is `None` if `b`, `e`, or the result is non-finite.

4. **Deterministic PRNG (`rng`)**:
   - Same `(world_seed, tick, domain_id)` produces bit-exact identical sequences across calls and platforms (100% safe pure Rust, zero `unsafe`).
   - Changing any single bit of `world_seed`, `tick`, or `domain_id` changes the output stream (domain separation).
   - `next_f32()` and `fast_unit_f32()` always satisfy `0.0 <= v && v < 1.0` and are finite.
   - `quick_unit_and_param()` returns `(u, p)` with `0.0 <= u < 1.0` and `p < 8`.
   - `gen_range_u32(0) == Err(RngError::ZeroUpperBound)`; for `upper >= 1`, result is strictly `< upper`.
   - `gen_bool(f32::NAN) == false`, `gen_bool(-1.0) == false`, `gen_bool(0.0) == false`, `gen_bool(1.0) == true`, `gen_bool(f32::INFINITY) == true`.
   - `derive_child(sub)` does not mutate `self` and returns identical streams regardless of prior calls to `derive_child`.

5. **Config (`config`)**:
   - `ScaleConfig::default()` passes `validate()`.
   - `validate()` rejects `tile_meters <= 0.0` or non-finite, `chunk_size < 2`, `max_move_tiles_per_tick > 16.min(chunk_size / 2)`, and `grid_width == 0 || grid_height == 0`.

6. **Snapshots (`snapshot`)**:
   - Round-trip `encode_snapshot` -> `decode_snapshot` preserves equality and `state_hash`.
   - Rejects empty payload, truncated header (`< 44` bytes), wrong magic, wrong schema version, single-bit flip anywhere in header or compressed payload (`ChecksumMismatch` / `Io`), payload exceeding `SnapshotLimits::max_decompressed_bytes`, and trailing uncompressed bytes (`TrailingBytes`).
   - Failed `save_snapshot` leaves no partial destination file and removes the temporary file (or reports `CleanupFailed` without swallowing).

---

## 5. Hostile Critic Audit (Phase 2)

Edge cases audited and reflected in the stub contracts:

- **Numeric edges**: `Tick(u64::MAX)` overflow; `GenId` `generation == 0` and `u32::MAX` wraparound; `SlotPool` `len == u32::MAX`; `gen_range_u32(0)` and `gen_range_u32(1)`; `f32::NAN`, `±f32::INFINITY`, `-0.0`, and subnormals across all `math` functions and `gen_bool`; `sanitize_f32` when `fallback` itself is non-finite or `-0.0`; `clamp_finite` when `lo > hi` or bounds are non-finite.
- **Snapshot edges**: 0-byte file, partial magic (1–7 bytes), partial version (8–11 bytes), partial hash (12–43 bytes), valid header + empty zstd stream, corrupted zstd frame, valid zstd frame with bit-flipped payload, decompression bomb exceeding `max_decompressed_bytes`, trailing bytes after valid `bincode` object, out-of-range `zstd_level`, non-UTF-8 file paths.
- **Concurrency & ordering**: Removed global `TMP_SEQ` atomic; added non-mutating `DetRng::derive_child`; ensured `SlotPool::iter` is index-ordered.
- **Error path completeness**: All fallible boundaries return typed errors (`TimeError`, `PoolError`, `RngError`, `ConfigError`, `SnapshotError`) instead of panicking or silently coercing.

---

## 6. Ratified Decisions (Resolved Open Questions)

1. **Snapshot format:** `SNAPSHOT_SCHEMA_VERSION = 2` (with embedded 32-byte BLAKE3 checksum) **only** — no legacy `v1` decoder.
2. **`DetRng` implementation:** **Drop** `unsafe` SSE2 intrinsics; implement in 100% safe pure-Rust ChaCha8 (no `[high-assurance]` Stage 4 gate required for `auton-core`).
3. **`SlotPool::remove` on `generation == u32::MAX`:** Return **`Result<Option<T>, PoolError>`** (`Err(PoolError::GenerationExhausted { index })`), leaving the slot unchanged on error.
4. **Legacy PRNG bit-exactness:** **Not required** — deterministic fixed constants are sufficient; no parity obligation with `legacy_ref/auton-core/src/rng.rs`.
5. **`math` domain error semantics:** Provide **`Option<f32>` checked variants** (`checked_lnf`, `checked_ln_1pf`, `checked_sqrtf`, `checked_powf`) alongside the total `0.0`-fallback functions.
6. **`ScaleConfig` halo limit:** Enforce **both** `max_move_tiles_per_tick <= 16` and `max_move_tiles_per_tick <= chunk_size / 2` (i.e., `<= 16.min(chunk_size / 2)`), requiring `chunk_size >= 2`.
