# `auton-sim` Clean-Slate Specification (Stage 0B)

- **Scope**: `/home/moose/git/auton/crates/auton-sim`
- **Legacy reference (read-only)**: `/home/moose/git/auton/legacy_ref/auton-sim` (7,649 LOC across 6 Rust files)
- **Compatibility mode**: `clean-slate`
- **Public facade stub**: [lib.rs](file:///home/moose/git/auton/crates/auton-sim/src/lib.rs)
- **Ratified foundation reference**: [SPEC.md](file:///home/moose/git/auton/SPEC.md) (`auton-core` v2 contracts)

---

## 1. Extracted Domain Concepts & Public Surface

`auton-sim` owns the deterministic parallel world tick scheduler, per-chunk agent/item population containers, causal provenance ring buffer + SQLite spill, sharded Zstd-dictionary SQLite world archives with `--resume` checkpointing, sweep runners, and the per-mechanic soundness suite.

### 1.1 Constants & Limits

| Constant | Value | Meaning |
| --- | --- | --- |
| `CHUNKS_PER_SHARD` | `64` | Spatial chunks grouped per archive shard |
| `DEFAULT_IFRAME_INTERVAL` | `10` | Years between full Zstd I-frame shard snapshots |
| `ARCHIVE_SCHEMA_VERSION` | `2` | Clean-slate archive schema version (no legacy `v1` fallback) |
| `MAX_CHUNK_ITEMS` | `64` | Ground-item cap per chunk (mass-conserving merge on overflow) |
| `MAX_WORLD_ASSEMBLIES` | `2048` | Live structural assembly cap across the world |
| `ASSEMBLY_REACH_M` | `8.5` | Maximum reach in meters for assembly interaction |
| `MAX_PENDING_SPILL` | `65_536` | Hard cap on buffered provenance spill records |
| `MIN_DECISION_STRIDE` | `6` | Shortest adaptive agent decision wakeup stride (ticks) |
| `MID_DECISION_STRIDE` | `12` | Low-reserve idle stride (ticks) |
| `CALM_DECISION_STRIDE` | `24` | Healthy idle stride (ticks) |
| `MAX_DECISION_STRIDE` | `72` | Isolated calm idle stride (`chunk_pop <= 2`, ticks) |
| `ENCOUNTER_INTERRUPT_DIST` | `8` | Manhattan tile radius triggering peer wakeup (`t + 1`) |

### 1.2 `WorldSim` & Two-Phase Barrier Tick Engine

Each call to `step_tick` / `step_tick_forced_rayon` / `step_tick_profiled` / `step_tick_with_gpu` advances the world by one deterministic `Tick`:

1. **Phase 0 — Clock, Wheel Drain & Environment**:
   - Advance `Tick` via checked increment (`SimError::TickOverflow` on `u64::MAX`, no silent wrap/panic).
   - Compute seasonal forcing (`seasonal_temp_offset_c`, `season_repro_signal`) from `tick % TICKS_PER_YEAR` and `axial_tilt_deg`.
   - Drain due agent IDs from the timing wheel into per-chunk sorted `due_lists`, ignoring stale generational tokens; sort `touched_chunks` ascending.
   - On hour/day boundaries, advance active CA physics (CPU or optional GPU engine) and record daily peak pathogen/temperature telemetry.
   - On day boundaries (unless `ablate_beacon`), emit a center-world EM beacon pulse and physical mark.
   - Every 6 ticks (non-day) when GPU backend is active, run the optional GPU sparse-body pass for dormant, unmounted, unladen, non-gestating agents, queuing crisis or cross-chunk wakes for Phase 1.

2. **Phase 1 — Disjoint Per-Chunk Execution**:
   - Select work chunks: all non-empty chunks on day boundaries, otherwise `touched_chunks`.
   - Build immutable 8-tile cardinal border `HaloTerrain` strips so chunk boundaries are transparent during read-only sensing.
   - Dispatch sequentially or via Rayon (forced in `step_tick_forced_rayon`, or when `parallel && work_chunks >= 2 && (total_due >= 64 || (total_due >= 16 && work_chunks >= 8))`).
   - Parallel batches sort descending by estimated weight (tie-broken by `chunk_idx`), execute disjointly with zero cross-chunk mutation, then re-sort outputs strictly by ascending `chunk_idx`.
   - Inside each chunk:
     - Sort population by ascending `AgentId` if `needs_sort`.
     - Step hourly ground-item thermal equilibration; step daily fauna, ground-item biochemistry, aging, senescence, and dormant mind slab demotion.
     - Intersect sorted `due_ids` with sorted `hot` slots in `O(due + n)`.
     - Step 0: Vital updates (basal burn, hydration, core temp, thermal damage, fatigue, pathogen load/shedding, gestation births).
     - Step 1A: Read-only deliberation across awake due agents using an `O(N)` spatial grid (`n > 48`) or linear scan (`n <= 48`).
     - Step 1B: Apply chosen actions, record social/grammar/lexicon/imitation updates, compute adaptive wakeup stride in `{6, 12, 24, 72}`:
       - `6` if nearby peer, crisis, held item, mounted, local assembly, active option, gestation, non-calm primitive, `|homeo_delta| >= 0.04`, or nearby fauna.
       - `72` if `chunk_pop <= 2`, `energy_frac > 0.65`, `hydration > 0.65`, `pain < 0.05`, `pathogen < 0.02`, `|tile_temp - pref| < 8.0`, `|homeo_delta| < 0.02`.
       - `24` if `energy_frac > 0.40 && hydration > 0.40`.
       - `12` otherwise.
     - **Interrupt-on-encounter**: When a living agent stays in-chunk, any peer within Manhattan distance `<= 8` whose remaining sleep is `> 1` tick is immediately woken to `t + 1`.
     - Compact dead/migrated slots deterministically, preserving ascending `AgentId` order.

3. **Phase 1 Barrier (Canonical Sorted Reduction)**:
   - Free dead agent IDs (sorted ascending); emit death provenance (`verb = 0xFE`).
   - Apply excavations (sorted by `TilePos`), minting ground items and flagging boundary chunks for portal rebuild.
   - Apply tile compactions (sorted by `TilePos`), scent deposits (sorted by `(TilePos, bits)`), and marks (sorted by `(y, x, motif_bits)`).
   - Apply cross-chunk migrations (sorted by `AgentId`); wake nearby dormant residents within Manhattan distance `<= 8` to `t + 1`.
   - Apply births (sorted by `(parent_a, x, y)`); emit birth provenance (`verb = Mate`, `cause_edge_id = parent_b`).
   - Re-sort any chunk flagged `needs_sort`.

4. **Phase 2 — GlobalSync**:
   - Execute assembly commands sorted by `(variant_rank, source_id)`.
   - Clear EM pulses on hourly ticks (except day beacon).
   - On hour boundaries, step active/dynamic assemblies (SI physics, Joule heating, airflow, EM pulse emission, peak tracking).
   - On day boundaries, weather unmounted assemblies deterministically, clearing CA wall footprints and conserving elemental/cavity-fluid mass as ground items.
   - Sync mounted riders to assembly positions (handling cross-chunk rider migrations).
   - Rebuild HPA* portals for deduplicated dirty chunks.
   - Schedule all wheel reschedules sorted by `(tick, AgentId)`.
   - On day boundaries, update `min_population` / `max_population`.

### 1.3 Telemetry, Keyframes & Sweep Entrypoints

- **`StepProfile`**: per-phase nanosecond counters (`wheel_drain_ns`, `ca_physics_ns`, `phase1_agents_ns`, `phase1_barrier_ns`, `phase2_portals_ns`, `phase2_assemblies_ns`, `reschedule_ns`) plus `ticks`, `rayon_color_calls`, `seq_color_calls`.
- **`YearlySummary`**: annual population, births/deaths/migrations, active chunks, mean phenotype traits, repro/loco histograms, assembly/thermal/current/altitude/pathogen peaks, active marks, cultural/grammar/lexicon/dialect/ToM aggregates.
- **`YearlyPeakTelemetry`**: peak temperature, pathogen, current, and altitude with tile coordinates and optional assembly IDs.
- **`WorldMetrics`**: end-of-sweep summary including both `state_hash_hex` (full state) and `state_hash_no_cfg_hex` (excludes `config.ablations` for non-tautological counterfactual causality checks).
- **`DynamicWorldKeyframe`**: seed-stripped dynamic world state omitting deterministic `StaticBaseGrid` and `PortalGraph`; re-hydrates bit-exactly via regenerated base terrain + portals.
- **Sweep entrypoints**:
  - `run_sweep`
  - `run_sweep_with_observer`
  - `run_sweep_with_observer_backend`
  - `run_sweep_to_archive`
  - `run_sweep_to_archive_opts` (with `SweepArchiveOpts { checkpoint_every_ticks, resume, iframe_interval, backend }`)

### 1.4 `WorldArchive` (Sharded Zstd-Dict SQLite + WAL + `--resume`)

- **Magic headers**: `AUTONKF1` (keyframe), `AUTONHD1` (year header), `AUTONSH1` (shard).
- **Framing & safety (v2 clean-slate)**:
  - Embedded 32-byte BLAKE3 digest verified before deserialization.
  - Enforced decompression size limit (`ArchiveLimits::max_decompressed_bytes`, default `1 GiB`) and trailing-byte rejection.
  - Strict `schema_version == ARCHIVE_SCHEMA_VERSION` validation on open/resume/read.
- **SQLite PRAGMAs**: `page_size=65536`, `journal_mode=WAL`, `synchronous=NORMAL`, `temp_store=MEMORY` (read-write); `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` (read-only); `finalize()` checkpoints WAL (`TRUNCATE`) and restores `journal_mode=DELETE`.
- **Tables**:
  - `world_meta(key TEXT PRIMARY KEY, value TEXT NOT NULL)`
  - `yearly_summaries(year INTEGER PRIMARY KEY, ...)` (34 columns)
  - `yearly_peaks(year INTEGER PRIMARY KEY, ...)` (15 columns)
  - `provenance_edges(edge_id INTEGER PRIMARY KEY, tick, actor_id, verb, target_id, cause_edge_id)` + `idx_prov_tick` + partial `idx_prov_birth WHERE verb = 14`
  - `snapshots(year INTEGER PRIMARY KEY, keyframe_blob BLOB NOT NULL)`
  - `snapshot_headers(year INTEGER PRIMARY KEY, header_blob BLOB NOT NULL)`
  - `shard_blobs(content_hash BLOB PRIMARY KEY, raw_len INTEGER NOT NULL, zstd_blob BLOB NOT NULL)`
  - `snapshot_shards(year, shard_id, is_delta, base_year, content_hash, PRIMARY KEY (year, shard_id))`
  - `checkpoint_state(id INTEGER PRIMARY KEY CHECK (id = 0), tick, year, keyframe_blob)`
- **Sharded I-frame / P-frame encoding**:
  - Full I-frame every `iframe.interval` years (or first year / shard-count mismatch).
  - Intermediate years hash raw shard bytes with BLAKE3: identical shards reuse the base `content_hash` with empty `zstd_blob`; changed shards compress with `zstd::Encoder::with_dictionary(raw, base_raw)` and store keyed hash `BLAKE3(base_year_le || raw_hash)`.
- **Resume semantics**:
  - If `checkpoint_state.tick > latest_year * TICKS_PER_YEAR`, resume mid-year from the checkpoint blob and finish the remaining ticks of that year; otherwise resume from `latest_year` sharded snapshot (or keyframe).
  - Resume starts `ProvenanceRing` at `max_edge_id + 1`.
- **`AsyncArchiveWriter`**:
  - Bounded `sync_channel(2)` offloading SQLite writes to a dedicated thread.
  - Latches first fatal error and returns it from `finalize()` (and propagates writer failure if thread panics/exits).

### 1.5 `ProvenanceRing` & `ChronicleDb`

- `ProvenanceEdge { tick: u64, actor_id: u64, verb: u8, target_id: u64, cause_edge_id: u64 }`.
- `ChronicleDb`: standalone SQLite WAL database with `provenance_edges` indexed by `tick` and `actor_id`.
- `ProvenanceRing`: bounded in-RAM `VecDeque` (`capacity.max(1)`) spilling oldest evicted edges into `pending_spill` (capped at `MAX_PENDING_SPILL = 65_536`). Tracks `spill_drops: u64` and exposes `flush_spill()`, `flush_all()`, `drain_all()`, `ram_len()`, and `spill_drops()`.

### 1.6 `soundness` Suite

- `run_soundness_suite(size: u32, agents: usize) -> SoundnessReport` verifies:
  1. 1-thread vs forced-Rayon 4-color vs Zstd snapshot reload determinism (`480` ticks + `200` post-reload ticks).
  2. Strict finiteness across all agents, active CA hot/cold planes, and assemblies.
  3. All 10 ablation causality checks over 90 sim-days (`12,960` ticks) comparing `state_hash_no_cfg_hex` and mechanic-specific metrics.
  4. Bounded generational slot recycling (`agent_slot_pool_len <= max_population + 64`).

### 1.7 Typed Error Enums

- `SimError`: `InvalidGridDimensions`, `Config`, `TickOverflow`, `Pool`, `NonFiniteState`, `Archive`, `Provenance`, `GpuInit`, `Io`.
- `ArchiveError`: `InvalidMagic`, `UnsupportedSchemaVersion`, `ChecksumMismatch`, `DecompressionLimitExceeded`, `TrailingBytes`, `MissingShard`, `EmptyArchive`, `Sqlite`, `Codec`, `Io`, `WriterStopped`, `WriterPanicked`, `CleanupFailed`.
- `ProvenanceError`: `EdgeIdOverflow`, `Sqlite`.

---

## 2. Proposed Clean Internal Module Decomposition

Replace the monolithic files (`world.rs` 3,110 LOC, `chunk.rs` 2,573 LOC, `archive.rs` 1,447 LOC) with focused modules (private helper boundaries remain flexible for Stage 1A):

- `src/world/` — `mod.rs` (`WorldSim`, construction), `step.rs` (Phase 0/1/2 orchestration & GPU pass), `barrier.rs` (canonical sorted reductions), `assemblies.rs` (commands, SI stepping, weathering, rider sync), `metrics.rs` (`collect_metrics`, `collect_yearly_summary`, `verify_all_finite`), `sweep.rs` (`run_sweep*` entrypoints).
- `src/chunk/` — `mod.rs` (`process_chunk`), `population.rs` (`ChunkPopulation`, `WorldItem`), `spatial.rs` (`HaloTerrain`, `ChunkSpatial`), `vitals.rs` (Step 0 vitals), `deliberation.rs` (Step 1A read-only deliberation & stride), `actions.rs` (Step 1B mutations & encounter interrupts), `compact.rs` (deterministic compaction).
- `src/archive/` — `mod.rs` (`WorldArchive`, `ArchiveMeta`, `ArchiveLimits`), `schema.rs` (DDL & PRAGMAs), `codec.rs` (framed BLAKE3 + bounded Zstd dict encoding/decoding), `async_writer.rs` (`AsyncArchiveWriter`), `resume.rs` (checkpoint & base-grid hydration).
- `src/provenance.rs` — `ProvenanceEdge`, `ChronicleDb`, `ProvenanceRing`.
- `src/soundness.rs` — `SoundnessCheck`, `SoundnessReport`, `run_soundness_suite`.

---

## 3. Legacy Hazards & Defects Found in `legacy_ref/auton-sim`

| Module | Location | Hazard | Severity |
| --- | --- | --- | --- |
| `world` | `world.rs` (3,110 LOC) | Monolithic god-file mixing worldgen spawn, tick scheduling, GPU pass, barrier merge, assemblies, metrics, and sweep runners | High |
| `chunk` | `chunk.rs` (2,573 LOC) | Monolithic file mixing halo terrain, spatial indexing, vitals, cognition, motor actions, compaction, and imitation | High |
| `archive` | `archive.rs` (1,447 LOC) | Monolithic file mixing framing codecs, SQLite DDL, sharding, resume hydration, and async writer thread | Medium |
| `chunk` | `chunk.rs:481-482` | `unsafe` raw pointer aliasing (`hot_ptr as *mut HotAgentState`, `minds_ptr as *mut AgentMind`, `.add(idx)`) across Rayon workers relying solely on comment invariant that `due_slots` is sorted/unique | Critical |
| `chunk` | `chunk.rs:29-31` | Global mutable per-thread state (`thread_local! { static TLS_ASTAR: RefCell<AStarScratch> }`) with implicit epoch reset discipline | Medium |
| `archive` | `archive.rs:180,203,210` | Unbounded `dec.read_to_end(&mut raw)` with no decompression size cap (OOM / decompression bomb risk with `panic = "abort"` in release) | High |
| `archive` | `archive.rs:166-214` | No BLAKE3 payload integrity checksum in `KEYFRAME_MAGIC` / `HEADER_MAGIC` / decoded shard blobs (only dedup hash exists on write, never verified on read) | High |
| `archive` | `archive.rs:27,764-800` | Schema version `ARCHIVE_SCHEMA_VERSION = 1` is written to `world_meta` but never checked on open/resume; `read_meta()` silently falls back to hardcoded defaults on missing/malformed keys | High |
| `archive` | `archive.rs:495-500` | `WorldArchive::create` non-atomically deletes existing DB/`-wal`/`-shm` files and swallows all `create_dir_all` / `remove_file` errors | Medium |
| `archive` | `archive.rs:648,1259,1263,1299` | Swallowed errors: `clear_checkpoint()`, `ack.send(res)`, and `AsyncArchiveWriter::finalize` ignoring `h.join()` thread panics | Medium |
| `archive` | `archive.rs:948-996` | `read_year_header()` silently falls back to decoding a full keyframe when `snapshot_headers` row is absent | Low |
| `archive` | `archive.rs:1165` | `resume_latest_sim()` silently swallows `read_max_edge_id()` errors via `.unwrap_or(0)`, risking primary-key edge ID collisions on resume | High |
| `world` | `world.rs:902-918` | `alloc_agent_id` uses `wrapping_add(1).max(1)` on `agent_gen`, risking ABA stale-ID aliasing (must reuse `auton-core::GenId` / `SlotPool` exhaustion semantics) | High |
| `world` | `world.rs:931,946` | `.expect("hash world state")` panics in production code paths (with `panic = "abort"` in release) | Medium |
| `world` | `world.rs:647` | `assert!` validates grid dimensions instead of returning `Result<_, SimError>` | Medium |
| `world` | `world.rs:2051,2105,2673,2718,2806` | Swallowed errors (`let _ = ...`) on assembly removal, mount pop, matter add/merge, and `flush_spill()` | Medium |
| `world` | `world.rs:2772` | `run_sweep_with_observer_backend` creates `auton_chronicle_{seed}_{pid}.sqlite` in `std::env::temp_dir()` with no cleanup and ignores `ChronicleDb::open` errors via `.ok()` | Medium |
| `world` | `world.rs:883` | Hidden global mutation via `auton_ca::hpa::next_portal_uid()` inside `ensure_runtime_scratch()` | Low |
| `provenance` | `provenance.rs:101,111-125,181` | Unchecked `self.next_edge_id += 1`; silent eviction/drop of `pending_spill` under persistent DB error; `Drop` swallows `flush_spill()` error | Medium |
| `soundness` | `soundness.rs:47-59` | Uses process-global temp path `auton_soundness_{pid}.zst` (race if run concurrently in-process) and swallows `save_snapshot` / `load_snapshot` / `remove_file` errors | Medium |
| `lib` | `lib.rs:14` | Direct re-export of `auton_gpu::{BackendMode, GpuEngine, should_use_gpu}` couples `auton-sim` public API tightly to `auton-gpu` | Medium |
| `archive`/`world` | crate-wide | Untyped `Result<T, String>` across archive codecs, resume, and sweep entrypoints | Medium |
| `chunk` | `chunk.rs:412,1104,1625,2401,2404` | Swallowed return values (`let _ = ...`) on biochemistry step and held/mount/gestation pops | Low |

**Old sibling crate coupling**: `legacy_ref/auton-sim` directly imports `auton_core::SoaPool`, `AgentId::new`, `Tick::next` (superseded by ratified `SlotPool`, `GenId::try_new`, `Tick::checked_next`), plus `auton_ca`, `auton_mind`, `auton_worldgen`, and `auton_gpu` internals. `lib.rs` also re-exports `auton_gpu` items directly.

**Dead / obsolete code paths**: Legacy `v1` monolithic `snapshots` fallback inside `read_year_keyframe`/`read_year_header` and unused `let _ = (...)` variable suppressions (`chunk.rs:2369,2409`, `world.rs:237`).

---

## 4. Quantitative Invariants & Regression Floor

1. **Exact Determinism (Seq vs Forced-Rayon vs Zstd Reload)**:
   - Running `480` ticks sequentially (`parallel = false`) and with `step_tick_forced_rayon` produces bit-exact identical `canonical_hash()`.
   - Saving via Zstd snapshot, reloading, and stepping both original and reloaded sims `200` more ticks with `step_tick_forced_rayon` produces bit-exact identical `canonical_hash()`.
2. **Strict Finiteness**:
   - `verify_all_finite()` passes across all `HotAgentState`, active CA hot/cold planes, and `StructuralAssembly` kinematics/currents (zero `NaN` / `±Inf`).
3. **Ablation Causality (All 10 Flags, 90 Sim-Days = 12,960 Ticks)**:
   - Every ablation run remains strictly finite.
   - For all 10 toggles (`ablate_pathogens`, `ablate_signals`, `ablate_grammar`, `ablate_passes`, `ablate_empowerment`, `ablate_curiosity`, `ablate_imitation`, `ablate_tom`, `ablate_affiliation`, `ablate_beacon`), `state_hash_no_cfg_hex` strictly differs from baseline, and the mechanic-specific regression metric satisfies the expected counterfactual shift (e.g., `no_path.peak_pathogen_load == 0.0`, `no_sig.signal_exchanges == 0`, `no_gram.grammar_nodes_total == 0`, `no_aff.social_contacts == 0`, `no_tom` zeroed valence/attachment/fear, `base.em_pulses_emitted > no_beacon.em_pulses_emitted`).
4. **Bounded Generational Slot Reuse**:
   - `agent_slot_pool_len <= max_population + 64`.
   - Freed agent IDs cannot alias live agents; generation exhaustion returns an error instead of wrapping to `1`.
5. **Mass Conservation**:
   - `push_ground_item` at `MAX_CHUNK_ITEMS = 64` conserves total elemental mass (`|actual_grams - expected_grams| < 0.1 g`).
   - Assembly weathering clears CA wall footprints and transfers node + cavity-fluid mass to ground items (`|ground_grams - expected_grams| < 0.01 g`).
6. **Adaptive Wakeup & Encounter Interrupt**:
   - Normal decision stride is strictly in `{6, 12, 24, 72}`.
   - When an awake agent moves within Manhattan distance `<= 8` of a sleeping peer (`rem > 1`), the peer is interrupted to `next_decision_tick <= t + 1` (observed `rem <= 2` after the step).
7. **Zstd Dictionary Archive & `--resume` Fidelity**:
   - Sharded archive overwrites cleanly on `create` with zero stale years or provenance edges.
   - `resume_latest_sim()` resumes bit-exactly from latest year or mid-year checkpoint without losing years or provenance edges (`> 8,192` edges preserved via batch flushes).
   - `finalize()` leaves zero `-wal` sidecar files.
   - Corrupted magic, wrong `schema_version`, BLAKE3 mismatch, trailing bytes, or decompression payload exceeding `ArchiveLimits::max_decompressed_bytes` are rejected with typed `ArchiveError`.
8. **Provenance Memory Bound**:
   - `ProvenanceRing::ram_len() <= capacity`.
   - `pending_spill` never exceeds `MAX_PENDING_SPILL = 65_536`; drops are explicitly counted via `spill_drops()`.

---

## 5. Hostile Critic Pass — Open Questions

1. **Archive `v1` compatibility**: Should `WorldArchive` drop the legacy single-blob `snapshots` table entirely (`v2` sharded-only), or keep `snapshots` for mid-year/non-sharded callers? *(Draft assumes `v2` sharded-only with `checkpoint_state` for mid-year resume.)*
2. **Sibling crate coupling in `auton-sim::lib`**: Should `auton-sim` stop re-exporting `auton_gpu::{BackendMode, GpuEngine, should_use_gpu}` and instead expose its own `ExecutionBackend` enum (with `auton-gpu` kept behind an implementation boundary or feature flag)?
3. **Eliminating `unsafe` in `chunk.rs`**: Confirm replacing raw-pointer Step 0 parallelism (`chunk.rs:481-482`) with safe disjoint splitting (e.g., `rayon` over zipped slices or safe batching) with zero `unsafe` in `auton-sim`.
4. **Provenance spill exhaustion policy**: Under persistent SQLite write failures at `MAX_PENDING_SPILL = 65_536`, should `ProvenanceRing::record` continue dropping oldest 25% while incrementing `spill_drops()`, or return `Result<u64, ProvenanceError>` so callers can halt/abort on data loss?
5. **Default `ChronicleDb` path in `run_sweep_with_observer_backend`**: Should implicit temp-file creation in `std::env::temp_dir()` be removed in favor of an explicit `Option<&Path>` argument?
6. **Resume `max_edge_id` failure mode**: When `read_max_edge_id()` fails during resume, should it return `Err(ArchiveError::Sqlite(_))` rather than silently resetting to `0` (which risks colliding with existing `edge_id` primary keys)?
7. **Concurrent `WorldArchive::create` safety**: Should `create()` write to a staging temp path + atomic rename, or truncate inside an exclusive SQLite transaction, instead of blindly deleting `path`, `path-wal`, `path-shm`?
8. **Optional `soundness` test runtime**: Should the 90-day 10-ablation sweep remain in default `cargo test` or be gated behind `--ignored` / integration test target while keeping fast unit invariants in default `cargo test`?
