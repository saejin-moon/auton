# `auton-worldgen` Clean-Slate Specification (Stage 0B)

- **Scope**: `/home/moose/git/auton/crates/auton-worldgen`
- **Legacy reference (read-only)**: `/home/moose/git/auton/legacy_ref/auton-worldgen`
- **Compatibility mode**: `clean-slate`
- **Public facade stub**: [lib.rs](file:///home/moose/git/auton/crates/auton-worldgen/src/lib.rs)
- **Foundation reference**: [SPEC.md](file:///home/moose/git/auton/SPEC.md) (`auton-core` contracts)

---

## 1. Extracted Domain Concepts & Public Surface

`auton-worldgen` is a seed-deterministic, pure (no global mutable state, no implicit I/O) 4-stage terrain generator producing a packed `auton_ca::DirtySparseGrid` and a `WorldgenSummary`.

### 1.1 Domain Enums & Constants

- **`LITHOLOGY_COUNT = 6` — `Lithology` (`#[repr(u8)]`)**
  - Variants: `Granite = 0`, `Basalt = 1`, `Metamorphic = 2`, `Limestone = 3`, `Sandstone = 4`, `Shale = 5`.
  - `erodibility(self) -> f32`: `Granite = 0.55`, `Basalt = 0.65`, `Metamorphic = 0.72`, `Limestone = 0.90`, `Sandstone = 1.05`, `Shale = 1.25`.
  - `try_from_u8(u8) -> Option<Self>` (replaces legacy lossy `v & 7` coercion).
- **`BIOME_COUNT = 8` — `Biome` (`#[repr(u8)]`)**
  - Variants: `PelagicOcean = 0`, `WetlandBasin = 1`, `MesicGrassland = 2`, `DenseCanopy = 3`, `AridBarrens = 4`, `BorealTaiga = 5`, `Montane = 6`, `AlpineTundra = 7`.
  - `try_from_u8(u8) -> Option<Self>`.
- **`MINERAL_COUNT = 24` — `StratumMineral` (`#[repr(u8)]`)**
  - Variants (`0..=23`): `SoilAlluvium`, `Clay`, `Flint`, `Limestone`, `Salt`, `Coal`, `BogIron`, `Malachite`, `Cassiterite`, `LeadSilver`, `PlacerCopperGold`, `Bedrock`, `Bauxite`, `BitumenOil`, `SulfurSulfide`, `Magnetite`, `ZincSphalerite`, `QuartzSilica`, `NitrateEvaporite`, `DolomiteMg`, `PhosphoriteP`, `IlmeniteTi`, `CobaltiteCo`, `SpodumeneLi`.
  - `try_from_u8(u8) -> Option<Self>` (replaces legacy catch-all `_ => Bedrock`).
- **`STRATA_LAYER_COUNT = 8`**: Vertical mineral column depth per tile.
- **Validation constants**: `MIN_VALLEY_COUNT = 2`, `MAX_VALLEY_COUNT = 6`, `DEFAULT_MAX_TRANSIENT_BYTES = 4 GiB`.

### 1.2 Mineral Composition Mapping (`stratum_to_matter_comp`)

- Clean-slate signature: `pub fn stratum_to_matter_comp(mineral: StratumMineral, grams: f32) -> Result<MatterComp, WorldgenError>`.
- Rejects non-finite or `<= 0.0` `grams` with `WorldgenError::InvalidGrams` (eliminating silent `grams.max(1.0)` coercion).
- Preserves exact legacy stoichiometry and bond phase across all 24 minerals and 24 elements (`Si, O, C, Al, H, Ca, Na, Cl, S, Fe, Cu, Sn, Pb, Ag, Au, Ni, Zn, K, N, Mg, P, Ti, Co, Li`). Every mineral's elemental mass fractions sum to `1.00`.

### 1.3 Configuration, Resource Limits & Error Types

- **`ClimateConfig`**: `warm_edge_temp_c` (default `29.0`), `lat_temp_span_c` (default `22.0`), `wind_from_east` (default `false`), `axial_tilt_deg` (default `23.4`).
  - `validate(&self) -> Result<(), WorldgenError>` rejects non-finite fields, negative `lat_temp_span_c`, and `axial_tilt_deg` outside `[0.0, 90.0]`.
- **`WorldgenConfig`**: `width: u16` (default `256`), `height: u16` (default `256`), `seed: u64` (default `42`), `valley_count: u8` (default `4`), `seal_passes: bool` (default `false`), `climate: ClimateConfig`.
  - `validate(&self)` enforces `width > 0`, `height > 0`, alignment to `CHUNK_DIM`, `valley_count ∈ [2, 6]`, and valid `climate`.
- **`WorldgenLimits`**: `max_transient_bytes: u64` (default `4 GiB`).
  - `estimate_transient_bytes(width, height) -> u64` computes peak transient heap footprint before allocation.
- **`WorldgenError`**: typed enum covering `InvalidDimensions`, `InvalidValleyCount`, `InvalidClimateParameter`, `MemoryBudgetExceeded`, `InvalidMineralId`, `InvalidGrams`, `NonFiniteState`, and `IndexOverflow`.
- **`WorldgenSummary`**: `width`, `height`, `min_elevation_m`, `max_elevation_m`, `max_river_discharge`, `vegetated_land_tiles`, `mineral_deposit_tiles`, `distinct_mineral_types`, `distinct_biomes`, `distinct_basins_with_ores`, `chunk_count`.

### 1.4 Four-Stage Generation Pipeline

`generate_world(&WorldgenConfig)` delegates to `generate_world_with_limits(cfg, &WorldgenLimits::default())`:

1. **Stage 1 — Tectonic Plates, Sutures, Fault Arcs & Coastlines**
   - `DetRng::new(seed, 0, 0x5747_454E)` places `valley_count` Voronoi basin centers on an annulus (`radius ∈ [0.16, 0.38]`, clamped `[0.16, 0.84]`).
   - Domain-warped fBM (`wx, wy`) evaluates the two nearest basin distances `(d1, d2)` to form tectonic sutures `(1 - min((d2 - d1) / 0.16, 1))^2`.
   - Ridged fBM forms mountain ranges along sutures; `pass_carve` lowers passes when `!seal_passes`.
   - Fault band arc `fault_band = (1 - min(|1.3*wx - 0.9*wy - 0.12| * 5, 1))^2` combines with `suture` (`min(0.65*suture + 0.55*fault_band, 1.0)`).
   - Continental mask combines coastal/island fBM, radial falloff, and a quadratic border taper (`edge_d < 0.04`).
   - Outputs `uplift`, `elev` (land `>= 0.5 m`, ocean clamped `[-48.0, -0.5] m`), and 1-byte transient **`meta_bits`**:
     - Bits `0..=2`: `Lithology` ID (`0..=5`)
     - Bits `3..=5`: `basin_id` (`best_v & 7`)
     - Bit `6`: ridge/pass-seal fault flag (`fault > 0.35`)
     - Bit `7`: ore-bearing fault flag (`fault > 0.38`)
2. **Stage 2 — Priority-Flood Sink Drainage, Stream-Power Incision & Hillslope Diffusion**
   - Runs 5 iterations of:
     - 8-neighbor D8 **Priority-Flood** sink fill using a `u64` `visited_bits` bitset and border-seeded min-heap (`FloodCell`), raising trapped sinks by `+0.005 m`.
     - Parallel D8 steepest-descent flow directions + Kahn topological sort for drainage `area`.
     - Reverse-topological stream-power incision (`M_EXP = 0.45`, `DT = 0.08`, `k = erodibility * 0.015`, clamped `>= elev[r] + 0.02`).
     - Parallel interior Laplacian hillslope diffusion (`0.22` when `slope_est > 18.0`, else `0.08`).
   - If `seal_passes`, raises cells with `meta_bits` bit `6` set and `area < 25.0` by `+320.0 m`.
   - Final Priority-Flood + flow/area pass guarantees zero interior sinks.
3. **Stage 3 — Orographic Moisture & River Discharge**
   - Row-independent moisture advection from west (default) or east (`wind_from_east`).
   - Transient RAM compression: stores precipitation in **`precip_q: Vec<u8>`** (`round(rain * 255.0)`) and reuses the `uplift` buffer in-place as `discharge: Vec<f32>`.
   - Accumulates discharge downstream in topological `order`.
4. **Stage 4 — Climate, Biome Synthesis, Mineral Strata & Chunk Assembly**
   - `temp_c = clamp_finite(warm_edge_temp_c - 0.0065 * max(z, 0.0) - lat_temp_span_c * ny, -30.0, 48.0)`.
   - `alluvial_moist = clamp_finite(p * 0.7 + ln_1pf(q) * 0.14, 0.05, 1.0)`.
   - Assigns one of 8 `Biome` values, NPK fertility, vegetation count, and an 8-layer `StratumMineral` column (sedimentary, alluvial/placer, and fault-gated ore deposits keyed by `Lithology`).
   - Packs `StaticChunk` in parallel (uniform ocean chunks collapsed to 24 B by `auton-ca`) and reduces `WorldgenSummary` deterministically in chunk order.

---

## 2. Legacy Hazards & Defects Found in `legacy_ref/auton-worldgen`

| Category | Location | Hazard | Severity |
| --- | --- | --- | --- |
| **Panics / OOB** | `generate_world`, `priority_flood_fill`, `compute_flow_and_area` | Unvalidated `width`/`height`: `0` underflows `w - 1`/`h - 1`; dimensions not divisible by `CHUNK_DIM` panic on OOB slice indexing during chunk assembly | High |
| **Panics / OOB** | `receiver_index` | Does not bounds-check `x < 0`, `y < 0`, `x >= w`, or `y >= h`; relies solely on border cells holding `D8_NONE`, casting negative `isize` to `usize` | High |
| **Memory Overflow (`32768x32768`)** | `generate_world` | Peak transient RAM across flat `Vec` buffers (`uplift`, `elev`, `prev_elev`, `area`, `order`, `d8_dir`, `indegree`, `meta_bits`, `visited_bits`) + `BinaryHeap<FloodCell>` exceeds **~23 GiB** at `32768x32768` (and **~90 GiB** at `65535x65535`) with zero budget check; release profile has `panic = "abort"` | High |
| **Index Width** | `FloodCell`, `order` | Stores flat cell index as `u32` (fits `u16 × u16`, max `4_294_836_225 <= u32::MAX`, but silently truncates if dimensions are ever widened) | Medium |
| **Swallowed / Silent Coercion** | `Lithology::from_u8` | `v & 7` silently maps invalid codes `6 | 7` to `Shale` | Medium |
| **Swallowed / Silent Coercion** | `stratum_to_matter_comp` | Accepts raw `u8`; silently maps `11` or `>= 24` to `Bedrock`, and silently coerces `grams <= 0.0` or `NaN` to `1.0` | High |
| **Swallowed / Silent Coercion** | `generate_world` | `cfg.valley_count.clamp(2, 6)` silently modifies caller config without error | Low |
| **Unused Config** | `ClimateConfig::axial_tilt_deg` | Accepted and serialized, never read during worldgen | Low |
| **NaN / Inf Hygiene** | `ClimateConfig`, `fbm_2d`, `priority_flood_fill` | No finite checks on `ClimateConfig` parameters; `fbm_2d` does not sanitize `NaN` inputs or `.floor() as i32` casts; `NaN` elevations pass `total_cmp` and poison sink fill | High |
| **Float Precision** | `priority_flood_fill` | Fixed `+0.005` sink-fill epsilon can disappear under `f32` ULP loss at large elevations (`|z| > ~65536.0`) | Medium |
| **Coupling / Flag Redundancy** | `meta_bits` | Bit `6` (`fault > 0.35`) and bit `7` (`fault > 0.38`) derive from the same scalar with near-identical thresholds | Low |
| **Incorrect Summary Metric** | `WorldgenSummary::chunk_count` | Reports `grid.active_chunks.len()` instead of total generated chunks (`grid.base.chunks.len()`), yielding `0` on a fresh grid | Medium |
| **Mask Width** | `ChunkGenStats::mineral_mask` | `if (m as usize) < 32` silently ignores any mineral ID `>= 32` | Low |
| **Tight `auton-ca` Coupling** | Stage 4 | Directly mutates `grid.base.chunks` fields and passes 10 positional arguments (including raw `u8`s) to `BaseTileStrata::pack` | Medium |
| **`unsafe` / Global State** | Entire crate | **None** — 0 `unsafe` blocks and no global mutable state / atomics | Info |

**Dead / Obsolete Code Paths**: `ClimateConfig::axial_tilt_deg` is unused; `hash_noise_2d` duplicates inline SplitMix64 mixing rather than using `auton-core` helpers.

---

## 3. Whitelisted Differential Oracles (for Stage 1B PBT)

The following pure functions in `legacy_ref/auton-worldgen/src/lib.rs` may be referenced **read-only** as temporary differential oracles during Stage 1B property-based testing:

- `stratum_to_matter_comp(mineral_id, grams)` — for valid `mineral_id ∈ 0..=23` and finite `grams >= 1.0`, elemental composition and bond phase should match.
- `Lithology::erodibility` — exact erodibility constants for all 6 lithologies.
- `generate_world` (on small valid grids, e.g., `128x128`, `seed = 42`, aligned to `CHUNK_DIM`) — reference baseline for sink-freedom, coastline variance, rain-shadow direction, mineral diversity, and `seal_passes` behavior.

---

## 4. Quantitative Invariants & Regression Floor

1. **Determinism**: Identical `WorldgenConfig` produces bit-exact equal `grid.base` and `WorldgenSummary` across repeated invocations.
2. **Input Validation & Memory Guard**:
   - `width == 0`, `height == 0`, or dimensions not divisible by `CHUNK_DIM` return `Err(WorldgenError::InvalidDimensions { .. })`.
   - `valley_count < 2 || valley_count > 6` returns `Err(WorldgenError::InvalidValleyCount { .. })`.
   - Non-finite `ClimateConfig` fields, `lat_temp_span_c < 0.0`, or `axial_tilt_deg` outside `[0.0, 90.0]` return `Err(WorldgenError::InvalidClimateParameter { .. })`.
   - Estimated transient RAM exceeding `WorldgenLimits::max_transient_bytes` (e.g., `32768x32768` under the default `4 GiB` limit) returns `Err(WorldgenError::MemoryBudgetExceeded { .. })` **before** allocating flat buffers.
3. **Sink-Free Drainage** (`128x128`, `seed = 42`):
   - Interior sink count (`count_interior_sinks`) is `0` for both `seal_passes = false` and `seal_passes = true`.
   - All generated elevations, discharges, precipitations, and temperatures are finite (no `NaN`, no `±Inf`).
4. **Hydrology & Climate Floor** (`128x128`, `seed = 42`, `wind_from_east = false`):
   - `max_river_discharge > 200.0`.
   - `vegetated_land_tiles > 1200`.
   - Mean west-quarter precipitation strictly exceeds mean east-quarter precipitation (rain shadow).
   - `seal_passes = true` yields strictly higher `max_elevation_m` than `seal_passes = false`.
5. **Coastline Organic Floor** (`128x128`, `seed = 42`):
   - Ocean fraction lies within `[0.15, 0.72]`.
   - Standard deviation of westernmost land `x` across middle rows (`h/5 .. 4h/5`) is `> 4.0`.
6. **Mineralogy & Mass Conservation**:
   - `stratum_to_matter_comp(m, grams)` rejects non-finite or `<= 0.0` `grams` with `Err(WorldgenError::InvalidGrams { .. })`.
   - For all 24 `StratumMineral` variants and finite `grams > 0.0`, `|comp.total_grams() - grams| < 1e-2 * (grams / 1000.0).max(1.0)`.
   - Union of elements across all 24 minerals covers all `24` distinct elements.
   - `128x128`, `seed = 42`: `mineral_deposit_tiles > 200`, `distinct_mineral_types >= 14`, `distinct_biomes >= 5`, `distinct_basins_with_ores >= 3`.

---

## 5. Hostile Critic Audit & Open Questions

1. **Grid alignment requirement**: Should `WorldgenConfig::validate` strictly reject `width`/`height` not divisible by `CHUNK_DIM`, or should Stage 4 pad partial edge chunks?
2. **`WorldgenSummary::chunk_count` semantics**: Legacy sets `chunk_count = grid.active_chunks.len()` (which is typically `0` immediately after worldgen). Should clean-slate `chunk_count` report `grid.base.chunks.len()` (total packed static chunks), or add a separate `active_chunks` field?
3. **`axial_tilt_deg` disposition**: `ClimateConfig::axial_tilt_deg` is unused in legacy worldgen. Should it be removed in clean-slate, or wired into seasonal/latitudinal temperature variance?
4. **Large-grid (`32768x32768`) execution model**: Is the desired policy to reject oversized grids via `WorldgenLimits::max_transient_bytes`, or does a downstream phase require tiled/out-of-core Priority-Flood drainage?
5. **`auton-core` re-export path**: Legacy imports `auton_core::DetRng` at crate root; verify whether ratified `auton-core` exposes `auton_core::rng::DetRng` (and re-exports it at root) when wiring Stage 1A.
6. **`meta_bits` bit `6` vs bit `7`**: Should the two fault thresholds (`0.35` pass-seal vs `0.38` ore-bearing) be explicitly documented as named constants, or collapsed into one unified tectonic-fault predicate?
7. **`stratum_to_matter_comp` minimum mass**: Legacy clamped `grams.max(1.0)`. Confirm that rejecting `grams <= 0.0` (while allowing valid fractional masses like `0.1 g`) is the desired contract for callers.
