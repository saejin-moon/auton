# `unosim-translate` — Read-Only Graphical & Textual Translation Layer Design

**Date:** 2026-12-03 (updated 2026-12-04)
**Status:** Approved
**Approach Selected:** Approach A — Read-only Rust crate (`crates/unosim-translate`) reading a single-file SQLite world archive (`world.sqlite` with seed-regenerated static terrain + dynamic Zstd keyframes) and serving server-rendered Rust views (`axum` + `maud` typed Rust HTML macros, zero `.html` files) plus a minimal `<canvas>` interaction script over `127.0.0.1` via `unosim-cli view`.

---

## 1. Intent & Why

`unosim` V5 now runs a verified, deterministic, zero-LLM emergent world kernel adhering to all six Guiding Mottos. Terminal summary counters (`assemblies=1785`, `maxT=1257.7C`, `options=576`, `dialect_div=0.04`) leave both researchers and curious observers blind to *what actually happened*: whether survivors formed coexisting communities or wandered solo, what their multi-node assemblies physically look like, what their learned routines and signals mean, and how lineages diverged across basins.

`unosim-translate` solves that legibility gap as a **strictly read-only observer** over a **single-file SQLite world archive** (`world.sqlite`, storing structured metadata, yearly summaries, localized peaks, exact birth/assembly provenance, and compact seed-stripped dynamic keyframes—with legacy fallback support for reading existing `.zst` snapshot directories). It serves two audiences with one unified foundation:
1. **Researchers:** Inspecting exact physical chemistry, continuous geometry, `EvoMind` thoughts/habits/ASTs, social/kinship networks, evolutionary trait drift, and side-by-side counterfactual ablation diffs (`--ablate-*`).
2. **Explorers & Future Forever-Running Public Web View:** Navigating a living, layered continental map, scrubbing through decades of history, reading unbiased narratives of communities and individuals, and inspecting procedural drawings of emergent physical artifacts—using the exact same web UI and API that can later point at a live persistent world server.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals (V1)
- **Default Toggleable Layered Map:** Geographical base (topography/hillshade, rivers/water, biomes, flora, temperature/fires, excavated strata, walls/roofs) + **overlapping non-Westphalian communal overlays** + **field heatmaps** (scent plumes, temperature, pathogens, weathered marks, trail compaction, EM pulses) + clickable organism and artifact markers + yearly time scrubber (`Y0..YN`).
- **Deep Click-to-Inspect at Every Scale ("Dream Big, See Small"):**
  - *Tile:* geology (8 subsurface strata layers + excavation depth), microclimate, water, flora, pathogens, scent composition, weathered marks, loose items, walls/roofs.
  - *Community / Emergent Cluster:* members, spatial footprint & **migration path over time**, splits/mergers, biological profile, dominant dialect/lexicon/habits.
  - *Individual Organism:* life timeline & path over time, lineage/co-parent links, evolved `Genome64` traits, **thoughts** (`TypedOption` routines, `GrammarExpr` ASTs, `Episode` memories, `TomModel` bonds), and **communication** (`Lexicon`, `dialect_vec`, signal channel).
  - *Physical Artifact (`StructuralAssembly` / `WorldItem`):* **procedural SVG graphics** derived directly from continuous `PhysicalGeometry`, `MatterComp`, `JointKind`, thermal glow, and cavity fluids (zero hardcoded tool sprites).
- **Five Focused Tabs:**
  1. **Map** *(default)*
  2. **Chronicle** *(world, community, and individual history)*
  3. **Network & Evolution** *(agent social/lineage/dialect node-graph + `Genome64` trait evolution curves)*
  4. **Culture & Mind** *(interactive node-graph connecting communities, dialects, shared `Lexicon`/mark glyphs, and widespread `TypedOption` traditions)*
  5. **Lab / Compare** *(side-by-side counterfactual run comparison for ablations, with divergence charts, soundness metrics, and local reproduction CLI command)*
- **Zero-LLM, Unbiased 3-Tier Translation:** Global toggle between **Narrative** (readable deterministic prose synthesized from verified deltas), **Field Journal** (concise structured observational prose), and **Raw Evidence** (exact numbers, chemistry, ASTs, and `Genome64` loci), with 1-click "Inspect Evidence" on narrative entries.

### Non-Goals (Deferred Past V1)
- Standalone **Artifact Atlas / Visual Gallery** tab (procedural SVG artifact rendering is still included inside the Map/Entity inspector drawer in V1).
- Live streaming WebSocket / real-time tick-by-tick playback while the simulation steps (V1 reads completed `.zst` yearly snapshots; the API/UI structure stays compatible with live snapshot polling later).
- Writing back to or mutating simulation state from the UI (no god-mode edits).
- Tick-by-tick fine-grained movement/communication trail logging inside `unosim-sim` (V1 derives cross-year paths and chronicles from yearly dynamic keyframes, `yearly_summaries`, `yearly_peaks`, and `provenance_edges` inside `world.sqlite`, with future deterministic tick-by-tick replay enabled by stepping forward from any saved keyframe).

### Anti-Goals (Failure Conditions Even If It Technically Works)
- **Westphalian Territorial Bias:** Never partition the map into mutually exclusive solid-colored nation-state polygons. Coexisting, sympatric, nomadic, or overlapping cultural/social groups sharing the same valley must render cleanly as overlapping soft contours, stipples, or network overlays.
- **Anthropocentric / Western Labels:** Never call emergent clusters "Kingdoms," "Empires," "Tribes," "Citizens," "Laws," or "Religions," and never attach human moral/motive assumptions to `ApplyForce`, `Mate`, or `EmitSignal`. Every lineage (solitary ectotherms, asexual climbers, social endotherms, etc.) receives equal neutral descriptive translation.
- **LLMs or Cloud Calls:** Zero neural language models, zero external CDNs/fonts/scripts, zero outbound HTTP requests. Everything runs 100% offline locally.
- **Determinism / Kernel Contamination:** `unosim-translate` must never alter simulation physics, RNG streams, `StateHashView`, or `SNAPSHOT_SCHEMA_VERSION = 5` compatibility (`soundness.rs` Zstd reload test remains untouched). The only addition inside `unosim-sim` is a strictly read-only, `#[serde(skip)]` `YearlyPeakTelemetry` observer updated in canonical order plus a `DynamicWorldKeyframe` serializer (stripping static `grid.base` and `portals` and reattaching them from deterministic `generate_world` on load); HTTP crates remain strictly isolated inside `crates/unosim-translate`.

---

## 3. Constraints & Motto 1–6 Compliance

- **Memory & Disk Budget (`<= 16 GB` RAM):** Static `grid.base` (`1,048,576` tiles on `1024x1024`, ~`18 MB` compressed) never changes after Year 0 and is regenerated **once** from `(world_seed, grid_width, grid_height, climate, ablate_passes)` when opening an archive. Each yearly keyframe in `world.sqlite` stores only the dynamic state (`active_chunks`, `chunks`, `assemblies`, `active_em_pulses`, `wheel`, slot tables, counters), cutting `1024x1024` snapshot size from ~`26 MB` to ~`1–6 MB`. `unosim-translate` uses a **bounded LRU cache** of `2` hydrated dynamic keyframes (+ `1` for `--compare`) paired with the single shared `grid.base`, plus a compact **Cross-Year Index** built quickly from SQLite tables (`world_meta`, `yearly_summaries`, `yearly_peaks`, `provenance_edges`) and single-pass keyframe scans.
- **Zero External Toolchain / Zero Cloud / Zero Raw `.html` Files:** All 5 tabs, layouts, Chronicles, Inspector drawers, and procedural artifact SVGs are server-rendered in compile-time-checked Rust via `maud` macros served by `axum` (`tokio` current-thread runtime). Only the interactive `<canvas>` pan/zoom map and drag/zoom force-directed node graphs use a minimal embedded vanilla JS helper (`include_str!`)—no Node.js, npm, WASM toolchain, or external CDN fetches.
- **Strict Localhost Binding:** Server defaults to `127.0.0.1:8080` (configurable via `--bind` / `--port`), with `axum`/`tokio`/`maud` isolated strictly inside `crates/unosim-translate` so core simulation crates keep zero network dependencies.
- **Deterministic Read-Only Analytics:** Clustering, community ID assignment across years, narrative generation, and SVG layout must use `BTreeMap` / canonical sorted `Vec` (zero `HashMap` iteration-order nondeterminism) so the same archive always produces identical community IDs, glyphs, and chronicles.

---

## 4. Approaches Considered

| Approach | Summary | Tradeoffs | Decision |
| --- | --- | --- | --- |
| **A: Read-only Rust Crate (`unosim-translate`) + Embedded Local Web UI** | Loads `.zst` snapshots directly with workspace Rust types; runs clustering, SVG synthesis, and zero-LLM narrative in Rust; serves JSON + compact binary rasters over localhost to an embedded HTML5 Canvas/SVG web app. | Adds one tiny localhost HTTP crate strictly in `unosim-translate`. Directly scales to the future forever-running public web view and handles `1024x1024` on-demand tile/entity drill-down without gigabytes of pre-exported JSON. | **Selected** |
| **B: Native Desktop GUI (`egui` / `eframe`)** | Pure Rust desktop window reading snapshots in memory with zero HTTP crates. | Does not carry over to a public forever-running web view (would require a full UI rewrite or huge WASM bundles). Rich searchable chronicles and interactive force-directed node graphs are clunkier in immediate-mode GUIs. | Rejected |
| **C: Static Offline HTML Exporter (`export-web`)** | Batch-compiles snapshots into static HTML/JSON/PNG files with zero server crates. | Pre-exporting per-tile details for 20–100 years of `1024x1024` worlds explodes disk size and limits arbitrary on-demand drill-down and interactive Lab comparisons. *(Can be added later as an optional static paper-archive mode reusing Approach A's frontend.)* | Deferred |

---

## 5. System Architecture & Specification

### 5.1 Workspace Layout, Single-File SQLite World Archive & CLI Entrypoint
- **New crate:** `crates/unosim-translate`
  - Depends on `unosim-core`, `unosim-ca`, `unosim-mind`, `unosim-sim`, `unosim-worldgen`, `rusqlite` *(already bundled in `Cargo.lock`)*, `serde`, `serde_json`, `axum`, `tokio` (single-thread / lightweight net features), `maud`.
  - Pure library core (`archive`, `index`, `cluster`, `translate`, `svg`, `raster`, `compare`) cleanly separated from the `axum` + `maud` web layer (`views`, `server`) so unit tests and future static exporters can call it directly without HTTP.
- **Single-File SQLite World Archive (`world.sqlite` — zero `.zst` or `.json` files on disk):**
  Stored via `rusqlite` inside `unosim-sim` (`WorldArchive` / extended `ChronicleDb`) with five clean tables:
  1. `world_meta (key TEXT PRIMARY KEY, value TEXT)` — `schema_version`, `world_seed`, `grid_width`, `grid_height`, `profile`, `initial_agents`, climate scalars, and all 10 `ablate_*` booleans.
  2. `yearly_summaries (year INTEGER PRIMARY KEY, ...)` — typed columns matching `YearlySummary` (population, births/deaths/migrations, evolved genome means, repro/loco counts, assembly/temp/pathogen/cognitive totals) for instant millisecond timeline loading without decompressing blobs.
  3. `yearly_peaks (year INTEGER PRIMARY KEY, max_temp_c, max_temp_x, max_temp_y, peak_pathogen, peak_pathogen_x, peak_pathogen_y, max_current_a, max_current_x, max_current_y, max_current_asm_id, max_altitude_m, max_altitude_x, max_altitude_y, max_altitude_asm_id)` — localized intra-year hotspots populated from `#[serde(skip)] YearlyPeakTelemetry` on `WorldSim`.
  4. `provenance_edges (edge_id, tick, actor_id, verb, target_id, cause_edge_id)` — exact birth `(parent_a, parent_b, child_id)` and assembly creation provenance (flushed in full via `ProvenanceRing::flush_all()` on archive commit so zero edges remain stuck in RAM).
  5. `snapshots (year INTEGER PRIMARY KEY, keyframe_blob BLOB)` — Zstd-compressed `bincode` `DynamicWorldKeyframe` (all dynamic CA `active_chunks`, organisms, fauna, items, assemblies, timing wheel, slot pools—omitting static `grid.base` and `portals`, which are deterministically regenerated once from `world_meta` on open!).
- **CLI updates in `crates/unosim-cli/src/main.rs`:**
  - `unosim-cli sweep --archive <FILE.sqlite>` writes all 5 tables atomically into one portable `.sqlite` world archive (zero `.zst` or `.json` files on disk!). Legacy `--snapshot-dir` remains optional if someone explicitly wants standalone `.zst` files.
  - New viewer command:
    ```
    unosim-cli view --archive <FILE.sqlite> [--compare <FILE.sqlite>] [--port 8080] [--bind 127.0.0.1]
    ```
    *(Also accepts a directory path containing legacy `year_*.zst` files as a fallback so our existing `runs/probe_256_20y/` and `runs/probe_1024_10y/` runs open directly with honest `Genome64` genetic-similarity edges and unlocalized world-wide record deltas!)*

### 5.2 Seed Regeneration, Cross-Year Index & LRU Cache
On startup, `WorldStore::open(primary_path, compare_path)`:
1. **Single Static Base Regeneration:** Reads `world_meta` from `world.sqlite`, calls `unosim_worldgen::generate_world` **once** per archive to reconstruct static `grid.base` (`BaseTileStrata`) in RAM (~`40 MB` for `1024x1024`) and keeps it shared across all years.
2. **Fast Indexing:** Reads `yearly_summaries`, `yearly_peaks`, and `provenance_edges` straight from SQLite in milliseconds, then streams each year's compact `DynamicWorldKeyframe` blob one at a time to extract `AgentYearRecord`s, `AssemblyYearRecord`s, overlapping communities, cross-year paths, and `ChronicleEvent`s into `TimelineIndex`, dropping each keyframe immediately after indexing (peak startup RAM = base terrain + 1 keyframe).
3. **`TimelineIndex` stores per year:**
   - Global `YearlySummary` plus optional localized `YearlyPeakTelemetry` from `yearly_peaks`.
   - Compact `AgentYearRecord` per alive organism: `AgentId`, `(x, y, z)`, `age_ticks`, `Genome64` bytes (for genetic-similarity fallback), mass, thermal pref, endothermy, affiliation polarity, repro mode, loco mode, signal channel, `dialect_vec`, active-gestation `co_parent_id`, exact `parent_a`/`parent_b` (from `provenance_edges` when present), `mounted_assembly`, and assigned community IDs.
   - Compact `AssemblyYearRecord` per live assembly: `AssemblyId`, `(x_m, y_m, z_m)`, node count, total mass, peak temp, EMF, hollow/fluid flags.
   - **Emergent Communities** for that year (across all three overlapping overlay types) + cross-year lineage links (continuous IDs, splits, merges).
   - **Typed `ChronicleEvent`s** synthesized from `year[t-1] -> year[t]` deltas and localized `yearly_peaks` (explicitly separating **Localized Intra-Year Peak / Snapshot-Active Anomaly** with clickable `(x, y)` coordinates from **Unlocalized World-Wide Record Delta** when reading legacy `.zst`-only folders).
4. **LRU Cache:** Serves on-demand deep queries (full tile strata, full `ColdAgentMind` thoughts/ASTs/lexicon/episodes, full `StructuralAssembly` node/joint graphs, and per-year map rasters) from an LRU cache of `2` hydrated dynamic keyframes (+ `1` for `--compare`), paired with the single shared `grid.base`.

### 5.3 Deterministic Overlapping Communal Clustering (Non-Westphalian)
To represent coexisting, sympatric, or nomadic groups honestly without mutually exclusive political borders, `cluster.rs` computes **three independent, toggleable community layers** per year (each deterministic and canonically ordered; clustering algorithms below are settled as architect calls so real snapshots resolve distinct overlapping communities rather than collapsing into a single giant blob):
1. **Social-Bond Clusters (`social`, architect call):** Undirected weighted graph over alive organisms where an edge between `A` and `B` has weight `w = valence_ema.max(0.0) + attachment` whenever `valence_ema > 0.05 || attachment > 0.10`. Communities are extracted via **damped synchronous weighted label propagation** (fixed `16` iterations, canonical tie-break by lowest `AgentId`, minimum cluster size `>= 2`; solitary organisms remain unclustered rather than forced into fake groups).
2. **Dialect / Cultural Clusters (`dialect`, architect call):** Deterministic agglomerative clustering on `dialect_vec` using an **adaptive distribution-aware distance threshold** `tau = clamp(0.65 * median_pairwise_dialect_dist, 0.04, 0.35)` with pairwise effective distance `d_eff = d_dialect * (1.0 - 0.35 * lexicon_jaccard)` when peers share `Lexicon` waveforms (`min size >= 2`). This keeps Year 0 founders from staying unclustered while preventing converged late-year runs (`mean_dialect_divergence ~ 0.04`) from collapsing into one world-spanning blob. Two dialect groups living on the exact same tiles produce **overlapping** footprints.
3. **Spatial Co-Habitation Hulls (`spatial`):** Deterministic DBSCAN-style spatial density clustering (radius `<= 16` tiles, `min_pts >= 2`) representing physical aggregation zones (e.g., fertile river valleys or hearth clusters), rendered as soft semi-transparent contours.

**Cross-Year Identity Tracking:** Between `Y_{t-1}` and `Y_t`, clusters of the same layer are matched deterministically by Jaccard overlap of member `AgentId`s (with centroid proximity fallback `<= 16` tiles when `> 50%` of members are newly born `age_ticks < TICKS_PER_YEAR`):
- Best match `>= 0.25` inherits the parent community ID (`C-S01`, `C-D03`, etc.).
- One prior community splitting into `>= 2` successors emits a `CommunitySplit` event; `>= 2` prior communities merging into one emits a `CommunityMerge` event.
- Every community records a `path: Vec<(u32, f32, f32, usize)>` (`(year, centroid_x, centroid_y, member_count)`) so clicking any community draws its historical path across the Map!

### 5.4 Zero-LLM 3-Tier Translation Engine (`translate.rs`)
All text is generated deterministically in Rust from structured state—zero LLMs, zero hardcoded human institutions:
- **Mode 1: `Narrative`** — Neutral documentary-style sentences synthesized from verified facts and deltas:
  - *With `chronicle.sqlite` (`yearly_peaks` localized):* *"In Year 4, combustion near tile (712, 204) reached 1,257.7°C; Social Cluster S02 shifted 28 tiles southeast along the river with all four reproductive modes active."*
  - *Without `chronicle.sqlite` (older `.zst`-only snapshots):* *"In Year 4, a new world-wide thermal record of 1,257.7°C was recorded (unlocalized intra-year peak); Social Cluster S02 shifted 28 tiles southeast."*
  Every sentence links to its exact `evidence` object.
- **Mode 2: `Field Journal`** — Compact, scannable observational cards with standardized biological/physical descriptors (e.g., *`#142 · 78 kg social endotherm (pref 24°C, tactile, hermaphrodite, age 9.4y) · holding 0.5 kg sharp siliceous stone`*).
- **Mode 3: `Raw Evidence`** — Verbatim structured readouts (`MatterComp` elemental grams, `PhysicalGeometry` 8 floats, `Genome64` decoded traits, `ExprNode` AST tree, `ForwardTransition` top entries, `TomModel` edges).

**Translating Thoughts & Communication:**
- `TypedOption`: renders step sequence (`Grasp → ApplyForce → Bind`), external initiation/termination context bits decoded via `quantize_external_scene` bitfields (e.g., *`when [flora high, holding hard mineral, near assembly]`*), usage count, and mean reward.
- `GrammarExpr`: recursively pretty-prints AST nodes (`SensorPred`, `MotorAtom`, `Seq`, `Cause`, `Cond`, `Neg`, `Loop`, `ExpectOther` with `PeerPattern`) into neutral readable clauses.
- `Lexicon` & `PhysicalMark`: renders a deterministic **procedural geometric glyph SVG** hashed from `waveform_bits` / `motif_bits` alongside its decoded `GrammarExpr` translation, confidence, and how many organisms share that symbol.

### 5.5 Procedural Artifact SVG Renderer (`svg.rs`)
Generates clean standalone inline SVGs directly from `StructuralAssembly` (and `WorldItem`) physics:
- **Nodes:** Size from `cbrt(volume_m3)`, elongation from `eccentricity`, bend/arch from `curvature`, inner ring/cutout from `hollowness`, sharp faceted tip vs. rounded contour from `edge_radius_m`, stipple/mesh pattern from `porosity`, spiral hatch from `helicity`, and base color/metallic sheen from dominant periodic elements in `MatterComp` (e.g., Fe steel-gray, Cu warm copper, Au gold, C charcoal, Si sandy quartz, organic green-brown) + red/orange/white thermal glow when `temp_k > 450 K` + visible liquid fill inside hollow cavities when `cavity_fluid.total_grams() > 1.0`.
- **Joints:** Distinct stroke styles per `JointKind` (`Rigid` solid bar, `AxleHinge` pivot circle, `FlexibleTether` curved rope line, `SealedCavity` double-walled collar, `ConductiveTouch` copper bridge with spark indicator when `circuit_current_a.abs() > 0.01`, `CompliantGap` spring zigzag).

### 5.6 Server-Rendered `maud` Routes & Binary Raster / Partial API (`server.rs`, `views.rs`)
All endpoints are read-only `GET` requests served from `127.0.0.1` via `axum`:
- **Full Server-Rendered Tab Pages (`maud` HTML):**
  - `GET /` (Map tab, default), `GET /chronicle`, `GET /network`, `GET /culture`, `GET /lab` — all accept `?year=Y&mode=narrative|field|raw` (plus tab filters), sharing one typed Rust layout shell (`views::page_shell`).
  - `GET /assets/app.js`, `GET /assets/style.css` — minimal embedded CSS + interactive `<canvas>` pan/zoom map & force-directed graph helper (`include_str!`).
- **Server-Rendered Inspector Partials (`maud` HTML fragments injected into the Map Inspector Drawer without full page reloads):**
  - `GET /partial/tile?year=Y&x=X&y=Y&mode=...&run=primary|compare`
  - `GET /partial/agent/:id?year=Y&mode=...&run=...`
  - `GET /partial/community/:cid?year=Y&mode=...&run=...`
  - `GET /partial/assembly/:aid?year=Y&mode=...&run=...` (includes inline procedural SVG directly from `svg.rs`!)
- **Compact Data Endpoints for `<canvas>` Map & Force-Directed Graphs:**
  - `GET /api/meta` — World dimensions (`width`, `height`, `tile_meters`), available years, primary & compare archive metadata, `AblationConfig` for each run, biome/layer legends.
  - `GET /api/year/:y/raster/:layer[?run=primary|compare]` — Compact binary `application/octet-stream` RGBA pixel grid (`W x H`, or capped at `512x512` max-pooled mip for `1024x1024` fast overview) for Geo (`terrain`, `biomes`, `flora`, `temperature`, `structures`) and Heatmaps (`scent`, `pathogens`, `compaction`, `marks`, `em_pulses`).
  - `GET /api/year/:y/overlay[?run=primary|compare]` — Alive organisms, live assemblies, and the 3 overlapping communal cluster layers (`social`, `dialect`, `spatial`) with polygon/hull vertices & centroids + optional selected entity historical path polyline.
  - `GET /api/network/:y[?run=...]` — Agent node-link graph data for the interactive `<canvas>` force layout.
  - `GET /api/culture/:y[?run=...]` — Culture & Mind node-link graph data for the interactive `<canvas>` force layout.

### 5.7 Five-Tab Web UI Layout

```
+------------------------------------------------------------------------------+
| unosim-translate  [Map] [Chronicle] [Network & Evolution] [Culture] [Lab]    |
| Year: [|<] [<] [===●======= Y004 / Y020 ===] [>] [Play]   Mode: [Narr|Fld|Raw]|
+------------------------------------------------------------------------------+
| LAYERS (Map tab)  |                                   | INSPECTOR DRAWER     |
| Geo Base:         |                                   | (Tile / Community /  |
|  (•) Terrain      |      Interactive Layered          |  Individual /        |
|  ( ) Biomes       |      HTML5 <canvas> Map           |  Artifact)           |
|  ( ) Flora        |                                   |                      |
|  ( ) Temp/Fire    |   - Pan & zoom                    | [Procedural SVG]     |
| Communal (multi): |   - Overlapping translucent       |                      |
|  [x] Social Bonds |     communal hulls / contours     | Narrative summary    |
|  [x] Dialects     |   - Selected community/agent      | + Inspect Evidence   |
|  [ ] Spatial      |     historical path polyline      |                      |
| Heatmaps (multi): |   - Clickable organisms,          | Thoughts / Signals / |
|  [x] Scent Plumes |     assemblies, & tiles           | Bonds / Life Path    |
|  [ ] Pathogens    |                                   |                      |
|  [ ] Marks/Trails |                                   |                      |
+------------------------------------------------------------------------------+
```

1. **Map *(default)*:** Left layer-toggle sidebar (1 radio Geo Base + independent checkboxes for overlapping Communal overlays, Heatmaps, and Markers), central pan/zoom `<canvas>`, and collapsible right Inspector Drawer. Clicking a community or individual highlights its **historical path polyline** across years directly on the map.
2. **Chronicle:** Reverse- or forward-chronological world history with category filters (`Demographic`, `Ecological/Epidemic`, `Thermal/Material`, `Communal`, `Cultural`) and entity filters (click any community/agent link to jump straight to it on the Map or Inspector).
3. **Network & Evolution:** Split view—top/left interactive Canvas/SVG force-directed **Agent Network Graph** (nodes colored by community, endothermy, or repro mode; edge toggles for `TomModel` positive/fear bonds, exact lineage or `Genome64` genetic similarity—clearly badged—and shared dialect; click a node to inspect), paired with bottom/right **Evolutionary Trait Charts** (`Y0..YN` trajectories of mass, thermal preference, endothermy, affiliation polarity, and stacked repro/loco/channel counts).
4. **Culture & Mind:** Interactive bipartite/multi-type **Cultural Network Graph** linking Communities ↔ Shared `Lexicon`/Mark Glyphs ↔ Recurring `TypedOption` Habits, paired with a searchable translated Glossary & Habit table (showing glyph SVGs and decoded `GrammarExpr` rules).
5. **Lab / Compare:** When `--compare-dir` is supplied, renders side-by-side ablation diff badges (which `--ablate-*` flags differ), overlaid `Y0..YN` divergence charts, **two side-by-side pan/zoom-locked Map canvases** *(architect call: reuses `?run=primary|compare` directly and handles differing seeds or grid sizes cleanly without a separate diff-raster endpoint)*, and exact CLI commands to reproduce or fork either run locally. When no `--compare-dir` is supplied, displays single-run soundness/summary diagnostics and instructions for launching with `--compare-dir <DIR>`.

---

## 6. Left to the Builder

The following details are explicitly left to the implementation plan and builder:
- Exact visual palette, typography, dark/light styling, and responsive CSS layout.
- Exact force-directed graph physics constants, node repulsion/damping, and viewport culling thresholds for large populations.
- Exact raster mip downsampling cutoff (e.g., full-res up to `512x512`, `2x` downsampled overview for `1024x1024` with exact tile-coordinate mapping on click).
- Exact LRU cache capacity and internal concurrency locking (`Mutex` / `RwLock`) around `SnapshotStore`.
- Exact deterministic clustering tie-breaker tolerances and convex/alpha-hull smoothing math.
- Unit and integration test suite organization (including tests verifying zero `HashMap` nondeterminism, zero-LLM template output neutrality, overlapping sympatric cluster rendering, and live loading of `runs/probe_256_20y/`).
