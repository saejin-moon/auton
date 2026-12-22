# auton

`auton` runs artificial life and physical environments locally in Rust without language models, network APIs, or pre-written social institutions.

Everything happens on a chunked 2D grid (`32x32` up to `32768x32768`):

- `auton-worldgen` builds continents from tectonic sutures, Priority-Flood sink drainage, stream-power rivers, climate maps, and 24-element mineral strata exposed when dug.
- `auton-ca` stores static ground cells in `20 B` `BaseTileStrata` values and updates active `32x32` `ActiveChunk` slabs (surface water, heat, moisture, SEIR pathogens, scents, road compaction, weathered marks). Pathfinding runs over a 2-level hierarchical A* `PortalGraph`. Objects combine `40 B` `MatterComp` chemistry (24 elements with redox reactions and decay), continuous `PhysicalGeometry` deformation, and rigid/hinged `StructuralAssembly` clusters.
- `auton-mind` packs organism vitals into one `64 B` `HotAgentState` cache line while storing episodic traces, forward models, options, grammar ASTs, lexicon bindings, and peer impressions inside chunk-local `MindSlab` pools. Each agent decodes a polygenic `Genome64`, learns multi-step motor habits, evolves signaling dialects, and updates per-peer social models only from local encounters.
- `auton-gpu` provides an optional safe `wgpu`/WGSL compute backend (`--backend auto|cpu|gpu`) for active CA stencils and reactive `64 B` `GpuHotAgent` stepping.
- `auton-sim` steps ticks deterministically across threads via safe parallel chunk schedules, adaptive wakeup strides, spatial cell buckets, and `v2` sharded Zstd dictionary SQLite archives supporting WAL live polling and `--resume` checkpoints.
- `auton-translate` hosts the local canvas and WebGL2 viewer (`auton view`) with XYZ map tiles, binary sprite streaming, the chaptered `WORLD STORY` reader, comparison charts, and streaming Parquet export (`auton export`).

## Quickstart

Build the release binary (`target/release/auton`):

```bash
cargo build --release --locked
```

`.cargo/config.toml` sets `-C target-cpu=x86-64-v3 -C llvm-args=-fp-contract=off` on Linux x86_64 for AVX2/`popcnt` vectorization without FMA rounding drift.

Print struct sizes and run the determinism and soundness suite:

```bash
./target/release/auton info
./target/release/auton soundness --size 128 --agents 120
```

Run a sweep, read its chaptered narrative, or launch the local viewer:

```bash
# baseline sweep saved to a sharded SQLite archive
./target/release/auton sweep --size 256 --agents 200 --years 10 --seed 42 --yearly --archive runs/base_256_10y.sqlite

# resume a larger persistent run from its saved checkpoint
./target/release/auton sweep --size 2048 --agents 5000 --years 50 --checkpoint-every 1440 --resume --archive runs/world_2048.sqlite

# counterfactual run with trace imitation turned off
./target/release/auton --ablate-imitation sweep --size 256 --agents 200 --years 10 --seed 42 --yearly --archive runs/noimit_256_10y.sqlite

# inspect plain-english world history in the terminal
./target/release/auton synopsis --archive runs/base_256_10y.sqlite

# open the browser UI with WORLD STORY and side-by-side comparison
./target/release/auton view --archive runs/base_256_10y.sqlite --compare runs/noimit_256_10y.sqlite --port 8080
```

Export an archive to Zstd-compressed Parquet tables or run multi-seed batches:

```bash
./target/release/auton export --archive runs/base_256_10y.sqlite --out exports/base_256_10y --include-provenance

./target/release/auton batch --out-dir runs/ablation_study --seeds 42..46 --ablations baseline,imitation,grammar,signals --years 5 --agents 200 --size 256 --parquet
```

## Ablation Flags

Pass flags before any subcommand (`auton --ablate-grammar sweep ...`):

| Flag | Subsystem Turned Off |
| --- | --- |
| `--ablate-empowerment` | Klyubin successor empowerment estimates |
| `--ablate-curiosity` | Schmidhuber compression-progress intrinsic reward |
| `--ablate-grammar` | Recursive `ExprNode` predicate evaluation |
| `--ablate-signals` | Non-telepathic `SignalPacket` sends and lexicon decoding |
| `--ablate-imitation` | Multi-step motor trace copying |
| `--ablate-tom` | Per-peer valence and fear memory |
| `--ablate-affiliation` | Crowding and isolation calming stress modulation |
| `--ablate-pathogens` | Pathogen seeding and tile-to-agent contagion |
| `--ablate-passes` | Inter-basin geomorphological saddle passes |
| `--ablate-beacon` | Central EM/motif perturbation zone |

Pass `--threads <N>` (`0` caps automatically at 12 workers unless `RAYON_NUM_THREADS` is set) to adjust worker parallelism.

## Workspace Layout

| Crate | Scope |
| --- | --- |
| `auton-core` | Clocks, safe ChaCha8 PRNG, `libm` deterministic math, `SlotPool`, `v2` BLAKE3 snapshot framing |
| `auton-worldgen` | Tectonics, Priority-Flood drainage, climate grids, 24-element mineral strata |
| `auton-ca` | Sparse chunked CA planes, HPA* portals, `MatterComp`, `StructuralAssembly` |
| `auton-mind` | `HotAgentState`, `AgentMind`, `MindSlab`, options, grammar ASTs, `Genome64` |
| `auton-gpu` | Optional `wgpu`/WGSL compute backend (`--backend auto\|cpu\|gpu`) |
| `auton-sim` | Tick scheduler, sharded `WorldArchive`, provenance spill, `soundness` checks |
| `auton-translate` | Local `axum` viewer, XYZ tiles, clustering, `WORLD STORY`, Parquet export |
| `auton-cli` | Headless binary (`info`, `worldgen`, `sweep`, `batch`, `export`, `synopsis`, `view`, `soundness`, `profile`) |

Citation DOIs and ISBNs sit in [references.bib](references.bib). License: `MIT OR Apache-2.0`.
