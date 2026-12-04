# `unosim-translate` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the strictly read-only, zero-LLM graphical & textual translation layer (`crates/unosim-translate`) backed by a single-file SQLite world archive (`world.sqlite` with seed-regenerated terrain + dynamic Zstd keyframes) and served as a 5-tab server-rendered Rust web app (`axum` + `maud` + minimal `<canvas>` interaction helper) via `unosim-cli view`.

**Architecture:** `unosim-sim` gains a `#[serde(skip)] YearlyPeakTelemetry` observer, a seed-stripped `DynamicWorldKeyframe` serializer, and a 5-table `WorldArchive` SQLite writer (`world_meta`, `yearly_summaries`, `yearly_peaks`, `provenance_edges`, `snapshots`) preserving 100% V5 `.zst` compatibility and bit-exact determinism. `crates/unosim-translate` reads either a `world.sqlite` archive or a legacy `.zst` directory via a bounded LRU keyframe cache, computes deterministic non-Westphalian overlapping clusters, 3-tier zero-LLM translations, procedural artifact/glyph SVGs, binary RGBA rasters, and agent/culture networks, and serves them over `127.0.0.1` via `axum` + `maud` typed Rust HTML macros with zero external CDNs or Node/WASM toolchains.

**Tech Stack:** Rust 2024 workspace, `rusqlite` (bundled SQLite, already in `Cargo.lock`), `zstd` + `bincode` (already in `Cargo.lock`), `axum`, `tokio` (minimal `rt` + `net` + `macros`), `maud`, `serde` + `serde_json`, embedded HTML5 `<canvas>` + CSS (`include_str!`).

**Spec:** [docs/superpowers/specs/2026-12-03-unosim-translate-design.md](file:///home/moose/git/unosim/docs/superpowers/specs/2026-12-03-unosim-translate-design.md)

## Global Constraints

- **Zero LLMs, zero cloud, zero external CDNs:** No outbound network calls, no external fonts/scripts, no Node.js/npm/WASM toolchain, and zero neural language models.
- **Core crate isolation (Motto 1):** `axum`, `tokio`, `maud`, and `serde_json` live strictly inside `crates/unosim-translate` (never added to `unosim-core`, `unosim-ca`, `unosim-worldgen`, `unosim-mind`, or `unosim-sim`).
- **Determinism & V5 schema preservation:** Zero changes to simulation physics, RNG streams, `StateHashView`, or `SNAPSHOT_SCHEMA_VERSION = 5` binary format; `cargo test --release --workspace` (all 30 existing tests including 13 soundness checks) must keep passing with 0 warnings.
- **Deterministic read-only analytics:** Use `BTreeMap` / `BTreeSet` / sorted `Vec` everywhere in `unosim-translate` (zero `HashMap`/`HashSet` iteration-order nondeterminism).
- **Non-Westphalian & de-biased copy (Mottos 2, 5, 6):** Never render mutually exclusive political territory partitions; never use anthropocentric/Western institutional labels (`Kingdom`, `Empire`, `Tribe`, `Citizen`, `Law`, `Religion`).
- **Bounded RAM (`<= 16 GB`):** Regenerate static `grid.base` once per archive; cap hydrated keyframe LRU cache at `2` keyframes (+ `1` for `--compare`).
- **Zero `.json` or `.zst` clutter for new archive runs:** `unosim-cli sweep --archive <FILE.sqlite>` writes all 5 tables into one `.sqlite` file.

## Review Focus

1. **Extinct years (`population == 0`, e.g., `runs/probe_256_20y` Y13–Y20):** Zero divide-by-zero or empty-slice panics in clustering, trait summaries, graphs, or narrative generation; terrain and lingering assemblies still render. *(Pinned in Tasks 2 & 3.)*
2. **Legacy `.zst`-only directories (no `world.sqlite`, no `provenance_edges`, no `yearly_peaks`):** Opens cleanly via `--archive <DIR>`, explicitly labels network relatedness as `Genome64` genetic similarity, and explicitly marks thermal/pathogen jumps as unlocalized world-wide records. *(Pinned in Tasks 2 & 4.)*
3. **Sympatric overlapping groups & late-year converged dialects (`mean_dialect_divergence <= 0.05`):** Adaptive dialect clustering resolves sub-groups without collapsing into 1 blob, and overlapping social/dialect clusters occupying identical tiles render simultaneously without masking each other. *(Pinned in Task 3.)*
4. **Mismatched `--compare` archives (different year spans, grid sizes, or seeds):** Lab tab aligns on shared years and independently serves both pan/zoom-locked map canvases without panicking. *(Pinned in Task 5.)*
5. **Malformed/OOB HTTP query parameters (`x >= width`, unknown `year`, missing `AgentId`/`AssemblyId`, unknown `layer`):** Server returns clean `400`/`404` responses without panicking any handler. *(Pinned in Task 6.)*

---

## File Structure

- **Modify:**
  - `Cargo.toml` — add `crates/unosim-translate` workspace member and workspace deps (`axum`, `tokio`, `maud`, `serde_json`).
  - `crates/unosim-sim/src/provenance.rs` — add `ProvenanceRing::flush_all(&mut self)` and `ChronicleDb::open_shared` / reader query helpers.
  - `crates/unosim-sim/src/world.rs` — add `YearlyPeakTelemetry`, `#[serde(skip)] pub yearly_peaks`, canonical peak updates + yearly reset, `DynamicWorldKeyframe` strip/hydrate helpers.
  - `crates/unosim-sim/src/lib.rs` — export `archive` module (`WorldArchive`, `ArchiveMeta`, `DynamicWorldKeyframe`, `YearlyPeakTelemetry`).
  - `crates/unosim-cli/Cargo.toml` & `crates/unosim-cli/src/main.rs` — add `--archive <FILE.sqlite>` to `sweep` and new `view --archive <PATH> [--compare <PATH>] [--port 8080] [--bind 127.0.0.1]` subcommand.
  - `TODO.md` — mark Milestone 4 status updated upon completion.
- **Create:**
  - `crates/unosim-sim/src/archive.rs` — 5-table single-file SQLite `WorldArchive` reader/writer (`world_meta`, `yearly_summaries`, `yearly_peaks`, `provenance_edges`, `snapshots`).
  - `crates/unosim-translate/Cargo.toml`
  - `crates/unosim-translate/src/lib.rs` — public exports.
  - `crates/unosim-translate/src/store.rs` — `WorldStore` (SQLite `WorldArchive` + legacy `.zst` folder loader, single static `grid.base` regeneration, bounded LRU keyframe cache).
  - `crates/unosim-translate/src/index.rs` — `TimelineIndex`, `AgentYearRecord`, `AssemblyYearRecord`, cross-year tracking.
  - `crates/unosim-translate/src/cluster.rs` — deterministic overlapping `social`, `dialect`, and `spatial` clustering, soft contour hulls, cross-year ID matching, split/merge detection.
  - `crates/unosim-translate/src/translate.rs` — zero-LLM 3-tier translator (`Narrative` / `FieldJournal` / `Raw`) for organisms, options, `GrammarExpr`, tiles, communities, assemblies, and `ChronicleEvent`s.
  - `crates/unosim-translate/src/svg.rs` — procedural `StructuralAssembly` / `WorldItem` SVG renderer and deterministic `Lexicon`/`PhysicalMark` geometric glyph SVG renderer.
  - `crates/unosim-translate/src/raster.rs` — binary RGBA raster encoders for all 10 map layers with `<= 512x512` mip pooling for `1024x1024`.
  - `crates/unosim-translate/src/graphs.rs` — agent network graph (`TomModel` + lineage/genetic-similarity + dialect) and culture/mind network graph builders.
  - `crates/unosim-translate/src/compare.rs` — counterfactual Lab comparator (`--compare`) with ablation diffs, aligned curves, and local reproduction commands.
  - `crates/unosim-translate/src/views.rs` — compile-time-checked `maud` Rust HTML views for all 5 tabs and all 4 inspector drawer partials.
  - `crates/unosim-translate/src/server.rs` — `axum` router (`build_router`) and `serve(store, bind, port)` localhost server.
  - `crates/unosim-translate/assets/app.js` — minimal zero-dependency `<canvas>` pan/zoom layered map, community/agent path polylines, force-directed node graph, and Lab dual-canvas sync helper.
  - `crates/unosim-translate/assets/style.css` — clean offline stylesheet.

---

### Task 1: Read-Only `YearlyPeakTelemetry`, `DynamicWorldKeyframe` & Single-File SQLite `WorldArchive`

**Files:**
- Create: `crates/unosim-sim/src/archive.rs`
- Modify: `crates/unosim-sim/src/provenance.rs:130-158`
- Modify: `crates/unosim-sim/src/world.rs:160-285, 880-1390, 3530-3771`
- Modify: `crates/unosim-sim/src/lib.rs:1-15`

**Interfaces:**
- Consumes: `WorldSim`, `YearlySummary`, `ChronicleDb`, `ProvenanceRing`, `unosim_worldgen::generate_world`, `zstd`, `bincode`, `rusqlite`.
- Produces:
  - `pub struct YearlyPeakTelemetry` (localized `max_temp_c/x/y`, `peak_pathogen/x/y`, `max_current_a/x/y/asm_id`, `max_altitude_m/x/y/asm_id`)
  - `pub struct DynamicWorldKeyframe` with `WorldSim::to_dynamic_keyframe(&self) -> DynamicWorldKeyframe` and `DynamicWorldKeyframe::hydrate_with_base(self, base: Vec<BaseTileStrata>, portals: PortalGraph) -> WorldSim`
  - `ProvenanceRing::flush_all(&mut self) -> rusqlite::Result<()>`
  - `pub struct ArchiveMeta` and `pub struct WorldArchive` with `create(path, meta)`, `open_readonly(path)`, `write_year(&mut self, year, summary, peaks, keyframe_zst_bytes)`, `write_provenance_batch(&mut self, edges)`, `read_meta()`, `read_years()`, `read_summaries()`, `read_peaks()`, `read_birth_edges()`, `read_keyframe_blob(year)`.
  - `run_sweep_to_archive(config, years, initial_agents, parallel, archive_path, on_year)` in `unosim-sim`.

- [ ] **Step 1: Write failing unit tests in `crates/unosim-sim/src/archive.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::WorldSim;
    use unosim_core::ProfileConfig;

    #[test]
    fn dynamic_keyframe_hydrates_bit_exact_world_hash() {
        let cfg = ProfileConfig::research_default(42, 64);
        let (mut sim, _) = WorldSim::new(cfg.clone(), 40);
        let mut due = Vec::new();
        for _ in 0..288 {
            sim.step_tick(false, &mut due, None);
        }
        let expected_hash = sim.canonical_hash();
        let kf = sim.to_dynamic_keyframe();
        let bytes = encode_keyframe_zst(&kf, 3).expect("encode");
        let decoded = decode_keyframe_zst(&bytes).expect("decode");
        let (base_grid, _) = unosim_worldgen::generate_world(&WorldgenConfig {
            width: cfg.grid_width as u16,
            height: cfg.grid_height as u16,
            seed: cfg.world_seed,
            valley_count: 4,
            seal_passes: cfg.ablations.ablate_passes,
            climate: sim.climate,
        });
        let hydrated = decoded.hydrate_with_base(base_grid.base, sim.portals.clone());
        assert_eq!(hydrated.canonical_hash(), expected_hash);
    }

    #[test]
    fn world_archive_roundtrips_all_five_tables_and_flushes_births() {
        let path = std::env::temp_dir().join(format!("unosim_arch_test_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let cfg = ProfileConfig::research_default(7, 64);
        let _ = crate::world::run_sweep_to_archive(cfg, 1, 40, false, &path, |_, _| {});
        let arch = WorldArchive::open_readonly(&path).expect("open archive");
        let meta = arch.read_meta().expect("meta");
        assert_eq!(meta.world_seed, 7);
        assert_eq!(meta.grid_width, 64);
        assert_eq!(arch.read_years().expect("years"), vec![0, 1]);
        assert_eq!(arch.read_summaries().expect("summaries").len(), 2);
        assert!(arch.read_peaks().expect("peaks").contains_key(&1));
        assert!(!arch.read_keyframe_blob(1).expect("blob").is_empty());
        let _ = std::fs::remove_file(&path);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p unosim-sim archive::tests`
Expected: FAIL (module `archive` / `to_dynamic_keyframe` not defined yet).

- [ ] **Step 3: Implement `ProvenanceRing::flush_all`, `YearlyPeakTelemetry`, `DynamicWorldKeyframe`, and `WorldArchive`**

- In `crates/unosim-sim/src/provenance.rs`: add `pub fn flush_all(&mut self) -> rusqlite::Result<()>` draining both `self.pending_spill` and `self.ring` into `ChronicleDb` so small runs never lose birth/assembly edges in RAM; add `pub fn drain_all(&mut self) -> Vec<(u64, ProvenanceEdge)>` for direct insertion into `WorldArchive`.
- In `crates/unosim-sim/src/world.rs`:
  - Add `#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)] pub struct YearlyPeakTelemetry` tracking `max_temp_c/x/y`, `peak_pathogen/x/y`, `max_current_a/x/y/asm_id: Option<u64>`, `max_altitude_m/x/y/asm_id: Option<u64>`.
  - Add `#[serde(skip)] pub yearly_peaks: YearlyPeakTelemetry` to `WorldSim` (keeping V5 `bincode` layout unchanged!) and update it in canonical Phase 2 / daily CA pass (reset via `self.yearly_peaks = YearlyPeakTelemetry::default()` after each yearly observer call).
  - Implement `DynamicWorldKeyframe` holding `config`, `climate`, `tick`, `active_chunks`, `active_physics_bitmask`, `chunks`, `wheel`, `assemblies`, `active_em_pulses`, `agent_chunk`, `agent_gen`, `free_agent_slots`, `next_item_idx`, and scalar counters (omitting static `grid.base` and `portals`), plus `WorldSim::to_dynamic_keyframe(&self)` and `DynamicWorldKeyframe::hydrate_with_base(self, base, portals)`.
  - Add `run_sweep_to_archive` reusing the exact stepping loop of `run_sweep_with_observer`, committing Year 0 and each year `1..=years` (summary + peaks + keyframe Zstd blob + flushed provenance edges) atomically into `WorldArchive`.
- In `crates/unosim-sim/src/archive.rs`: implement `WorldArchive` with `PRAGMA journal_mode=WAL;`, 5 tables (`world_meta`, `yearly_summaries`, `yearly_peaks`, `provenance_edges`, `snapshots`), `encode_keyframe_zst` / `decode_keyframe_zst` with magic header `UNOSIMKF`, and `BTreeMap` return types.
- In `crates/unosim-sim/src/lib.rs`: export `pub mod archive;` and re-export `ArchiveMeta`, `DynamicWorldKeyframe`, `WorldArchive`, `YearlyPeakTelemetry`, `run_sweep_to_archive`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --release -p unosim-sim`
Expected: PASS (all existing `unosim-sim` tests incl. `soundness` + 2 new `archive` tests pass, 0 warnings).

- [ ] **Step 5: Commit**

```bash
git add crates/unosim-sim/src/archive.rs crates/unosim-sim/src/provenance.rs crates/unosim-sim/src/world.rs crates/unosim-sim/src/lib.rs
git commit -m "feat(sim): add single-file SQLite WorldArchive, DynamicWorldKeyframe, and YearlyPeakTelemetry"
```

---

### Task 2: `crates/unosim-translate` Crate Scaffold, `WorldStore` (SQLite + Legacy `.zst` + LRU) & `TimelineIndex`

**Files:**
- Modify: `Cargo.toml` (add `crates/unosim-translate` to workspace members; add `axum = "0.7"`, `tokio = { version = "1", features = ["rt", "net", "macros"] }`, `maud = { version = "0.26", features = ["axum"] }`, `serde_json = "1"`).
- Create: `crates/unosim-translate/Cargo.toml`
- Create: `crates/unosim-translate/src/lib.rs`
- Create: `crates/unosim-translate/src/store.rs`
- Create: `crates/unosim-translate/src/index.rs`

**Interfaces:**
- Consumes: `WorldArchive`, `ArchiveMeta`, `DynamicWorldKeyframe`, `YearlyPeakTelemetry`, `WorldSim`, `YearlySummary`, `unosim_core::load_snapshot`, `unosim_worldgen::generate_world`.
- Produces:
  - `pub struct HydratedYear` (`year: u32`, `sim_dynamic: DynamicWorldKeyframe` or `WorldSim` view helper exposing `base: &[BaseTileStrata]`, `active_chunks`, `chunks`, `assemblies`, `active_em_pulses`, `config`, `climate`).
  - `pub struct WorldStore` with `open(primary: &Path, compare: Option<&Path>) -> Result<Self, String>`, `primary(&self) -> &RunIndex`, `compare(&self) -> Option<&RunIndex>`, `get_year(&self, run: RunSlot, year: u32) -> Result<Arc<HydratedYear>, String>`, `lru_len(&self, run: RunSlot) -> usize`.
  - `pub struct RunIndex` (`meta: ArchiveMeta`, `years: Vec<u32>`, `has_exact_lineage: bool`, `has_localized_peaks: bool`, `base_grid: Arc<Vec<BaseTileStrata>>`, `summaries: BTreeMap<u32, YearlySummary>`, `peaks: BTreeMap<u32, YearlyPeakTelemetry>`, `birth_parents: BTreeMap<u64, (u64, Option<u64>)>`, `year_agents: BTreeMap<u32, Vec<AgentYearRecord>>`, `year_assemblies: BTreeMap<u32, Vec<AssemblyYearRecord>>`, `agent_paths: BTreeMap<u64, Vec<(u32, u16, u16)>>`).

- [ ] **Step 1: Write failing unit tests in `crates/unosim-translate/src/store.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use unosim_core::{ProfileConfig, save_snapshot};
    use unosim_sim::{WorldSim, run_sweep_to_archive};

    #[test]
    fn store_opens_sqlite_archive_enforces_lru_cap_and_handles_extinct_year() {
        let path = std::env::temp_dir().join(format!("unosim_tr_store_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let cfg = ProfileConfig::research_default(11, 64);
        let _ = run_sweep_to_archive(cfg, 2, 30, false, &path, |_, _| {});
        let store = WorldStore::open(&path, None).expect("open sqlite");
        assert_eq!(store.primary().years, vec![0, 1, 2]);
        assert!(store.primary().has_localized_peaks);
        // Fetch 3 distinct years; LRU cap must stay <= 2
        let _y0 = store.get_year(RunSlot::Primary, 0).expect("y0");
        let _y1 = store.get_year(RunSlot::Primary, 1).expect("y1");
        let _y2 = store.get_year(RunSlot::Primary, 2).expect("y2");
        assert!(store.lru_len(RunSlot::Primary) <= 2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn store_opens_legacy_zst_directory_with_extinct_year_safely() {
        let dir = std::env::temp_dir().join(format!("unosim_tr_zst_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let cfg = ProfileConfig::research_default(13, 64);
        let (mut sim, _) = WorldSim::new(cfg, 10);
        save_snapshot(&dir.join("year_0000.zst"), &sim, 1).expect("y0");
        // Simulate an extinct Year 1 snapshot (Review Focus #1 & #2)
        for ch in &mut sim.chunks {
            ch.hot.clear();
            ch.cold.clear();
            ch.held_matter.clear();
            ch.repro_cooldown_tick.clear();
        }
        save_snapshot(&dir.join("year_0001.zst"), &sim, 1).expect("y1");
        let store = WorldStore::open(&dir, None).expect("open legacy dir");
        assert_eq!(store.primary().years, vec![0, 1]);
        assert!(!store.primary().has_exact_lineage);
        assert!(!store.primary().has_localized_peaks);
        assert_eq!(store.primary().summaries[&1].population, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p unosim-translate store::tests`
Expected: FAIL (crate `unosim-translate` not created yet).

- [ ] **Step 3: Scaffold `crates/unosim-translate` and implement `store.rs` and `index.rs`**

- Create `crates/unosim-translate/Cargo.toml` depending on `unosim-core`, `unosim-ca`, `unosim-mind`, `unosim-sim`, `unosim-worldgen`, `rusqlite`, `serde`, `serde_json`, `axum`, `tokio`, `maud`.
- Implement `store.rs`:
  - `WorldSource::SqliteArchive(PathBuf)` (single `generate_world` call for shared `Arc<Vec<BaseTileStrata>>`, reads `world_meta`, `yearly_summaries`, `yearly_peaks`, `provenance_edges`, and streams each `snapshots` blob once to build `RunIndex`).
  - `WorldSource::LegacyZstDir(BTreeMap<u32, PathBuf>)` (detects `year_XXXX.zst` files, reuses `grid.base` from the first snapshot, marks `has_exact_lineage = false`, `has_localized_peaks = false`).
  - Bounded `Mutex<VecDeque<(u32, Arc<HydratedYear>)>>` LRU cache capped at `2` for `Primary` and `1` for `Compare`.
- Implement `index.rs`: `AgentYearRecord`, `AssemblyYearRecord`, `RunIndex`, deterministic `extract_year_records` (guarding `population == 0` cleanly with zero div-by-zero).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p unosim-translate store::tests`
Expected: PASS (both tests pass, 0 warnings).

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/unosim-translate
git commit -m "feat(translate): scaffold unosim-translate crate with WorldStore LRU cache and TimelineIndex"
```

---

### Task 3: Deterministic Non-Westphalian Overlapping Communal Clustering (`cluster.rs`)

**Files:**
- Create: `crates/unosim-translate/src/cluster.rs`
- Modify: `crates/unosim-translate/src/index.rs` (attach `communities` and `community_transitions` onto `RunIndex`)
- Modify: `crates/unosim-translate/src/lib.rs`

**Interfaces:**
- Consumes: `AgentYearRecord`, `HydratedYear` (`TomModel`, `dialect_vec`, `Lexicon` waveforms, `(x, y)`).
- Produces:
  - `pub enum CommunityLayer { Social, Dialect, Spatial }`
  - `pub struct CommunityCluster` (`id: String`, `layer: CommunityLayer`, `year: u32`, `members: Vec<u64>`, `centroid: (f32, f32)`, `hull: Vec<(f32, f32)>`, `mean_mass_kg: f32`, `mean_homeothermy: f32`, `mean_affiliation: f32`, `repro_counts: [u32; 4]`, `parent_ids: Vec<String>`)
  - `pub enum ClusterTransition { Split { year: u32, layer: CommunityLayer, parent_id: String, child_ids: Vec<String> }, Merge { year: u32, layer: CommunityLayer, parent_ids: Vec<String>, child_id: String } }`
  - `pub fn cluster_year(year: u32, agents: &[AgentYearRecord], tom_edges: &[(u64, u64, f32)], lexicon_sets: &BTreeMap<u64, BTreeSet<u64>>) -> Vec<CommunityCluster>`
  - `pub fn track_communities_across_years(by_year: &mut BTreeMap<u32, Vec<CommunityCluster>>, agents_by_year: &BTreeMap<u32, Vec<AgentYearRecord>>) -> (BTreeMap<String, Vec<(u32, f32, f32, usize)>>, Vec<ClusterTransition>)`

- [ ] **Step 1: Write failing unit tests in `crates/unosim-translate/src/cluster.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sympatric_groups_on_same_tiles_produce_overlapping_non_westphalian_clusters() {
        // Two distinct social & dialect groups occupying the exact same (50, 50) valley (Review Focus #3)
        let agents = vec![
            make_test_agent(1, 50, 50, [0.00, 0.00, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            make_test_agent(2, 51, 50, [0.01, 0.00, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            make_test_agent(3, 50, 51, [0.05, 0.05, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            make_test_agent(4, 51, 51, [0.06, 0.05, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            make_test_agent(5, 200, 200, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]), // solitary
        ];
        let tom_edges = vec![(1, 2, 0.5), (3, 4, 0.5)];
        let lex = BTreeMap::new();
        let clusters = cluster_year(1, &agents, &tom_edges, &lex);
        let social: Vec<_> = clusters.iter().filter(|c| c.layer == CommunityLayer::Social).collect();
        let dialect: Vec<_> = clusters.iter().filter(|c| c.layer == CommunityLayer::Dialect).collect();
        let spatial: Vec<_> = clusters.iter().filter(|c| c.layer == CommunityLayer::Spatial).collect();
        assert_eq!(social.len(), 2, "two sympatric social groups must stay distinct");
        assert!(dialect.len() >= 2, "adaptive dialect threshold must resolve converged 0.05-separated clusters");
        assert_eq!(spatial.len(), 1, "all 4 valley agents share one spatial co-habitation hull");
        assert!(!social.iter().any(|c| c.members.contains(&5)), "solitary agent #5 must remain unclustered");
    }

    #[test]
    fn empty_extinct_year_and_cross_year_split_are_deterministic() {
        assert!(cluster_year(5, &[], &[], &BTreeMap::new()).is_empty());
        let y1 = vec![make_cluster("tmp", CommunityLayer::Social, 1, vec![1, 2, 3, 4], (10.0, 10.0))];
        let y2 = vec![
            make_cluster("tmp", CommunityLayer::Social, 2, vec![1, 2], (8.0, 10.0)),
            make_cluster("tmp", CommunityLayer::Social, 2, vec![3, 4], (20.0, 10.0)),
        ];
        let mut map_a = BTreeMap::from([(1, y1.clone()), (2, y2.clone())]);
        let mut map_b = BTreeMap::from([(1, y1), (2, y2)]);
        let agents_empty = BTreeMap::new();
        let (paths_a, trans_a) = track_communities_across_years(&mut map_a, &agents_empty);
        let (paths_b, trans_b) = track_communities_across_years(&mut map_b, &agents_empty);
        assert_eq!(paths_a, paths_b);
        assert_eq!(trans_a.len(), 1);
        assert!(matches!(trans_a[0], ClusterTransition::Split { .. }));
        assert_eq!(trans_a.len(), trans_b.len());
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p unosim-translate cluster::tests`
Expected: FAIL (`cluster` module not defined).

- [ ] **Step 3: Implement `cluster.rs` and wire into `RunIndex`**

- `social`: damped synchronous weighted label propagation (`16` iterations, tie-break by lowest `AgentId`, edge weight `valence_ema.max(0.0) + attachment` for `valence_ema > 0.05 || attachment > 0.10`, `min size >= 2`).
- `dialect`: compute pairwise Euclidean `dialect_vec` distances (sampling up to 512 pairs canonically if `N > 128`), set adaptive threshold `tau = clamp(0.65 * median_dist, 0.04, 0.35)`, apply effective distance `d_eff = d_dialect * (1.0 - 0.35 * lexicon_jaccard)`, run deterministic average-linkage/connected agglomerative clustering (`min size >= 2`).
- `spatial`: deterministic DBSCAN (`r <= 16.0` tiles, `min_pts >= 2`).
- Soft contour hull: monotone-chain 2D convex hull padded outward by `2.5` tiles (or 8-point circle of radius `3.0` tiles for 2-member clusters) so overlapping hulls draw cleanly on `<canvas>`.
- Cross-year tracking: Jaccard `>= 0.25` member matching (with `<= 16` tile centroid fallback when `> 50%` of members have `age_ticks < TICKS_PER_YEAR`), assigning stable canonical IDs (`C-S01`, `C-D01`, `C-P01`), recording `(year, cx, cy, count)` paths, and emitting `Split`/`Merge` transitions.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p unosim-translate cluster::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/unosim-translate/src/cluster.rs crates/unosim-translate/src/index.rs crates/unosim-translate/src/lib.rs
git commit -m "feat(translate): add deterministic non-Westphalian overlapping communal clustering"
```

---

### Task 4: Zero-LLM 3-Tier Translation Engine (`translate.rs`) & Procedural SVG Renderer (`svg.rs`)

**Files:**
- Create: `crates/unosim-translate/src/translate.rs`
- Create: `crates/unosim-translate/src/svg.rs`
- Modify: `crates/unosim-translate/src/lib.rs`

**Interfaces:**
- Consumes: `RunIndex`, `HydratedYear`, `CommunityCluster`, `ClusterTransition`, `YearlyPeakTelemetry`, `HotAgentState`, `ColdAgentMind`, `TypedOption`, `ExprNode`, `StructuralAssembly`, `MatterComp`, `PhysicalGeometry`, `BaseTileStrata`, `DynamicTileState`.
- Produces:
  - `pub enum TranslationMode { Narrative, FieldJournal, Raw }`
  - `pub struct TranslatedBlock { pub narrative: String, pub field_journal: String, pub raw_evidence: String }`
  - `pub struct ChronicleEntry { pub year: u32, pub category: &'static str, pub location: Option<(u16, u16)>, pub localized: bool, pub entity_ref: Option<String>, pub text: TranslatedBlock }`
  - `pub fn translate_agent(year: u32, hot: &HotAgentState, cold: &ColdAgentMind, held: Option<&(MatterComp, PhysicalGeometry, f32)>, path: &[(u32, u16, u16)], communities: &[String]) -> TranslatedBlock`
  - `pub fn translate_option(opt: &TypedOption) -> String`
  - `pub fn translate_grammar_expr(pool: &[ExprNode], idx: u16, depth: u8) -> String`
  - `pub fn translate_tile(x: u16, y: u16, base: &BaseTileStrata, dyn_tile: Option<&DynamicTileState>, mark_count: usize, item_count: usize) -> TranslatedBlock`
  - `pub fn translate_community(c: &CommunityCluster, path: &[(u32, f32, f32, usize)]) -> TranslatedBlock`
  - `pub fn translate_assembly(asm: &StructuralAssembly) -> TranslatedBlock`
  - `pub fn synthesize_chronicle(index: &RunIndex) -> Vec<ChronicleEntry>`
  - `pub fn render_assembly_svg(asm: &StructuralAssembly) -> String`
  - `pub fn render_glyph_svg(bits: u64, size_px: u32) -> String`

- [ ] **Step 1: Write failing unit tests in `crates/unosim-translate/src/translate.rs` and `svg.rs`**

```rust
// translate.rs tests
#[test]
fn translations_enforce_debiased_neutral_copy_and_grammar_depth_guard() {
    let banned = ["Kingdom", "Empire", "Tribe", "Citizen", "Law", "Religion"];
    let mut pool = [ExprNode::Empty; 256];
    pool[1] = ExprNode::Cause { cause: 1, effect: 1 }; // pathological self-cycle guard!
    let expr_str = translate_grammar_expr(&pool, 1, 0);
    assert!(!expr_str.is_empty());
    let opt = TypedOption::single(MotorPrim::Bind, 2, 0x05);
    let opt_str = translate_option(&opt);
    assert!(opt_str.contains("Bind"));
    for word in banned {
        assert!(!opt_str.contains(word));
        assert!(!expr_str.contains(word));
    }
}

#[test]
fn chronicle_distinguishes_localized_peaks_from_unlocalized_legacy_records() {
    // Review Focus #2: localized peak carries Some((x,y)) and localized=true; legacy lacks it and states unlocalized
    let localized = build_thermal_entry(4, 1257.7, Some((712, 204)));
    assert!(localized.localized);
    assert_eq!(localized.location, Some((712, 204)));
    assert!(localized.text.narrative.contains("(712, 204)"));

    let unlocalized = build_thermal_entry(4, 1257.7, None);
    assert!(!unlocalized.localized);
    assert_eq!(unlocalized.location, None);
    assert!(unlocalized.text.narrative.to_lowercase().contains("world-wide"));
}

// svg.rs tests
#[test]
fn assembly_svg_renders_hollow_cavity_conductive_joint_and_heat_glow() {
    let mut asm = StructuralAssembly::new(AssemblyId::new(1, 1), 10.0, 10.0, 5.0);
    let cu = MatterComp::from_pairs(&[(Element::Cu, 600.0)], 0.0, 0.9, BondPhase::Metallic);
    let mut g_hollow = PhysicalGeometry::from_matter(&cu, 600.0);
    g_hollow.hollowness = 0.7;
    let fluid = MatterComp::from_pairs(&[(Element::C, 100.0), (Element::H, 20.0), (Element::O, 100.0)], 0.0, 0.2, BondPhase::MolecularOrg);
    let a = asm.add_node(AssemblyNode { comp: cu, geom: g_hollow, temp_k: 650.0, cavity_fluid: fluid }).unwrap();
    let b = asm.add_node(AssemblyNode { comp: cu, geom: PhysicalGeometry::from_matter(&cu, 300.0), temp_k: 300.0, ..Default::default() }).unwrap();
    asm.bind(a, b, JointKind::ConductiveTouch, 0.3, 1200.0);
    asm.rebuild_topology_cache();
    let svg = render_assembly_svg(&asm);
    assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"));
    assert!(svg.contains("data-joint=\"ConductiveTouch\""));
    assert!(svg.contains("data-cavity=\"filled\""));
    assert!(svg.contains("data-heat-glow=\"true\""));
    let glyph = render_glyph_svg(0xDEAD_BEEF_1234_5678, 28);
    assert!(glyph.starts_with("<svg") && glyph.ends_with("</svg>"));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p unosim-translate translate::tests svg::tests`
Expected: FAIL (`translate` and `svg` modules not defined).

- [ ] **Step 3: Implement `translate.rs` and `svg.rs`**

- `translate.rs`: strictly neutral descriptive prose in `Narrative` & `FieldJournal` + exact structured telemetry in `Raw`. Decode `quantize_external_scene` low-16-bit masks into readable scene cues; guard `translate_grammar_expr` at `depth >= 6`; synthesize `ChronicleEntry` list covering `Demographic`, `Ecological/Epidemic`, `Thermal/Material`, `Communal` (`Split`/`Merge`), and `Evolution` deltas, explicitly using `YearlyPeakTelemetry` when `index.has_localized_peaks` and unlocalized world-wide wording otherwise.
- `svg.rs`: deterministic circular/radial node placement (`<= 64` nodes, canonical node index order), elemental color mapping from `MatterComp` dominant element, shape contour from `eccentricity`/`curvature`/`edge_radius_m`, inner cutout + liquid fill for `hollowness > 0.30` / `cavity_fluid`, thermal halo filter/ring for `temp_k > 450.0`, distinct joint strokes per `JointKind`, and deterministic 3×3 symmetric geometric glyph SVG from `u64` bits.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p unosim-translate translate::tests svg::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/unosim-translate/src/translate.rs crates/unosim-translate/src/svg.rs crates/unosim-translate/src/lib.rs
git commit -m "feat(translate): add zero-LLM 3-tier translator and procedural artifact/glyph SVG renderer"
```

---

### Task 5: Binary RGBA Map Rasters (`raster.rs`), Agent/Culture Graph Builders (`graphs.rs`) & Lab Comparator (`compare.rs`)

**Files:**
- Create: `crates/unosim-translate/src/raster.rs`
- Create: `crates/unosim-translate/src/graphs.rs`
- Create: `crates/unosim-translate/src/compare.rs`
- Modify: `crates/unosim-translate/src/lib.rs`

**Interfaces:**
- Consumes: `WorldStore`, `RunIndex`, `HydratedYear`, `CommunityCluster`, `translate_option`, `translate_grammar_expr`, `render_glyph_svg`.
- Produces:
  - `pub enum RasterLayer { Terrain, Biomes, Flora, Temperature, Structures, Scent, Pathogens, Compaction, Marks, EmPulses }` with `RasterLayer::parse(s: &str) -> Option<Self>`
  - `pub struct RasterOutput { pub width: u32, pub height: u32, pub scale: u32, pub rgba: Vec<u8> }`
  - `pub fn render_raster(year_state: &HydratedYear, layer: RasterLayer) -> RasterOutput`
  - `pub struct AgentNetworkPayload` (`nodes`, `edges`, `lineage_mode: &'static str` (`"exact_provenance"` vs `"genetic_similarity"`), `evolution_series`)
  - `pub fn build_agent_network(index: &RunIndex, year_state: &HydratedYear, year: u32) -> AgentNetworkPayload`
  - `pub struct CultureNetworkPayload` (`nodes`, `edges`, `glossary`, `top_habits`)
  - `pub fn build_culture_network(index: &RunIndex, year_state: &HydratedYear, year: u32) -> CultureNetworkPayload`
  - `pub struct ComparePayload` (`primary_meta`, `compare_meta`, `ablation_diffs: Vec<(String, bool, bool)>`, `aligned_years: Vec<u32>`, `series`, `repro_cmd_primary: String`, `repro_cmd_compare: String`)
  - `pub fn build_comparison(primary: &RunIndex, compare: &RunIndex) -> ComparePayload`

- [ ] **Step 1: Write failing unit tests in `raster.rs`, `graphs.rs`, and `compare.rs`**

```rust
// raster.rs test
#[test]
fn raster_renders_exact_rgba_bytes_and_downsamples_1024_to_512() {
    let cfg = ProfileConfig::research_default(42, 64);
    let (sim, _) = WorldSim::new(cfg, 10);
    let hyd = HydratedYear::from_world_sim(0, sim);
    for name in ["terrain", "biomes", "flora", "temperature", "structures", "scent", "pathogens", "compaction", "marks", "em_pulses"] {
        let layer = RasterLayer::parse(name).expect("valid layer");
        let r = render_raster(&hyd, layer);
        assert_eq!(r.width, 64);
        assert_eq!(r.height, 64);
        assert_eq!(r.rgba.len(), 64 * 64 * 4);
    }
    assert!(RasterLayer::parse("invalid_layer").is_none());
}

// graphs.rs test
#[test]
fn agent_network_switches_cleanly_between_exact_lineage_and_genetic_similarity() {
    // Verify `lineage_mode` reflects `index.has_exact_lineage` honestly (Review Focus #2)
}

// compare.rs test
#[test]
fn compare_handles_mismatched_year_spans_and_reports_ablation_diffs() {
    // Primary has years [0, 1, 2], Compare has [0, 1] with ablate_imitation=true (Review Focus #4)
    let cmp = build_comparison(&primary_idx, &compare_idx);
    assert_eq!(cmp.aligned_years, vec![0, 1]);
    assert!(cmp.ablation_diffs.iter().any(|(k, a, b)| k == "ablate_imitation" && !a && *b));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p unosim-translate raster::tests graphs::tests compare::tests`
Expected: FAIL (modules not defined).

- [ ] **Step 3: Implement `raster.rs`, `graphs.rs`, and `compare.rs`**

- `raster.rs`: compute `scale = if w > 512 { w / 512 } else { 1 }` so `1024x1024` renders as crisp `512x512` (`1 MB` RGBA) using deterministic max-pooling for heatmaps/structures/marks/EM and hillshaded elevation + river cyan for `terrain`.
- `graphs.rs`:
  - `build_agent_network`: builds nodes for alive organisms (capped cleanly at `<= 500` highest-degree/most-active nodes if `N > 500` with explicit truncation note), `TomModel` valence/fear edges, dialect-similarity edges, and EITHER exact `provenance_edges` parent-child edges (`lineage_mode = "exact_provenance"`) OR top-2 nearest `Genome64` L1-distance edges (`d <= 0.18`, `lineage_mode = "genetic_similarity"`) plus active-gestation `co_parent_id`.
  - `build_culture_network`: links communities ↔ shared `Lexicon` waveforms (present in `>= 2` organisms, top 40) ↔ recurring `TypedOption` motor sequences (top 30), attaching rendered glyph SVGs and translated `GrammarExpr`/option strings.
- `compare.rs`: computes exact diff across all 10 `AblationConfig` fields, intersects `aligned_years`, extracts paired time series, and formats deterministic local `unosim-cli sweep` reproduction commands.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p unosim-translate raster::tests graphs::tests compare::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/unosim-translate/src/raster.rs crates/unosim-translate/src/graphs.rs crates/unosim-translate/src/compare.rs crates/unosim-translate/src/lib.rs
git commit -m "feat(translate): add binary map rasters, agent/culture graphs, and ablation comparator"
```

---

### Task 6: Server-Rendered `axum` + `maud` Views (`views.rs`, `server.rs`) & Minimal `<canvas>` Helper (`assets/`)

**Files:**
- Create: `crates/unosim-translate/src/views.rs`
- Create: `crates/unosim-translate/src/server.rs`
- Create: `crates/unosim-translate/assets/app.js`
- Create: `crates/unosim-translate/assets/style.css`
- Modify: `crates/unosim-translate/src/lib.rs`

**Interfaces:**
- Consumes: `WorldStore`, `RunIndex`, `CommunityCluster`, `translate::*`, `svg::*`, `raster::*`, `graphs::*`, `compare::*`.
- Produces:
  - `pub fn build_router(store: Arc<WorldStore>) -> axum::Router`
  - `pub async fn serve(store: Arc<WorldStore>, bind: &str, port: u16) -> Result<(), String>`
  - Routes:
    - Full `maud` HTML tabs: `GET /` (Map), `GET /chronicle`, `GET /network`, `GET /culture`, `GET /lab`
    - Server-rendered `maud` HTML inspector partials: `GET /partial/tile`, `GET /partial/agent/:id`, `GET /partial/community/:cid`, `GET /partial/assembly/:aid`
    - Canvas/graph data endpoints: `GET /api/meta`, `GET /api/year/:y/raster/:layer`, `GET /api/year/:y/overlay`, `GET /api/network/:y`, `GET /api/culture/:y`
    - Embedded assets: `GET /assets/app.js`, `GET /assets/style.css`

- [ ] **Step 1: Write failing integration tests in `crates/unosim-translate/src/server.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use unosim_core::ProfileConfig;
    use unosim_sim::run_sweep_to_archive;

    #[tokio::test]
    async fn server_renders_all_5_maud_tabs_partials_rasters_and_rejects_oob_cleanly() {
        let path = std::env::temp_dir().join(format!("unosim_srv_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let _ = run_sweep_to_archive(ProfileConfig::research_default(42, 64), 1, 30, false, &path, |_, _| {});
        let store = Arc::new(WorldStore::open(&path, None).expect("open"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(store);
        let handle = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        // Check all 5 tabs return 200 HTML with ZERO external http:// or https:// CDN references
        for route in ["/", "/chronicle", "/network", "/culture", "/lab"] {
            let (status, body) = http_get(addr, route).await;
            assert_eq!(status, 200, "route {route}");
            assert!(body.contains("<!DOCTYPE html>"));
            assert!(!body.contains("https://") && !body.contains("http://"), "zero external CDNs on {route}");
        }
        // Binary raster endpoint returns exact 64*64*4 RGBA bytes
        let (st_r, bytes_r) = http_get_bytes(addr, "/api/year/1/raster/terrain").await;
        assert_eq!(st_r, 200);
        assert_eq!(bytes_r.len(), 64 * 64 * 4);
        // Valid tile partial returns 200; OOB tile & invalid year/layer return 400/404 without panic (Review Focus #5)
        assert_eq!(http_get(addr, "/partial/tile?year=1&x=10&y=10").await.0, 200);
        assert!(matches!(http_get(addr, "/partial/tile?year=1&x=9999&y=9999").await.0, 400 | 404));
        assert_eq!(http_get(addr, "/api/year/999/raster/terrain").await.0, 404);
        assert_eq!(http_get(addr, "/api/year/1/raster/nonexistent").await.0, 400);

        handle.abort();
        let _ = std::fs::remove_file(&path);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p unosim-translate server::tests`
Expected: FAIL (`views` / `server` not defined).

- [ ] **Step 3: Implement `views.rs`, `server.rs`, `assets/app.js`, and `assets/style.css`**

- `views.rs`: compile-time-checked `maud::html!` templates:
  - `page_shell(active_tab, year, years, mode, has_compare, body)` — top nav bar with 5 tabs, Year Scrubber (`|<`, `<`, slider, `>`, `Play`), and `Narrative | Field Journal | Raw` toggle.
  - `map_tab(...)` — left layer controls (Geo radio + Communal overlapping checkboxes `Social Bonds`/`Dialects`/`Spatial` + Heatmap checkboxes `Scent Plumes`/`Pathogens`/`Compaction`/`Marks`/`EM Pulses` + Marker checkboxes), central `<canvas id="map-canvas">`, right collapsible `#inspector-drawer`.
  - `chronicle_tab(...)` — category/community/agent filters + rendered `ChronicleEntry` cards with `<details>` "Inspect Evidence" + click-through links to `/?year=Y&focus_x=X&focus_y=Y`.
  - `network_tab(...)` — interactive `<canvas id="network-canvas">` with edge toggles (`TomModel`, `Lineage / Genetic Similarity` clearly badged, `Shared Dialect`) + server-rendered SVG evolutionary trait charts (`Y0..YN` mass, temp pref, endothermy, affiliation, stacked repro counts).
  - `culture_tab(...)` — interactive `<canvas id="culture-canvas">` linking communities ↔ shared glyphs ↔ recurring habits + server-rendered searchable Lexicon Glossary (with inline glyph SVGs) and Top Traditions table.
  - `lab_tab(...)` — ablation diff badges, server-rendered SVG overlaid divergence curves, two side-by-side pan/zoom-locked `<canvas>` maps (`primary` vs `compare`), and copyable local CLI reproduction commands (or single-run diagnostics + `--compare` instructions when no compare archive is loaded).
  - 4 inspector partials (`tile_partial`, `agent_partial`, `community_partial`, `assembly_partial` embedding `render_assembly_svg`).
- `server.rs`: wire all routes in `build_router`, validate `year`/`x`/`y`/`layer`/`id` returning explicit `StatusCode::BAD_REQUEST` or `StatusCode::NOT_FOUND`, serve embedded `app.js`/`style.css` via `include_str!`.
- `assets/app.js` & `assets/style.css`: clean, zero-dependency browser script handling `<canvas>` pan/zoom, compositing binary RGBA rasters + overlapping translucent communal hulls + community/agent historical path polylines + clicking tiles/agents/communities/assemblies to fetch `/partial/...` HTML into `#inspector-drawer`, force-directed node-graph simulation & drag/click on Network/Culture tabs, and synchronized pan/zoom between the two Lab canvases.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p unosim-translate server::tests`
Expected: PASS (0 warnings).

- [ ] **Step 5: Commit**

```bash
git add crates/unosim-translate/src/views.rs crates/unosim-translate/src/server.rs crates/unosim-translate/assets/app.js crates/unosim-translate/assets/style.css crates/unosim-translate/src/lib.rs
git commit -m "feat(translate): add axum + maud 5-tab server-rendered views and interactive canvas layer"
```

---

### Task 7: Wire `unosim-cli sweep --archive` & `unosim-cli view`, Update `TODO.md`, and Run End-to-End Verification

**Files:**
- Modify: `crates/unosim-cli/Cargo.toml` (add `unosim-translate`, `tokio`)
- Modify: `crates/unosim-cli/src/main.rs`
- Modify: `TODO.md`

**Interfaces:**
- Consumes: `unosim_sim::run_sweep_to_archive`, `unosim_translate::{WorldStore, serve}`.
- Produces:
  - `unosim-cli sweep --archive <FILE.sqlite>` (writes single-file SQLite world archive, zero `.zst`/`.json` clutter)
  - `unosim-cli view --archive <PATH> [--compare <PATH>] [--port 8080] [--bind 127.0.0.1]`

- [ ] **Step 1: Wire `--archive` into `Command::Sweep` and add `Command::View` in `crates/unosim-cli/src/main.rs`**

- In `Command::Sweep`: add `#[arg(long)] archive: Option<PathBuf>`; when set, call `unosim_sim::run_sweep_to_archive(...)` and print yearly progress + archive size in KB when `--yearly` is set (keeping existing `--snapshot-dir` optional for legacy standalone `.zst` snapshots).
- Add `Command::View { archive: PathBuf, compare: Option<PathBuf>, port: u16, bind: String }`: open `WorldStore::open(&archive, compare.as_deref())`, print loaded summary (years, grid size, lineage mode, localized peaks status, URL `http://{bind}:{port}`), and run `unosim_translate::serve(...)` on a single-threaded Tokio runtime.

- [ ] **Step 2: Verify strict Motto 1 crate dependency isolation**

Run: `cargo tree -p unosim-sim -p unosim-core -p unosim-ca -p unosim-mind -p unosim-worldgen | grep -E 'axum|tokio|maud|hyper'`
Expected: Exit code `1` (ZERO matches — web framework crates stay strictly isolated in `unosim-translate` & `unosim-cli`).

- [ ] **Step 3: Run full release test suite & release build**

Run: `cargo test --release --workspace && cargo build --release -p unosim-cli`
Expected: ALL workspace tests PASS (30 existing core/soundness tests + all new `archive`/`translate` tests), 0 compiler warnings.

- [ ] **Step 4: End-to-end live smoke test on a fresh SQLite archive + comparison archive + legacy `.zst` folder**

Run:
1. `./target/release/unosim-cli sweep --size 128 --agents 120 --years 3 --seed 42 --yearly --archive /tmp/unosim_e2e_base.sqlite`
2. `./target/release/unosim-cli --ablate-imitation sweep --size 128 --agents 120 --years 3 --seed 42 --archive /tmp/unosim_e2e_noimit.sqlite`
3. Start `./target/release/unosim-cli view --archive /tmp/unosim_e2e_base.sqlite --compare /tmp/unosim_e2e_noimit.sqlite --port 18080`, verify `curl` gets `200 OK` on `/`, `/chronicle`, `/network`, `/culture`, `/lab`, `/api/year/3/raster/terrain`, `/partial/tile?year=3&x=32&y=32`, and stop the server cleanly.
4. Also verify `WorldStore::open` / `view` opens existing legacy `/home/moose/git/unosim/runs/probe_256_20y` cleanly.
Expected: All routes `200 OK`, zero JSON/ZST files created alongside `/tmp/unosim_e2e_base.sqlite`, clean cleanup of `/tmp/unosim_e2e_*.sqlite`.

- [ ] **Step 5: Update `TODO.md` Milestone 4 status and commit**

```bash
git add crates/unosim-cli/Cargo.toml crates/unosim-cli/src/main.rs TODO.md
git commit -m "feat(cli): add sweep --archive and view localhost server for unosim-translate"
```
