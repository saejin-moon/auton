# `auton-cli` Clean-Slate Specification (Stage 0B)

- **Scope**: `/home/moose/git/auton/crates/auton-cli` (binary: `auton`)
- **Legacy reference (read-only)**: `/home/moose/git/auton/legacy_ref/auton-cli`
- **Compatibility mode**: `clean-slate`
- **CLI facade stub**: [main.rs](file:///home/moose/git/auton/crates/auton-cli/src/main.rs)
- **Foundation reference**: [SPEC.md](file:///home/moose/git/auton/SPEC.md) (`auton-core`)

---

## 1. Extracted External Contract

### 1.1 Global Flags & Environment Variables

| Input | Type | Default | Semantics |
| --- | --- | --- | --- |
| `--ablate-empowerment` | `bool` | `false` | Toggle counterfactual ablation for empowerment. |
| `--ablate-curiosity` | `bool` | `false` | Toggle counterfactual ablation for curiosity. |
| `--ablate-grammar` | `bool` | `false` | Toggle counterfactual ablation for grammar. |
| `--ablate-signals` | `bool` | `false` | Toggle counterfactual ablation for signals. |
| `--ablate-imitation` | `bool` | `false` | Toggle counterfactual ablation for imitation. |
| `--ablate-tom` | `bool` | `false` | Toggle counterfactual ablation for Theory of Mind. |
| `--ablate-affiliation` | `bool` | `false` | Toggle counterfactual ablation for affiliation. |
| `--ablate-pathogens` | `bool` | `false` | Toggle counterfactual ablation for pathogens. |
| `--ablate-passes` | `bool` | `false` | Toggle counterfactual ablation for passes (also mapped to `seal_passes` in `worldgen`). |
| `--ablate-beacon` | `bool` | `false` | Toggle counterfactual ablation for beacon. |
| `--no-chronicle-db` | `bool` | `false` | Disable SQLite chronicle spill for maximum sweep throughput. |
| `--threads` | `usize` | `0` | Rayon worker thread count (`0` = auto-cap up to `12` unless `RAYON_NUM_THREADS` is set). |
| `RAYON_NUM_THREADS` (env) | string | unset | When `--threads == 0` and this env var is present, Rayon uses its configured value instead of the auto-cap. |

### 1.2 Subcommands & Flags

1. **`info`** — Print canonical clock constants, spatial scale invariants, and compiled struct sizes. No subcommand flags.
2. **`worldgen`** — Run headless geomorphology generation and print a single-line geological summary.
   - `--size <u32>` (default `256`)
   - `--seed <u64>` (default `42`)
3. **`sweep`** — Run a headless multi-year observation sweep.
   - `--years <u32>` (default `10`)
   - `--agents <u32>` (default `500`)
   - `--size <u32>` (default `256`)
   - `--profile <research|persistent>` (default `research`)
   - `--seed <u64>` (default `42`)
   - `--yearly` (`bool`) — Print per-year telemetry lines (also implicitly enabled when `--snapshot-dir` is set).
   - `--snapshot-dir <PathBuf>` (optional, conflicts with `--archive`) — Write atomic Zstd yearly snapshots (`year_0000.zst`, ...).
   - `--archive <PathBuf>` (optional, conflicts with `--snapshot-dir`) — Write self-contained SQLite world archive.
   - `--resume` (`bool`, requires `--archive`) — Resume existing SQLite archive from latest checkpoint/keyframe.
   - `--checkpoint-every <u64>` (default `0`, requires `--archive`) — Save resume checkpoint every `N` ticks (`0` = yearly keyframes only).
   - `--backend <auto|cpu|gpu>` (default `auto`) — Execution backend selection.
4. **`view`** — Serve the read-only local web viewer for a SQLite archive or `.zst` snapshot directory.
   - `--archive <PathBuf>` (required)
   - `--compare <PathBuf>` (optional)
   - `--port <u16>` (default `8080`)
   - `--bind <String>` (default `127.0.0.1`)
5. **`soundness`** — Run per-mechanic soundness and structural invariant suite.
   - `--size <u32>` (default `128`)
   - `--agents <u32>` (default `120`)
6. **`synopsis`** — Print a plain-English chaptered world story from a SQLite archive or `.zst` directory.
   - `--archive <PathBuf>` (required)
   - `--json` (`bool`) — Emit pretty-printed JSON instead of plain text.
7. **`profile`** — Run a per-phase wall-clock performance profile (read-only instrumentation).
   - `--days <u64>` (default `90`)
   - `--agents <u32>` (default `500`)
   - `--size <u32>` (default `1024`)
   - `--seed <u64>` (default `42`)
   - `--backend <auto|cpu|gpu>` (default `auto`)
8. **`export`** — Export a SQLite archive or `.zst` directory to Zstd-compressed Apache Parquet tables.
   - `--archive <PathBuf>` (required)
   - `--out <PathBuf>` (required)
   - `--include-provenance` (`bool`) — Include `provenance_edges.parquet`.
9. **`batch`** — Run a multi-seed counterfactual ablation matrix saving `.sqlite` archives and `batch_summary.parquet`.
   - `--out-dir <PathBuf>` (required)
   - `--seeds <String>` (default `42..45`) — Half-open range (`A..B`), inclusive range (`A..=B`), or comma-separated list (`A,B,C`).
   - `--ablations <String>` (default `baseline,imitation`) — Comma-separated list from `{baseline, empowerment, curiosity, grammar, signals, imitation, tom, affiliation, pathogens, passes, beacon, all}`.
   - `--years <u32>` (default `5`)
   - `--agents <u32>` (default `200`)
   - `--size <u32>` (default `256`)
   - `--profile <research|persistent>` (default `research`)
   - `--parquet` (`bool`) — Export each run archive to `<out_dir>/<scenario>_seed<seed>_parquet/`.
   - `--include-provenance` (`bool`, requires `--parquet`) — Include `provenance_edges.parquet`.

### 1.3 Outputs, Exit Codes & Artifacts

- **Stdout**:
  - `info`: clock (`MINUTES_PER_TICK`, `TICKS_PER_DAY`, `TICKS_PER_YEAR`), spatial scale (`tile_meters`, `chunk_size`, `max_move_tiles_per_tick`), and byte sizes for the 13 core compiled structs.
  - `worldgen`: single summary line (`Worldgen WxH: elev=[...] max_Q=... vegetated=... mineral_tiles=... mineral_types=... biomes=... ore_basins=... chunks=...`).
  - `sweep`: optional yearly `[Y000]` telemetry lines, optional archive saved confirmation, and 4-line summary (`Sweep ...`, `Physics/Ecology: ...`, `Motor/Symbols: ...`, `EvoMind/Culture: ...` with 12-char state hash prefix).
  - `view`: load timing, primary/compare archive metadata summary, and listening URL `http://{bind}:{port}`.
  - `soundness`: suite header, `[PASS]`/`[FAIL]` line per check, and `Overall: PASS|FAIL`.
  - `synopsis`: pretty-printed JSON (`--json`) or chaptered world story text with metrics and spot coordinates.
  - `profile`: header with backend label and Rayon/seq color call counts, plus 7 phase lines (`wheel_drain`, `ca_physics`, `phase1_agents`, `phase1_barrier`, `phase2_portals`, `phase2_assemblies`, `reschedule`) in `ms` and `%`.
  - `export`: output directory, elapsed seconds, total KB, and row counts for `meta`, `yearly`, `agents`, `communities`, `assemblies`, `social_edges`, `provenance_edges`.
  - `batch`: matrix header, `[i/N]` progress line per run, and final `batch_summary.parquet` confirmation.
- **Stderr**: `error: <message>` on failure; structured warning on recoverable degradation (if permitted).
- **Exit codes**:
  - `0`: success (all soundness checks passed for `soundness`).
  - `1`: runtime, I/O, serialization, thread-pool, server, Parquet export, or soundness failure.
  - `2`: CLI parse or argument validation failure (also `clap`'s standard usage error code).
- **Artifacts**:
  - `sweep --snapshot-dir <dir>`: `<dir>/year_{yr:04}.zst` (atomic Zstd snapshot, level `3`).
  - `sweep --archive <path>`: SQLite archive at `<path>` (with transient `<path>-wal` while open).
  - `export --out <dir>`: Zstd-compressed Parquet tables (optional `provenance_edges.parquet`).
  - `batch --out-dir <dir>`: `<out_dir>/<scenario>_seed<seed>.sqlite`, optional `<out_dir>/<scenario>_seed<seed>_parquet/`, and `<out_dir>/batch_summary.parquet` (25-column Zstd-compressed Parquet table: `scenario`, `seed`, `size`, `years`, `runtime_secs`, `start_population`, `final_population`, `min_population`, `max_population`, `total_births`, `total_deaths`, `total_migrations`, `social_contacts`, `signal_exchanges`, `marks_scratched`, `assemblies_created`, `distinct_options_active`, `mean_option_depth`, `grammar_nodes_total`, `lexicon_bindings_total`, `mean_dialect_divergence`, `mean_valence`, `mean_attachment`, `mean_fear`, `state_hash_hex`).

---

## 2. Clean-Slate Redesign Summary

The redesigned facade in [main.rs](file:///home/moose/git/auton/crates/auton-cli/src/main.rs) replaces untyped `String` flags, direct `process::exit` helpers, and monolithic dispatch with:

- **Typed CLI enums (`clap::ValueEnum`)**:
  - `ProfileArg`: `Research | Persistent` (eliminates silent fallback on typos).
  - `BackendArg`: `Auto | Cpu | Gpu` (validated at parse time).
  - `AblationScenario`: `Baseline | Empowerment | Curiosity | Grammar | Signals | Imitation | Tom | Affiliation | Pathogens | Passes | Beacon` (eliminates string-drift catch-all).
- **Declarative mutual exclusion / dependency constraints**:
  - `SweepArgs`: `--archive` and `--snapshot-dir` mutually exclusive; `--resume` and `--checkpoint-every` explicitly constrained to `--archive`.
  - `BatchArgs`: `--include-provenance` explicitly requires `--parquet`.
- **Validated newtypes & structured parsers**:
  - `GridSize` (`32..=32768`, multiple of `32`, convertible to `u16`/`u32`).
  - `SeedList` (validated range/list with explicit max count and duplicate policy).
  - `AblationSelection` (parsed scenario list with base `AblationConfig`).
  - `ThreadPolicy` (`Auto { max_threads }` vs `Fixed(NonZeroUsize)` vs `EnvOverride`).
- **Structured error & exit-code model**:
  - `CliError` enum (`Usage`, `Io`, `Simulation`, `Archive`, `Snapshot`, `Export`, `Serialization`, `ThreadPool`, `Server`, `SoundnessFailed`) mapping deterministically to `ExitCode::Success (0) | RuntimeError (1) | UsageError (2)`.
- **Deduplicated telemetry model**:
  - Shared `YearlyTelemetryLine` / formatting contract and `BatchSummaryRow` schema definition (eliminating duplicated `sweep` print blocks and archive KB calculation).

---

## 3. Legacy Hazards & Defects Found in `legacy_ref/auton-cli`

| Area | Location | Hazard | Severity |
| --- | --- | --- | --- |
| Code duplication | `main.rs` (`Command::Sweep`) | Identical ~30-line yearly telemetry `println!` block and `main_b + wal_b` archive KB calculation duplicated across archive and snapshot branches; `profile` string matching duplicated in `Sweep` and `Batch` | Medium |
| Panic / `unwrap` | `main.rs` (`Command::Synopsis`) | `serde_json::to_string_pretty(&story).unwrap()` panics on serialization error (with `panic = "abort"` in release) | High |
| Panic / slicing | `main.rs` (`Command::Sweep`) | `&m.state_hash_hex[..12]` panics if hash string is shorter than 12 bytes or not on a UTF-8 char boundary | High |
| Swallowed error | `main.rs` (`main`) | `let _ = rayon::ThreadPoolBuilder::new().num_threads(...).build_global();` silently discards thread-pool initialization errors | High |
| Swallowed error | `main.rs` (`Command::Profile`) | `GpuEngine::try_new().unwrap_or(None)` silently falls back to CPU with no error/warning even when `--backend gpu` is explicitly requested | High |
| Swallowed error | `main.rs` (`Command::Sweep`) | Failed per-year `save_snapshot` logs a warning and continues with exit code `0` (`snap=ERR`) | Medium |
| Swallowed error | `main.rs` (`sweep`, `write_batch_summary_parquet`) | `std::fs::metadata(...).map(|m| m.len()).unwrap_or(0)` silently masks stat failures as `0 KB` | Low |
| Unvalidated arg | `main.rs` (`Sweep`, `Batch`) | `--profile` accepts arbitrary `String`; typos like `persistant` silently default to `ResearchSweep` | High |
| Unvalidated arg | `main.rs` (`parse_seeds_arg`) | Allows duplicate seeds (overwriting `<scenario>_seed<seed>.sqlite` in `batch`), silently skips empty comma entries (`42,,43`), and applies the `1024` cap to ranges (`..`/`..=`) only — not comma-separated lists | Medium |
| Unvalidated arg | `main.rs` (`parse_ablation_scenarios`) | Silently skips empty entries and deduplicates; catch-all `_ => {}` risks silent drift from `all_names` | Low |
| Unvalidated arg | `main.rs` (`Sweep`, `Batch`) | `--resume` / `--checkpoint-every` silently ignored without `--archive`; `--include-provenance` in `batch` silently ignored without `--parquet`; `--bind` unvalidated until socket bind | Medium |
| Non-atomic write | `main.rs` (`write_batch_summary_parquet`) | Writes `batch_summary.parquet` directly via `File::create`; partial/corrupt file remains on write/close failure | Medium |
| Direct exit in helper | `main.rs` (`validate_size`) | Calls `std::process::exit(2)` inside validation helper, bypassing structured error handling and unit testability | Low |
| Unused global flags | `main.rs` (`Cli`) | Global `--ablate-*`, `--no-chronicle-db`, and `--threads` are silently accepted on subcommands that ignore them (`info`, `view`, `synopsis`, `export`, `soundness`) | Low |
| Type width cast | `main.rs` (`Worldgen`, `Sweep`, `Batch`) | `validate_size(size) as u16` relies on unencoded range invariant; `agents as usize` assumes 64-bit platform | Low |

---

## 4. Quantitative Invariants & Regression Floor

1. **Exit codes**:
   - `0`: success across all subcommands; `soundness` returns `0` iff `all_passed == true`.
   - `1`: runtime/IO/archive/export/serialization/thread-pool/server error, or `soundness` with any failed check.
   - `2`: invalid CLI syntax or argument validation error (including `--size`, `--profile`, `--backend`, `--seeds`, `--ablations`, mutually exclusive `--archive`/`--snapshot-dir`).
2. **Grid size (`GridSize`)**:
   - Must satisfy `32 <= size <= 32_768` and `size % 32 == 0`.
   - Values `0`, `31`, `33`, `32_769`, and `65_536` must be rejected with exit code `2`.
3. **Seed parsing (`SeedList`)**:
   - `A..B` is half-open (`start <= s < end`), requiring `end > start` and `end - start <= 1024`.
   - `A..=B` is inclusive (`start <= s <= end`), requiring `end >= start` and `end - start <= 1024`.
   - Comma-separated list must be non-empty and contain only valid `u64` entries.
   - Empty string, inverted range (`50..40`), empty range (`42..42`), and oversized range (`0..2000`) must be rejected with exit code `2`.
4. **Ablation parsing (`AblationSelection`)**:
   - Case-insensitive matching against the 11 named scenarios plus `all` (which expands to all 11 in canonical order without duplicates).
   - Empty string or any unknown scenario name must be rejected with exit code `2`.
5. **Thread-pool cap (`ThreadPolicy`)**:
   - `--threads N` with `N > 0` configures exactly `N` Rayon worker threads.
   - `--threads 0` with `RAYON_NUM_THREADS` unset caps auto-detected parallelism at `min(available_parallelism.unwrap_or(8), 12)`.
   - `--threads 0` with `RAYON_NUM_THREADS` set delegates to Rayon's environment configuration.
6. **Mutual exclusion & flag dependencies**:
   - `sweep --archive <p> --snapshot-dir <d>` must be rejected with exit code `2`.
   - `sweep --resume` or `sweep --checkpoint-every > 0` without `--archive` must be rejected with exit code `2` (pending Open Question #2).
   - `batch --include-provenance` without `--parquet` must be rejected with exit code `2` (pending Open Question #2).
7. **State hash formatting**:
   - Hash prefix formatting in `sweep` summary must never panic on hashes shorter than 12 bytes or non-ASCII UTF-8 boundaries.
8. **Parquet schema (`batch_summary.parquet`)**:
   - Fixed 25-column Zstd-compressed schema matching the column names and Arrow types listed in Section 1.3; row count equals `scenarios.len() * seeds.len()`.

---

## 5. Hostile Critic Pass — Open Questions

1. **Duplicate seeds & comma-list cap in `batch --seeds`**: Should duplicate seeds (e.g., `42,42`) be rejected as a validation error (preventing archive overwrites) or silently deduplicated? And should the `1024`-seed cap also apply to comma-separated lists?
2. **Dependent flags (`--resume`, `--checkpoint-every`, `--include-provenance`)**: Should passing `--resume` / `--checkpoint-every` without `--archive` (in `sweep`) or `--include-provenance` without `--parquet` (in `batch`) be a hard `clap` usage error (exit `2`), or remain ignored?
3. **Explicit `--backend gpu` failure**: When the user explicitly passes `--backend gpu` and GPU initialization fails (e.g., in `profile` or `sweep`), should the CLI fail with exit code `1` instead of silently falling back to CPU?
4. **Per-year snapshot write failure in `sweep`**: Should a failed `save_snapshot` abort the sweep with exit code `1` (fail-fast) rather than logging a warning and exiting `0`?
5. **Global flags on unrelated subcommands**: Should `--ablate-*`, `--no-chronicle-db`, and `--threads` remain `global = true` on all subcommands (including `info`, `view`, `synopsis`, `export`, `soundness`), or be scoped only to simulation subcommands (`worldgen`, `sweep`, `profile`, `batch`, `soundness`)?
6. **Atomic write for `batch_summary.parquet`**: Should `batch_summary.parquet` use atomic temp-file + `sync_all` + `rename` (matching `auton-core` snapshot hygiene) so interrupted runs never leave a corrupt summary table?
