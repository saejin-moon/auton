# auton Researcher Guide

## 1. Apache Parquet Export (`auton export`)

`auton export --archive <world.sqlite> --out <dir> [--include-provenance]` streams a SQLite archive year-by-year directly into Zstd-compressed Parquet files so memory stays bounded even on multi-decade `2048x2048` runs:

| File | Granularity | Key Columns |
| --- | --- | --- |
| `meta.parquet` | 1 row per run | `world_seed`, `grid_width`, `grid_height`, `tile_meters`, `profile`, `initial_agents`, `climate_*`, `ablate_*` (all 10 flags) |
| `yearly_summaries.parquet` | 1 row per year (`Y0..=YN`) | `year`, `tick`, `population`, `total_births`, `total_deaths`, `total_migrations`, `active_chunks`, trait means, `repro_a/h/m/b`, `loco_t/a/c`, `live_assemblies`, `max_temp_c`, `peak_pathogen_load`, `distinct_options_active`, `mean_option_depth`, `grammar_nodes_total`, `lexicon_bindings_total`, `mean_dialect_divergence`, `mean_valence/attachment/fear`, `peak_*_x/y` |
| `agents.parquet` | 1 row per `(year, living_agent)` | `year`, `agent_id`, `x`, `y`, `z`, `age_ticks`, decoded `Genome64` traits, `repro_mode`, `loco_mode`, `signal_channel`, `energy_frac`, `hydration`, `tissue_integrity`, `parent_a`, `parent_b`, `co_parent_id`, `mounted_assembly`, `dialect_0..dialect_7`, `community_ids` |
| `communities.parquet` | 1 row per `(year, cluster)` | `year`, `community_id` (`C-D*` / `C-P*` / `C-S*`), `layer` (`dialect` / `spatial` / `social`), `member_count`, `centroid_x/y`, `core_x/y`, `mean_mass_kg`, `mean_homeothermy`, `mean_affiliation`, `parent_ids` |
| `assemblies.parquet` | 1 row per `(year, assembly)` | `year`, `assembly_id`, `x_m`, `y_m`, `z_m`, `node_count`, `total_mass_kg`, `max_temp_c`, `open_circuit_emf_v`, `has_hollow`, `has_fluid` |
| `social_edges.parquet` | 1 row per `(year, pair)` | `year`, `src_id`, `dst_id`, `valence` |
| `provenance_edges.parquet` | `--include-provenance` | Streamed in 65k-row batches from `provenance_edges`: `edge_id`, `tick`, `actor_id`, `verb`, `target_id`, `cause_edge_id` |

### Python Example (`polars` and `duckdb`)

```python
import polars as pl
import duckdb

batch = pl.read_parquet("runs/ablation_study/batch_summary.parquet")
print(batch.group_by("scenario").agg([
    pl.col("final_population").mean().alias("mean_pop"),
    pl.col("mean_option_depth").mean().alias("mean_depth"),
    pl.col("mean_dialect_divergence").mean().alias("mean_dialect_div"),
]))

con = duckdb.connect()
print(con.sql("""
    SELECT year, repro_mode, COUNT(*) AS n, AVG(affiliation_polarity) AS mean_aff
    FROM 'exports/base_256_10y/agents.parquet'
    GROUP BY year, repro_mode
    ORDER BY year, n DESC
""").df())
```

### R Example (`arrow` and `dplyr`)

```r
library(arrow)
library(dplyr)

agents <- open_dataset("exports/base_256_10y/agents.parquet")
yearly <- read_parquet("exports/base_256_10y/yearly_summaries.parquet")

agents |>
  filter(year == max(year)) |>
  group_by(repro_mode) |>
  summarise(n = n(), mean_mass = mean(body_mass_kg), .groups = "drop") |>
  collect()
```

## 2. Reproducibility and Benchmarking

Running `auton batch --seeds 1..10 --ablations baseline,imitation,grammar,signals,tom,empowerment` keeps initial elevation maps (`world_seed`), founder `Genome64` bytes, and per-tick ChaCha8 stream keys identical across scenarios while toggling one subsystem at a time.

`.cargo/config.toml` passes `-C llvm-args=-fp-contract=off` alongside `target-cpu=x86-64-v3` on Linux x86_64 to preserve deterministic floating-point ordering across AVX2 lanes. Measure phase timings on your machine with:

```bash
./target/release/auton profile --size 512 --agents 800 --days 90
```
