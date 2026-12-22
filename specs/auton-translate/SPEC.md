# `auton-translate` Clean-Slate Specification (Stage 0B)

- **Scope**: `/home/moose/git/auton/crates/auton-translate`
- **Legacy reference (read-only)**: `/home/moose/git/auton/legacy_ref/auton-translate`
- **Compatibility mode**: `clean-slate`
- **Public facade stub**: [lib.rs](file:///home/moose/git/auton/crates/auton-translate/src/lib.rs)
- **Foundation contract**: [SPEC.md](file:///home/moose/git/auton/SPEC.md) (`auton-core`)

---

## 1. Extracted Domain Concepts & External Contracts

`auton-translate` is the **read-only** archive inspection, clustering, rasterization, procedural SVG, deterministic prose translation, `WORLD STORY` synthesis, counterfactual diffing, streaming 7-table Zstd Apache Parquet exporter, and localhost-only `axum` web viewer for `auton`.

### 1.1 Storage & Lazy Hydration (`store`)
- **Dual inputs**:
  - Read-only SQLite archive (`WorldArchive`-compatible file) with optional WAL live-run detection (`<archive>-wal`).
  - Legacy snapshot directory containing `year_XXXX.zst` files (uses `auton-core` v2 snapshot decoding only; no legacy `v1` decoder).
- **`WorldStore`** manages `RunSlot::Primary` (default LRU cap `3` hydrated years) and optional `RunSlot::Compare` (default LRU cap `2` hydrated years).
- Regenerates `StaticBaseGrid` once at open time; decodes dynamic year keyframes lazily on demand.
- Maintains a bounded tile LRU cache (default `128` entries keyed by `(year, layer, z, tx, ty)`).
- Supports `refresh(slot) -> Result<(u32, bool), TranslateError>` returning `(latest_year, is_live_or_refreshed)`.
- Supports `agent_path(slot, agent_id, anchor_year)` across the window `[anchor_year - 4, anchor_year + 2]`.

### 1.2 Non-Westphalian Overlapping Clustering (`cluster`)
Three independent, deterministic overlapping layers (canonical ordering: `layer ASC`, `member_count DESC`, `first_member_id ASC`):
1. **`Social` (`C-Sxx`)**: Deterministic greedy modularity optimization (Louvain Phase 1) on positive Theory-of-Mind edges (`valence_ema > 0.05 || attachment > 0.10`). Resolution penalty `gamma = 1.15`; oversized communities (`len > 80` when `n >= 100`) are sub-partitioned at `gamma = 1.85`. Minimum size `2`.
2. **`Dialect` (`C-Dxx`)**: Adaptive relative threshold `tau = clamp(0.65 * median_pairwise_dist, 0.005, 0.35)` with `seed_r = max(tau * 0.45, 0.003)`:
   - Phase A: deterministic leader/centroid seeding in ascending `agent_id` order (cap `192` proto-clusters), effective distance `d_dial * (1 - 0.35 * lexicon_jaccard)`.
   - Phase B: centroid agglomerative merging until `min_d_eff > tau`.
   - Phase C (`n >= 40`): Ward minimum-variance consolidation `d_eff^2 * (n_i * n_j) / (n_i + n_j)` toward `target_k = 8` (`n >= 160`) or `6` (`n >= 40`), bounded by `max_ward_dist = max(median * 2.4, 0.22)`.
   - Minimum size `4` when `n >= 40`, else `2`.
3. **`Spatial` (`C-Pxx`)**: Grid-accelerated core-point DBSCAN (`eps = 11.0, min_pts = 4` for `n >= 25`; `eps = 16.0, min_pts = 2` otherwise). Sparse bridge wanderers cannot chain separate settlements.
- **Geometry**: Padded convex hull (`+2.5` tiles outward from centroid; 8-point circle for `<= 2` unique points) and densest member medoid (`core_point`) so labels stay on populated ground.
- **Cross-year tracking (`track_communities_across_years`)**: Matches consecutive years by member Jaccard `>= 0.25` (with `<= 16`-tile centroid fallback when `> 50%` of members have `age_ticks < TICKS_PER_YEAR`). Assigns persistent IDs (`C-S01`, `C-D01`, `C-P01`) and emits `ClusterTransition::Split` / `ClusterTransition::Merge`.
- **Palette**: 12-hue deterministic `ATLAS_PALETTE` via `cluster_color(id)`.

### 1.3 Rasterization, XYZ Tiles & Binary `agents.bin` Stream (`raster`)
- **11 `RasterLayer` variants**: `terrain`, `biomes`, `flora`, `temperature`, `structures`, `scent`, `pathogens`, `compaction`, `marks`, `em_pulses`, `culture`.
- **Overview raster (`render_raster`)**: Capped at `<= 512x512` via river-preserving `2x2` mip pooling (`scale = ceil(max(w, h) / 512)`). Outputs raw RGBA bytes (`width * height * 4`).
- **XYZ tiles (`render_xyz_tile`)**: Exact `256x256` RGBA tiles at zoom `z in 0..=8` covering `[tx * span_x, ty * span_y]`. Out-of-range `(tx, ty)` must return an explicit error or transparent tile according to ratified boundary (see Open Question #3).
- **Culture raster (`render_culture_raster`)**: Renders dialect zones with 4x4 Bayer stippling, crisp 1px borders, and diagonal two-culture overlap stripes.
- **Binary agent stream (`encode_agents_bin`)**: Optional `bbox=x0,y0,x1,y1` filter, stride-downsampled to at most `64_000` records. Fixed **24-byte little-endian** record layout:
  - `[0..8]` `agent_id: u64`
  - `[8..10]` `x: u16`
  - `[10..12]` `y: u16`
  - `[12..16]` `homeothermy: f32`
  - `[16..20]` `body_mass_kg: f32`
  - `[20]` `loco_mode: u8`
  - `[21]` `color_idx: u8` (`0..12` palette index, or `255` solitary)
  - `[22..24]` reserved `0u16`

### 1.4 Procedural SVG Renderers (`svg`)
- `render_assembly_svg`: Standalone `260x200` inline SVG derived purely from continuous geometry (`volume_m3`, `eccentricity`, `edge_radius_m`, `hollowness`), `BondKind`/`Element` matter color, `JointKindDto` (`Rigid`, `AxleHinge`, `FlexibleTether`, `SealedCavity`, `ConductiveTouch`, `CompliantGap`), cavity fluid fill, and thermal glow (`> 450 K` / `> 1000 K`). Zero hardcoded tool icons.
- `render_glyph_svg`: Deterministic symmetric `3x3` glyph SVG hashed from `u64` motif/waveform bits, clamped size `16..=96` px.

### 1.5 De-Biased 3-Tier Prose Translation (`translate`)
- Three modes: `Narrative` (plain English), `FieldJournal` (concise metric summary), `Raw` (structured machine fields).
- Zero-LLM, deterministic.
- `format_agent_handle(id)` decodes `(gen << 32) | slot` as `G{gen}-{slot}`.
- `format_symbol_hex(bits)` XOR-folds high and low 32 bits into 8 uppercase hex chars to prevent low-16 collisions.
- `translate_grammar_expr` enforces recursion depth guard (`depth < 6`).
- `synthesize_chronicle` emits year-over-year `Demographic`, `Thermal/Material`, `Ecological/Epidemic`, `Evolution`, and `Communal` entries, explicitly distinguishing `localized = true` (with `(x, y)` from `yearly_peaks`) from `localized = false` (world-wide unlocalized records).

### 1.6 `WORLD STORY` Deterministic Narrative Synthesis (`synopsis`)
- Always synthesizes exactly **6 ordered chapters** (`I`..`VI`):
  - `I` (`landscape`): The Land & Shifting Climate
  - `II` (`population`): Population, Waves & Migrations
  - `III` (`physiology`): Bodies, Foraging & Thermal Traits
  - `IV` (`built`): Built Shelters, Vessels & Mechanisms
  - `V` (`societies`): Social Ties & Regional Groupings
  - `VI` (`culture`): Surface Marks, Signs & Shared Habits
- Each chapter contains `subchapters` with `body`, key-value `metrics`, and clickable `StorySpot` coordinates `(label, year, x, y)`.

### 1.7 Constellation & Culture Networks (`graphs`)
- **`build_agent_network`**: Includes **all** living agents up to `MAX_NETWORK_NODES = 8_000` (must NOT truncate at legacy 400-node limit).
  - For `N > 500`, caps Theory-of-Mind edges to top-6 positive and top-3 fear bonds per node so `E = O(N)`.
  - Lineage mode switches honestly between `"exact_provenance"` (when `has_exact_lineage` is true) and `"genetic_similarity"` (`Genome64` L1 distance `<= 0.22`).
  - Dialect links are cluster-scoped `O(N)`.
- **`build_culture_network`**: Emits community, symbol (top 40, `bearers >= 2` or empty clusters), and habit-tradition nodes (top 30, prioritizing `distinct_prims >= 2`), plus 16-hex `symbol_bits_hex` glossary items with inline `glyph_svg`.

### 1.8 Counterfactual Lab Comparator (`compare`)
- Compares `primary` vs `compare` `RunIndex`:
  - `ablation_diffs`: differing toggles across all 10 `auton_core::AblationConfig` booleans.
  - `aligned_years`: sorted set intersection of tracked years (handles mismatched spans cleanly).
  - `series`: aligned `CompareYearPoint` curves.
  - `repro_cmd_primary` / `repro_cmd_compare`: copyable `auton-cli` command including `--profile persistent` when `ProfileKind::PersistentWorld`.

### 1.9 Streaming 7-Table Zstd Apache Parquet Export (`export`)
Reads `WorldArchive` (or legacy `.zst` dir) **one year at a time** so memory stays bounded regardless of run duration. All 7 tables use Zstd compression:

| File | Key Columns & Types |
| --- | --- |
| `meta.parquet` | `schema_version: u32`, `world_seed: u64`, `grid_width: u32`, `grid_height: u32`, `tile_meters: f32`, `profile: utf8`, `initial_agents: u64`, 4 `climate_*` cols, 10 `ablate_*` bool cols (21 cols total) |
| `yearly_summaries.parquet` | `year: u32`, `tick: u64`, `population: u64`, births/deaths/migrations/active_chunks, 5 trait means, 4 `repro_*`, 3 `loco_*`, assemblies/max_temp/max_current/max_altitude/peak_pathogen/marks/options/grammar/lexicon/dialect/valence/att/fear, 8 `peak_*_{x,y}` coords (42 cols total) |
| `agents.parquet` | `year: u32`, `agent_id: u64`, `x/y: u16`, `z: f32`, `age_ticks: u32`, 5 trait floats, `repro_mode/loco_mode/signal_channel: utf8`, `energy_frac/hydration/tissue_integrity: f32`, nullable `parent_a/parent_b/co_parent_id/mounted_assembly: u64`, `dialect_0..dialect_7: f32`, `community_ids: utf8` (30 cols total) |
| `communities.parquet` | `year: u32`, `community_id: utf8`, `layer: utf8`, `member_count: u32`, `centroid_x/y: f32`, `core_x/y: f32`, `mean_mass_kg/mean_homeothermy/mean_affiliation: f32`, `parent_ids: utf8` (12 cols total) |
| `assemblies.parquet` | `year: u32`, `assembly_id: u64`, `x_m/y_m/z_m: f32`, `node_count: u32`, `total_mass_kg/max_temp_c/open_circuit_emf_v: f32`, `has_hollow/has_fluid: bool` (11 cols total) |
| `social_edges.parquet` | `year: u32`, `src_id: u64`, `dst_id: u64`, `valence: f32` (4 cols total) |
| `provenance_edges.parquet` | Optional (`include_provenance && archive_path.is_file()`). Streamed in `65_536`-row batches ordered by `edge_id ASC`: `edge_id/tick/actor_id/target_id/cause_edge_id: i64`, `verb: u8` (6 cols total) |

### 1.10 Localhost-Only `axum` HTTP Server (`server`)
All routes are read-only `GET`. No external CDN URLs; assets are embedded via `include_str!`.

| Route | Response | Status Codes |
| --- | --- | --- |
| `/` | `maud` HTML desktop shell (`<canvas id="screen">`) | `200` |
| `/assets/style.css`, `/assets/font5x7.js`, `/assets/sim90s.js` | Embedded static assets with `Content-Type` | `200` |
| `/api/meta` | JSON `MetaResponse` (grid, years, flags, repro cmd, series) | `200` |
| `/api/year/:year/raster/:layer` | Raw RGBA bytes + `X-Raster-Width`, `X-Raster-Height`, `X-Raster-Scale` | `200`, `400` (bad layer), `404` |
| `/api/year/:year/tiles/:layer/:z/:tx/:ty` | Raw `256x256` RGBA tile bytes (`?run=primary\|compare`) | `200`, `400`, `404` |
| `/api/year/:year/agents.bin` | Raw 24-byte-record binary stream (`?run=...&bbox=x0,y0,x1,y1`) | `200`, `400`, `404` |
| `/api/year/:year/overlay` | JSON overlay (agents, assemblies, communities, `social_links`, `social_bridges`) | `200`, `404` |
| `/api/network/:year` | JSON `AgentNetworkPayload` | `200`, `404` |
| `/api/culture/:year` | JSON `CultureNetworkPayload` | `200`, `404` |
| `/api/chronicle` | JSON `Vec<ChronicleEntry>` | `200` |
| `/api/synopsis` | JSON `WorldSynopsis` | `200` |
| `/api/events` | JSON `{ refreshed, latest_year, years }` | `200` |
| `/api/lab` | JSON `LabResponse` (repro cmd + optional `ComparePayload`) | `200` |
| `/api/tile` | JSON `InspectorPayload` (`?year=&x=&y=&run=`) | `200`, `400` (OOB), `404` |
| `/api/agent/:id` | JSON `InspectorPayload` (`?year=&run=`) | `200`, `404` |
| `/api/community/:cid` | JSON `InspectorPayload` (`?year=&run=`) | `200`, `404` |
| `/api/assembly/:aid` | JSON `InspectorPayload` (`?year=&run=`) | `200`, `404` |

---

## 2. Legacy Hazards & Defects Found in `legacy_ref/auton-translate`

| Module | File | Hazard | Severity |
| --- | --- | --- | --- |
| `server` | `server.rs` | Monolithic 1,238-LOC file mixing routing, DTOs, overlay aggregation, binary encoding, inspector formatting, and integration tests | High |
| `translate` | `translate.rs` | Monolithic 1,214-LOC file mixing taxonomy label tables, grammar rendering, entity translation, and chronicle synthesis | High |
| `server` | `server.rs` | `serve(store, bind: &str, port: u16)` accepts arbitrary bind string instead of defaulting to typed `IpAddr::V4(Ipv4Addr::LOCALHOST)` (exposure risk if passed `0.0.0.0` inadvertently) | High |
| `server` | `server.rs` | No security response headers (`X-Content-Type-Options: nosniff`, `Cache-Control`, CSP restricting to `'self'`) on HTML/asset/API endpoints | Medium |
| `server` | `server.rs` | `api_xyz_tile` and `api_agents_bin` do not validate malformed `bbox` strings (silently drops bad floats / ignores query) or out-of-range `z > 8`, `tx >= 2^z`, `ty >= 2^z` (returns blank 200 instead of 400) | Medium |
| `server` | `server.rs` | `api_raster` calls `HeaderValue::from_str(...).unwrap()` three times (panic risk under `panic = "abort"`) | Medium |
| `server` | `server.rs` | `api_agents_bin` allocates `idx_list` of ALL agents in `hyd.agents` before downsampling to `64_000`; `api_overlay` returns **all** agents/assemblies/communities in a single unbounded JSON response (DoS / memory spike on huge worlds) | High |
| `server` | `server.rs` | `api_agent` performs linear scan over all chunks/agents instead of lookup via sorted index | Low |
| `server` | `server.rs` | `api_community` constructs `path_raw` with only the single current year instead of real cross-year cluster history | Low |
| `store` | `store.rs` | `index_snapshot(&self)` calls `self.index.read().unwrap()` and `agent_path` calls `self.index.read().unwrap()` (panics on poisoned `RwLock`); `get_year`/`get_or_render_tile` call `.unwrap()` after `position()` | High |
| `store` | `store.rs` | `refresh(&self)` checks WAL existence via `Path::new(&format!("{}-wal", path.display()))` (fragile on non-UTF-8 paths and does not guard against concurrent SQLite reader/writer races) | Medium |
| `store` | `store.rs` | `open_legacy_dir` eagerly decodes **every** `year_XXXX.zst` snapshot into full `WorldSim` on startup (unbounded RAM/CPU on large legacy directories) | High |
| `store` | `store.rs` | `open_sqlite` passes `seal_passes: meta.ablations.ablate_passes` and hardcodes `valley_count: 4` when regenerating `StaticBaseGrid` (tight coupling to `auton-worldgen` defaults) | Medium |
| `store` | `store.rs` | `lru` and `tile_cache` are `VecDeque` scanned linearly `O(N)` instead of a proper LRU map; `tile_cache` cap is hardcoded to `128` with no byte-size budget | Low |
| `store` | `store.rs` | `Result<_, String>` everywhere erases error variants (`NotFound`, `Io`, `Sqlite`, `LockPoisoned`) | Medium |
| `export` | `export.rs` | `export_archive_to_parquet` writes directly to final `.parquet` paths without atomic temp-file + rename (leaves truncated/corrupt files on mid-export failure) | High |
| `export` | `export.rs` | `write_provenance_parquet` casts `verb` `i64 as u8` without range check (`0..=255`) | Medium |
| `export` | `export.rs` | `export_archive_to_parquet` uses `files.values().next().unwrap()` and calls `load_snapshot` twice per year for legacy `.zst` directories (once for summaries, once for export) | Medium |
| `export` | `export.rs` | `write_*_batch` builds entire year's columns in memory in a single `RecordBatch` (unbounded peak RAM for multi-million-agent years; should support row-group batching) | Medium |
| `cluster` | `cluster.rs` | `track_communities_across_years` calls `.unwrap()` on `by_year.get_mut(&yr)` and `next_seq.get_mut(&c.layer)` | Medium |
| `cluster` | `cluster.rs` | Phase A/B/C dialect clustering uses hardcoded `Vec::remove(j)` (`O(m^2)` per merge) and `f32` tie-breaks with `1e-6` epsilon | Low |
| `translate` | `translate.rs` | `path.first().unwrap()` / `path.last().unwrap()` guarded only by `path.len() >= 2` | Low |
| `translate` | `translate.rs` | Direct coupling to `auton_sim::YearlySummary`, `auton_mind::{HotAgentState, AgentMind, MindSlab}`, `auton_ca::{BaseTileStrata, StructuralAssembly}` prevents compiling/testing `auton-translate` independently | High |
| `graphs` | `graphs.rs` | Dead statement `let _ = CommunityLayer::Social;` and hardcoded `max_nodes = 8_000` with no configuration | Low |
| `all` | `src/` | Zero `unsafe` blocks found in `legacy_ref/auton-translate/src/` (clean!) | Info |

**Dead / Obsolete Code Paths**:
- `let _ = CommunityLayer::Social;` in `graphs.rs`
- `let _ = CommunityLayer::Dialect;` and `let _ = translate_option;` in `server.rs`
- `legacy_ref/auton-translate` uses `Result<_, String>` uniformly across public APIs instead of a structured error enum.

---

## 3. Quantitative Invariants & Regression Floor

1. **Anti-Bias Prose Rules (`translate` & `synopsis`)**:
   - Output of `translate_grammar_expr`, `translate_option`, `translate_tile`, `translate_agent`, `translate_community`, `translate_assembly`, and all 6 chapters of `synthesize_world_story` must NEVER contain banned anthropocentric terms (case-insensitive):
     - Translator banned set: `kingdom`, `empire`, `tribe`, `citizen`, `law`, `religion`, `money`, `gold standard`, `marriage`, `nuclear family`, `empty-handed`, `even-tempered`, `feared rival`, `built shelter`, `settlement or craft`.
     - Story banned set: `tribe`, `chief`, `king`, `queen`, `sword`, `spear`, `shield`, `temple`, `village`, `city`, `kingdom`, `religion`, `priest`, `soldier`, `currency`, `money`, `war`, `wheelwright`, `blacksmith`, `farm`, `pottery`, `bow`.
   - `translate_grammar_expr` terminates on cyclic `ExprNode` graphs (`depth < 6`).
   - `format_symbol_hex` is deterministic 8 uppercase hex chars; `LexiconGlossaryItem.symbol_bits_hex` is 16 uppercase hex chars.
   - `synthesize_chronicle` sets `localized == true && location.is_some()` if and only if backed by a localized peak coordinate.
   - `synthesize_world_story` always returns exactly `6` ordered chapters (`I`..`VI`).

2. **Parquet Round-Trip Schema Parity (`export`)**:
   - Exports all 7 Zstd-compressed files when `include_provenance == true` and source is a SQLite archive: `meta.parquet`, `yearly_summaries.parquet`, `agents.parquet`, `communities.parquet`, `assemblies.parquet`, `social_edges.parquet`, `provenance_edges.parquet`.
   - Exact column counts and Arrow types match Section 1.9 (`meta`: 21 cols / 1 row, `yearly_summaries`: 42 cols / `years.len()` rows, `agents`: 30 cols, `communities`: 12 cols, `assemblies`: 11 cols, `social_edges`: 4 cols, `provenance_edges`: 6 cols).
   - Every exported file reads back via `ParquetRecordBatchReaderBuilder` with exact row counts matching `ExportStats`.

3. **Clustering Stability & Separation (`cluster`)**:
   - Bit-exact determinism: repeated calls to `cluster_year` and `track_communities_across_years` produce identical IDs, memberships, centroids, hulls, and `Split`/`Merge` transitions.
   - Sympatric separation: two weakly bridged dense cliques (`15` agents each, `2` weak cross edges) resolve into `2` distinct `Social` clusters.
   - DBSCAN anti-chaining: two dense settlements (`15` agents each) linked by sparse wanderers spaced `10` tiles apart resolve into `2` distinct `Spatial` clusters.
   - Converged dialect resolution: `600` interleaved agents across 3 tight sub-dialects separated by `0.03` resolve into `3` major `Dialect` clusters (no collapse, no `AgentId`-window shattering).
   - Extinct/empty year: `cluster_year(yr, &[], &[], &BTreeMap::new())` returns empty `Vec`.

4. **Non-Truncated Constellation & Binary Stream (`graphs`, `raster`)**:
   - `build_agent_network` does NOT truncate at legacy 400 nodes; `650` agents yields `truncated == false`, `nodes.len() == 650`, `total_agents == 650`.
   - `MAX_NETWORK_NODES == 8_000`; for `N > 500`, ToM edges are bounded per node (`top-6` positive, `top-3` fear).
   - `encode_agents_bin` emits exact `24`-byte little-endian records capped at `64_000` records.
   - `render_raster` downsamples `1024x1024` to exact `512x512` (`scale == 2`, `rgba.len() == 512 * 512 * 4`) preserving river pixels.
   - `render_xyz_tile` outputs exact `256x256` RGBA (`262_144` bytes).

5. **HTTP & Security Floor (`server`)**:
   - Zero external CDN references (`http://` / `https://`) in `/` HTML shell.
   - All error paths return clean HTTP `400` / `404` without panicking.
   - Extinct zero-population archives return `200` on all summary/overlay/raster/network/culture/tile endpoints.
   - `ServerConfig::default().bind` is `127.0.0.1` loopback.

6. **Procedural SVG (`svg`)**:
   - `render_assembly_svg` emits valid `<svg ...>...</svg>` reflecting `data-joint`, `data-cavity`, and `data-heat-glow` attributes from continuous physics.
   - `render_glyph_svg` clamps output size to `16..=96` px and is deterministic per `u64` bits.

---

## 4. Open Questions (Hostile Critic Pass)

1. **Legacy `year_XXXX.zst` directory support**: Should clean-slate `auton-translate` keep reading legacy `year_XXXX.zst` directories (using `auton-core` v2 snapshots only), or support **only** SQLite archives? Keeping it forces dual-path logic in both `store` and `export` and eager startup scanning unless we add a metadata sidecar.
2. **Public crate decoupling**: Should `auton-translate`'s public API accept self-contained DTOs (as stubbed in `crates/auton-translate/src/lib.rs`, importing only `auton-core::{AblationConfig, ProfileKind}`), or re-export types directly from `auton-sim`, `auton-ca`, and `auton-mind`? Self-contained DTOs prevent sibling-crate contagion and allow isolated testing.
3. **Out-of-bounds XYZ tile status**: When `/api/year/:year/tiles/:layer/:z/:tx/:ty` receives `z > 8` or `tx >= 2^z` / `ty >= 2^z`, should it return HTTP `400`/`404` (strict API contract) or a transparent `256x256` tile with `200` (legacy behavior)?
4. **Malformed `bbox` query parameter**: On `/api/year/:year/agents.bin?bbox=...`, should malformed `bbox` return HTTP `400 InvalidQueryParam` instead of silently ignoring the filter and returning the whole world?
5. **Parquet atomic writes & row-group batching**: Should `export_archive_to_parquet` write to `<name>.parquet.tmp` and atomically rename on close (requiring a cleanup strategy on error), and should `agents.parquet` / `social_edges.parquet` split large years into fixed row-group chunks (e.g., `65_536` rows) matching `provenance_edges.parquet`?
6. **Bind address enforcement**: Should `serve()` hard-reject non-loopback addresses unless an explicit opt-in flag (e.g., `allow_non_loopback: bool`) is set on `ServerConfig`?
7. **`api_community` path history**: Legacy `server.rs` returned only a 1-point path for the current year even when `RunIndex` tracks multi-year trajectories. Should `WorldStore` cache cross-year community paths so `/api/community/:cid` returns the full trajectory?
