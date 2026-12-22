# `auton-mind` Clean-Slate Specification (Stage 0B)

- **Scope**: `/home/moose/git/auton/crates/auton-mind`
- **Legacy reference (read-only)**: `/home/moose/git/auton/legacy_ref/auton-mind`
- **Compatibility mode**: `clean-slate`
- **Public facade stub**: [lib.rs](file:///home/moose/git/auton/crates/auton-mind/src/lib.rs)
- **Foundation contract**: [SPEC.md](file:///home/moose/git/auton/SPEC.md) (`auton-core`)

---

## 1. Extracted Domain Concepts, Byte-Layout Invariants & Public Surface

`auton-mind` provides hot/cold cache-conscious agent state, tiered slab storage, episodic memory (ACT-R), quantized set-associative forward model (empowerment + curiosity/learning progress), bounded recursive grammar ASTs & lexicon, typed motor options & imitation, genome/phenotype decoding, Theory-of-Mind (ToM) peer tables, dialect/meta-contrast social primitives, and adaptive wakeup timing wheels. Zero `unsafe` code, zero global mutable state, zero implicit I/O.

### `auton-core` Alignment (`clean-slate`)
- Uses `auton_core::ids::{AgentMarker, GenId}` (`pub type AgentId = GenId<AgentMarker>;`) — removes legacy `AgentId::new(0, 1)` and direct `.index` field access.
- Uses `auton_core::math::{clamp_finite, lnf_u16, ...}` — drops removed public `LN_INT_64`.
- Uses `auton_core::rng::{DetRng, RngError}` — propagates `Result` from `gen_range_u32`.

### Byte-Layout Invariants (`#[repr(C)]`, zero hidden padding)

| Type | Size | Align | Packed Field Layout |
| --- | --- | --- | --- |
| `ObservableSurface` | `8 B` | `8` | `[0..16 bio \| 16..32 dialect \| 32..48 carried \| 48..64 posture]`; posture packs `juvenile:1 \| hungry:1 \| injured:1 \| repro_display:1 \| mating_cue:3` |
| `HotAgentState` | `64 B` | `8` | Single cache line: `id: AgentId (8)`, `surface (8)`, `age_ticks/next_decision_tick/last_vital_tick: u32×3 (12)`, `energy_kcal/z: f32×2 (8)`, `x/y/active_option: u16×3 (6)`, 9 quantized vitals (`hydration_q..gestation_q`, 18), `option_cursor/sleep_ticks/flags/_pad: u8×4 (4)` |
| `SlabHandle` | `4 B` | `4` | `bits[30..32] = tier (0..=3)`, `bits[0..30] = slot index`, `u32::MAX = NULL` (reserved; cannot be allocated as tier 3, index `0x3FFF_FFFF`) |
| `Episode` | `16 B` | `4` | `tick: u32`, `target_cue: u32`, `location: ChunkTile(u16, u16)`, `homeo_q: i16` (scale 2048), `err_q: u8` (scale 32), `meta: u8` (`occupied:1 \| access_tier:3 \| motor_prim:4`) |
| `ForwardTransition` | `20 B` | `4` | `ctx_hash: u32`, `next_ctx_hash: u32`, `last_tick: u32`, `expected_q: i16` (scale 2048), `access_count: u16`, `err_q: u8` (scale 64), `prev_err_q: u8` (scale 64), `action_id: u8`, `occ_bucket: u8` (`occupied:1 \| next_bucket:6`) |
| `LexiconEntry` | `16 B` | `8` | `symbol_bits: u64`, `last_tick: u32`, `uses: u16`, `expr_idx: u8`, `conf_occ: u8` (`occupied:1 \| conf:7`) |
| `OptionStep` | `2 B` | `1` | `prim_param: u8` (`prim:4 \| param:4`), `cond_expr: u8` (`0` = unconditional; AST slot `0` reserved `Empty`) |
| `TypedOption` | `32 B` | `4` | `init_mask: u32`, `term_mask: u32`, `steps: [OptionStep; 8]`, `reward_q: i16` (scale 1024), `uses: u16`, `len_distinct: u8` (`len:4 \| distinct:4`), `max_gas: u8`, `macro_ticks: u8`, `flags: u8` (`occupied:1 \| compiled_macro:1`) |
| `TomModel` | `20 B` | `4` | `agent: Option<AgentId> (8)`, `last_seen_tick: u32`, `valence_q: i8`, `attachment_q: u8`, `fear_q: u8`, `avoidance_q: u8`, `transfer_q: i8`, `familiarity_q: u8`, `occupied: bool`, `_pad: u8` |
| `Genome64` | `64 B` | `1` | Fixed `[u8; 64]` byte vector encoding bio phenotype, mass, metabolism, immune bytes `[8..16]`, thermal `[16..22]`, collective `[22..24]`, senescence `[24..28]`, circadian `[28..30]`, signal `[30]`, repro/life-history `[32..40]`, affiliation `[40..42]`, curiosity `[44..46]`, neophobia `[48..50]`, imitation `[52..54]`, memory decay `[54..56]`, scent `[56..64]` |

### Modules & Core Domain Rules

1. **`slab` — Tiered Contiguous Slab Arenas (`SlabHandle`, `TierPool`, `MindSlab`, `AgentHandles`)**
   - 4-tier fixed-width pools (`N0 < N1 < N2 < N3`):
     - `episodes`: `(16, 64, 256, 512)`
     - `forward`: `(16, 64, 256, 512)`
     - `options`: `(8, 24, 48, 64)`
     - `grammar`: `(16, 64, 128, 256)`
     - `lexicon`: `(16, 48, 96, 128)`
     - `toms`: `(8, 16, 32, 64)`
   - Checked API: `try_new`, `alloc`, `free`, `slice`, `slice_mut`, `promote`, `demote_keep_tail`, `import_slice`, `validate` — all returning `Result<_, SlabError>` instead of panicking or silently ignoring invalid/double-freed handles.
   - `AgentHandles` named struct replaces positional `[SlabHandle; 6]` for `MindSlab::free_agent`.
   - `MindSlab::demote_dormant` shrinks dormant `episodes` and `forward` slabs to tier 0 and **MUST rehash `forward` transitions** when shrinking `forward` (legacy bug: `demote_keep_tail` broke set-associative hash slots).

2. **`arena` — Cache-Line Hot State & Mind Header (`ObservableSurface`, `HotAgentState`, `AgentMind`)**
   - Flags: `HOT_FLAG_ALIVE`, `HOT_FLAG_HELD_ITEM`, `HOT_FLAG_MOUNTED` (mask `0x07`).
   - Quantized vitals accessors clamp finite inputs into `[0, 1]` (`u16`) or `[-300, 300] °C` (`i16`).
   - `energy_kcal`, `z`, `dialect_vec`, `recent_cp_ema` validated as finite and non-negative-zero (`validate(&self) -> Result<(), ArenaError>`).
   - `AgentMind` holds `Genome64`, `dialect_vec`, `recent_ext_trace`, `opt_mask`, `tom_bloom`, 6 named `SlabHandle` fields, cached salient `ChunkTile`s, `last_ctx_hash`, `recent_cp_ema`, goal chunk coords, high-water marks, `lex_len`, `recent_trace_len`, and `#[serde(skip)] pheno: CachedPhenotype`.

3. **`belief` — Episodic Memory & ACT-R Eviction (`ChunkTile`, `Episode`, `EPISODE_CAPACITY = 512`)**
   - Episodes with non-finite or `< 0.05` salience (`|homeo_delta| + |prediction_error|`) are ignored without mutating salient caches.
   - High-salience caches track strongest positive (`homeo_q > 245`) and negative (`homeo_q < -245`) locations in `O(1)`.
   - When full, runs `O(1)` `K=8` deterministic ACT-R tournament eviction:
     `A = max(ln(n) - ln(1 - d) - d * ln(life), -13.815511) + 1.5 * clamp(valence_abs, 0, 10)`.
   - Uses `auton_core::math::lnf_u16` (no public `LN_INT_64`).

4. **`empowerment` — Set-Associative Forward Model, Empowerment & Curiosity (`ForwardTransition`, `FORWARD_MODEL_CAPACITY = 512`)**
   - `quantize_external_scene` packs external-only bits `[0..16]`; `quantize_context_and_external` returns `(full_ctx_31b, ext_low16)`.
   - Dynamic set-associative geometry: `16 -> (4, 4)`, `64 -> (8, 8)`, `256 -> (32, 8)`, `512 -> (64, 8)`. Rejects non-canonical slice lengths via `EmpowermentError::InvalidGeometry`.
   - `outcome_bucket(post_ctx_hash)` maps `post_ctx_hash` into `0..64` via golden-ratio mixing.
   - Empowerment `E = ln(|{b : err_ema < 0.75}|)` (0 when `ablate_empowerment == true`).
   - Curiosity / learning progress `CP = max(prev_err_ema - err_ema, 0)` (0 when `ablate_curiosity == true`).
   - `rehash_forward_slice` returns count of dropped transitions on set overflow instead of silently discarding them.

5. **`grammar` — Bounded Recursive ASTs & Lexicon (`PeerPattern`, `ExprNode`, `LexiconEntry`, `GRAMMAR_CAPACITY = 256`, `LEXICON_CAPACITY = 128`)**
   - Slot `0` is permanently reserved as `ExprNode::Empty`.
   - `intern_expr_slice` deduplicates existing nodes, inserts into first empty slot, signals promotion when `< GRAMMAR_CAPACITY`, or evicts an unreferenced slot (tracking referenced children in a 256-bit bitmap) without creating dangling references.
   - `bind_lexicon_slice` reinforces existing `(symbol_bits, expr_idx)` pairs, inserts up to capacity, signals promotion when `< LEXICON_CAPACITY`, or runs `K=8` tournament eviction scored by `confidence + 0.05 * uses`.
   - `decode_symbol` matches received `symbol_bits` within Hamming distance `<= 4` and confidence `>= 0.20` (returns `None` if `ablate_signals || ablate_grammar`).
   - `eval_expr_pred` and `extract_expr_motor` enforce strict recursion bound `depth < 8`.

6. **`options` — Typed Motor Options & External Imitation (`MotorPrim`, `OptionStep`, `TypedOption`, `ObservedMotorTrace`, `OPTION_CAPACITY = 64`, `MAX_OPTION_STEPS = 8`)**
   - 16 `MotorPrim` variants (`0..=15`); `try_from_u8` rejects `>= 16` instead of wrapping `% 16`.
   - `TypedOption::mutate` returns `Result<(), OptionError>` (propagating `RngError` from `DetRng`).
   - `imitate_observed_slice` strips internal `cond_expr` (sets `0`), collapses consecutive duplicate non-`Move` primitives, deduplicates existing options (marking `compiled_macro` at `uses >= 4`), returns `None` when `ablate_imitation == true`.

7. **`social` — Genome, Phenotype, ToM, Meta-Contrast & Dialect (`Genome64`, `CachedPhenotype`, `TomModel`, `SignalPacket`, `TOM_CAPACITY = 64`)**
   - `Genome64`: `random`, `recombine`, `clone_with_mutation` propagate `RngError`.
   - `TomModel`: 4-way set-associative hash table indexed by `id.index()` with 64-bit `tom_bloom` filter; rejects invalid slice lengths (must be a power-of-two multiple of 4).
   - `meta_contrast_salience`: computes Meta-Contrast Ratio across the four 16-bit bands of `ObservableSurface` via POPCNT distances (`in` vs `out` split on mean distance, clamped `[0, 8]`).
   - `dialect_intelligibility`: `clamp(exp(-0.55 * sqrt(sq_dist)), 0.05, 1.0)` (short-circuits to `0.05` when `sq_dist > 29.67`).
   - `drift_dialect` clamps vectors and rejects non-finite `rate`; `dialect_quantized_u16` encodes dims `0..2`.

8. **`wheel` — Adaptive Wakeup Timing Wheels (`TimingWheel`, `LocalWheel`)**
   - `TimingWheel`: `(target_tick: u64, AgentId)` buckets; `new(0)` returns `Err(WheelError::ZeroHorizon)`.
   - `LocalWheel`: `(target_tick_lo: u32, slot: u32)` buckets with half-range wraparound comparison (`< u32::MAX / 2`).
   - `validate(&self) -> Result<(), WheelError>` rejects empty `buckets` after deserialization (preventing `% 0` panic).
   - Both document past-due scheduling behavior and expose deterministic sorted drain output.

---

## 2. Legacy Hazards & Defects Found in `legacy_ref/auton-mind`

| Module | File | Hazard | Severity |
| --- | --- | --- | --- |
| `slab` | `slab.rs` | `TierPool::free` has no double-free, bounds, or live-slot check; corrupts free list and aliases two agents onto the same slab | Critical |
| `slab` | `slab.rs` | `SlabHandle` has no generation counter — freed/reused slots silently alias stale handles | High |
| `slab` | `slab.rs` | `MindSlab::demote_dormant` copies the tail of `ForwardTransition` into tier-0 `(4, 4)` geometry **without rehashing**, corrupting hash lookups | Critical |
| `slab` | `slab.rs` | `TierPool::slice` / `slice_mut` directly index tier `Vec`s — panic/abort on out-of-bounds or stale handles | High |
| `slab` | `slab.rs` | `SlabHandle::new(tier, idx)` silently masks `idx & 0x3FFF_FFFF`, never validates `tier <= 3`, and collides `(3, 0x3FFF_FFFF)` with `SlabHandle::NULL` | High |
| `slab` | `slab.rs` | `TierPool::alloc` casts `len() as u32` without bounds check against `0x3FFF_FFFF` | High |
| `slab` | `slab.rs` | `TierPool::import_slice` silently truncates slices longer than `N3` | Medium |
| `slab` | `slab.rs` | `vec_arr_serde` allocates a `Vec<T>` per slab with no size cap and no post-deserialization `free0..free3` validation | High |
| `slab` | `slab.rs` | `MindSlab::free_agent([SlabHandle; 6])` relies on error-prone positional handle order | Low |
| `empowerment` | `empowerment.rs` | `fm_geom` maps non-canonical slice lengths (e.g., `1..=15`, `17..=63`, `65..=255`) to fixed `(sets, ways)`, causing OOB slice panics | High |
| `empowerment` | `empowerment.rs` | `rehash_forward_slice` silently drops overflowing transitions and allocates a heap `Vec` | Medium |
| `empowerment` | `empowerment.rs` | `query_context_model` includes `action_id >= 16` in empowerment `reachable_bits` while silently omitting it from `preds[16]` | Low |
| `empowerment` | `empowerment.rs` | Uses removed `auton_core::math::LN_INT_64` | High |
| `belief` | `belief.rs` | Uses removed `auton_core::math::LN_INT_64` | High |
| `belief` | `belief.rs` | `record_episode_slice` mutates `salient_pos`/`salient_neg` before checking `episodes.is_empty()` | Medium |
| `belief` | `belief.rs` | `Episode::access_count` maps both tier 6 (`1<<6`) and tier 7 (`1<<7` clamped) to `64` | Low |
| `grammar` | `grammar.rs` | `node_hash(ExprNode::ExpectOther { .. })` ignores `pattern` | Low |
| `grammar` | `grammar.rs` | `intern_expr_slice` silently returns `(0, false)` when all 255 slots are mutually referenced | Medium |
| `grammar` | `grammar.rs` | `decode_symbol` early-exit (`d == 0 && c > 0.95`) is slot-order-dependent on ties | Low |
| `options` | `options.rs` | `MotorPrim::from_u8` wraps `v % 16` instead of rejecting invalid primitive bytes | Medium |
| `options` | `options.rs` | `TypedOption::mutate` assumes infallible `DetRng::gen_range_u32` (now `Result`) | High |
| `options` | `options.rs` | `imitate_observed_slice` allows `opt_mask: u64` to drift out of sync with `learner_ops.len()` | Medium |
| `options` | `options.rs` | `TypedOption::refresh_distinct` clamps distinct count to `>= 1` even when `step_len() == 0` | Low |
| `social` | `social.rs` | `find_tom` / `record_social_slice` panic OOB for `toms.len()` in `1..=3` and silently skip slots for non-power-of-two set counts | High |
| `social` | `social.rs` | `Genome64::preferred_signal_channel()` uses `% 4`, making `SignalChannel::ElectroMagnetic` unreachable | Medium |
| `social` | `social.rs` | `Genome64::recombine` overwrites `child[2]` mating-type bits randomly, breaking inheritance | Medium |
| `social` | `social.rs` | `tom_bloom: u64` never clears bits on eviction (monotonic false-positive saturation) and produces false negatives if desynced | Medium |
| `social` | `social.rs` | `drift_dialect` clamps to `[-3.0, 3.0]` while `dialect_quantized_u16` clips to `[-2.0, 2.0]` | Low |
| `social` | `social.rs` | `serde_bytes_64` allocates a `Vec<u8>` on deserialization instead of a fixed array | Low |
| `social` | `social.rs` | Calls legacy infallible `DetRng::gen_range_u32` and accesses `id.index` directly | High |
| `arena` | `arena.rs` | `HotAgentState::{energy_kcal, z}` and `AgentMind::{dialect_vec, recent_cp_ema}` allow unvalidated `NaN`/`±Inf`/`-0.0` | High |
| `arena` | `arena.rs` | `HotAgentState::default()` calls legacy `AgentId::new(0, 1)` (collides with slot 0 live agent) | Medium |
| `arena` | `arena.rs` | Size-asserted structs lack `#[repr(C)]` | Low |
| `wheel` | `wheel.rs` | Deserialized empty `buckets` causes `% 0` divide-by-zero panic on `schedule` / `drain_tick_into` | High |
| `wheel` | `wheel.rs` | `new(0)` silently coerces horizon `0` to `1` | Low |
| `wheel` | `wheel.rs` | Duplicate `(tick, id)` entries are not deduplicated; past-due `target_tick < tick` stalls until modulo wrap | Medium |
| `all` | `*.rs` | Zero typed error enums across the entire crate | Medium |

*(Positive findings: `legacy_ref/auton-mind` contains zero `unsafe` blocks and zero global mutable state.)*

**Dead / Obsolete Code Paths**: `AgentMind::pheno` lazy `ready` flag pattern (should be deterministic on construction/deserialization); positional `[SlabHandle; 6]` helper API; legacy `LN_INT_64` and `AgentId::new` references.

---

## 3. Whitelisted Differential Oracles (for Stage 1B PBT)

The following pure functions in `legacy_ref/auton-mind/` may be referenced **read-only** as temporary differential oracles during Stage 1B property-based testing:

- `/home/moose/git/auton/legacy_ref/auton-mind/src/belief.rs`:
  - `actr_activation`
- `/home/moose/git/auton/legacy_ref/auton-mind/src/empowerment.rs`:
  - `quantize_external_scene`
  - `quantize_context_and_external`
  - `outcome_bucket`
- `/home/moose/git/auton/legacy_ref/auton-mind/src/social.rs`:
  - `meta_contrast_salience`
  - `dialect_intelligibility`
  - `dialect_quantized_u16`

---

## 4. Quantitative Invariants & Regression Floor

1. **Byte-Layout Invariants (`#[repr(C)]`)**:
   - `size_of::<ObservableSurface>() == 8`
   - `size_of::<HotAgentState>() == 64`
   - `size_of::<SlabHandle>() == 4`
   - `size_of::<Episode>() == 16`
   - `size_of::<ForwardTransition>() == 20`
   - `size_of::<LexiconEntry>() == 16`
   - `size_of::<OptionStep>() == 2`
   - `size_of::<TypedOption>() == 32`
   - `size_of::<TomModel>() == 20`
   - `size_of::<Genome64>() == 64`

2. **Slab Safety (`slab`)**:
   - `SlabHandle::try_new(tier, idx)` rejects `tier > 3`, `idx >= (1 << 30)`, and `(3, 0x3FFF_FFFF)`.
   - Double-freeing a handle returns `Err(SlabError::AlreadyFree)` without corrupting the free list.
   - Accessing an out-of-bounds or freed handle returns `Err(SlabError::InvalidHandle | SlabError::StaleHandle)` — never panics.
   - `MindSlab::demote_dormant` followed by `query_context_model` preserves valid set-associative placement for every retained `ForwardTransition`.
   - `TierPool::import_slice` rejects `items.len() > N3` with `Err(SlabError::SliceTooLarge)`.

3. **Episodic Memory (`belief`)**:
   - Episodes with `NaN`/`Inf` or salience `< 0.05` return `Ok(None)` and do not alter `salient_pos`/`salient_neg`.
   - High-salience trauma episode (`homeo_delta = -2.8, err = 1.5`) survives `EPISODE_CAPACITY + 64` low-salience (`0.1, 0.05`) insertions under ACT-R `K=8` tournament eviction.

4. **Empowerment & Curiosity (`empowerment`)**:
   - Non-canonical slice lengths (not in `{16, 64, 256, 512}`) return `Err(EmpowermentError::InvalidGeometry)`.
   - 3 distinct deterministic outcomes with `err_ema < 0.75` yield empowerment `ln(3) ∈ (1.05, 1.15)`.
   - `ablate_empowerment == true` always yields `0.0`; `ablate_curiosity == true` always yields `0.0`.
   - Purely unpredictable transitions drive steady-state curiosity `cp < 0.05`.

5. **Grammar & Lexicon (`grammar`)**:
   - Slot `0` is always `ExprNode::Empty`; `intern_expr_slice` never overwrites slot `0` or any slot referenced by another live AST node.
   - `decode_symbol` returns `None` when `ablate_signals || ablate_grammar`, when Hamming distance `> 4`, or when confidence `< 0.20`.
   - `eval_expr_pred` and `extract_expr_motor` terminate cleanly on arbitrary cyclic ASTs (`depth >= 8`).

6. **Options & Imitation (`options`)**:
   - `MotorPrim::try_from_u8(v)` returns `Err(OptionError::InvalidPrimitive(v))` for all `v >= 16`.
   - `TypedOption::mutate` preserves `1 <= step_len <= 8`, `max_gas <= 8`, `1 <= macro_ticks <= 6`.
   - Imitation strips `cond_expr` to `0`, collapses consecutive duplicate non-`Move` primitives, preserves distinct multi-step sequences, and returns `None` when `ablate_imitation == true`.

7. **Social, Genome & ToM (`social`)**:
   - `find_tom` / `record_social_slice` reject slice lengths that are not `4 * 2^k` (`Err(SocialError::InvalidGeometry)`).
   - Across 200 random genomes, `basal_kcal_per_day()` is finite and `> 100.0`, `thermal_pref_c() ∈ [8.0, 38.0]`, all 4 `ReproMode` variants occur, and solitary (`affiliation_polarity() <= 0.0`) agents occur.
   - `meta_contrast_salience` returns values strictly finite in `[0.0, 8.0]`; bimodal cluster on band 0 yields `mcr[0] > 4.0`.
   - `dialect_intelligibility` returns values strictly finite in `[0.05, 1.0]`.

8. **Timing Wheels (`wheel`)**:
   - `TimingWheel::new(0)` and `LocalWheel::new(0)` return `Err(WheelError::ZeroHorizon)`.
   - Scheduling at `tick` and `tick + horizon` never fires the future entry at `tick`.
   - Deserialized wheel with `buckets.is_empty()` fails `validate()` with `Err(WheelError::EmptyBuckets)`.
   - Drained IDs/slots are deterministically sorted in ascending order.

---

## 5. Open Questions (Hostile Critic Pass)

1. **`SlabHandle` width & generational safety**: Should `SlabHandle` stay `4 B` (`[tier:2 | idx:30]`) with side-table live/free bitsets in `TierPool`, or widen to `8 B` (`{ raw: u32, generation: NonZeroU32 }`) to match `auton-core::ids::GenId` and eliminate stale-handle aliasing structurally? *(Impacts `AgentMind` size by +24 B per agent.)*
2. **`MindSlab::demote_dormant` forward-model policy**: When demoting a dormant agent's `ForwardTransition` slab from tier `1..=3` to tier `0` (`(4, 4)` geometry), should we keep the most-recently-updated 16 entries (or highest `access_count`) and rehash them into `(4, 4)`, or discard the forward table completely (resetting to `SlabHandle::NULL`)?
3. **`SignalChannel::ElectroMagnetic` reachability**: Legacy `Genome64::preferred_signal_channel()` uses `% 4`, making `ElectroMagnetic = 4` unreachable. Should clean-slate use `% 5` (making it reachable) or drop the unused variant?
4. **`Genome64::recombine` mating-type bit override**: Legacy randomly overwrites `child[2] & 0x03` during recombination, ignoring parent `mating_type` / `sex_locus`. Is that intentional (meiotic segregation), or should it inherit from one of the two parents?
5. **`TimingWheel` / `LocalWheel` past-due & duplicate policy**: Should `schedule(target_tick, id)` reject `target_tick < current_tick` with `Err(WheelError::PastTick)`, clamp it to `current_tick`, or keep the current stateless API? And should duplicate entries for the same `AgentId`/`slot` be deduplicated on drain or on insert?
6. **`dialect_vec` range vs quantization**: `drift_dialect` clamps entries to `[-3.0, 3.0]` while `dialect_quantized_u16` clips to `[-2.0, 2.0]`. Should both standardize on `[-2.0, 2.0]` or widen quantization to `[-3.0, 3.0]`?
7. **`Episode::access_count` tiers 6 & 7**: Legacy packs `tier ∈ 0..=7` and computes `(1u16 << tier).min(64)`, so tiers 6 and 7 both decode to `64`. Should `access_count` cap at `128` (`u16`) or limit `tier` to `0..=6`?
8. **`OptionStep` param range & `TypedOption::mutate`**: `OptionStep` stores a 4-bit `param` (`0..=15`), but `TypedOption::mutate` only samples `0..8`. Intentional reserve or accidental asymmetry?
9. **`AgentMind::pheno` deserialization**: Should `AgentMind` implement eager `CachedPhenotype` computation (via custom `Deserialize` or `validate()`) and drop the mutable `pheno(&mut self)` lazy-init pattern?
