# `auton-ca` Clean-Slate Specification (Stage 0B)

- **Scope**: `/home/moose/git/auton/crates/auton-ca`
- **Legacy reference (read-only)**: `/home/moose/git/auton/legacy_ref/auton-ca`
- **Compatibility mode**: `clean-slate`
- **Foundation contract**: [SPEC.md](file:///home/moose/git/auton/SPEC.md) (`auton-core`)
- **Public facade stub**: [lib.rs](file:///home/moose/git/auton/crates/auton-ca/src/lib.rs)

---

## 1. Extracted Domain Concepts & Public Surface

`auton-ca` provides six deterministic, zero-`unsafe`, zero-global-state modules modeling elemental chemistry, continuous contact geometry, ecology, multi-node SI structural assemblies, sparse 2.5D cellular automata terrain/physics, and 2-level HPA* chunk routing.

### 1.1 `element` — Periodic Chemistry, Redox & Biochemistry
- **Constants**: `ELEMENT_COUNT = 24`, `Element::EMPTY = u8::MAX`, `ELEMENT_TABLE: [ElementProps; 24]` (SI atomic mass, E° redox potential V vs SHE, reference density kg/m³, melting/boiling K, specific heat J/(kg·K), resistivity Ω·m, relative permeability, oxide |ΔG°_f| kJ/mol O₂, base Mohs hardness, metallicity, bio toxicity).
- **Types**: `Element` (`#[repr(u8)]`, `0..=23`), `ElementProps`, `BondPhase` (`#[repr(u8)]`: `Metallic`, `IonicBrine`, `CovalentNetwork`, `MolecularOrg`, `Gas`), `MatterComp`, `DerivedMatterProps`, `ReactionOutcome`, `BiochemOutcome`, `ElementError`.
- **Byte layout invariant**: `size_of::<MatterComp>() == 40` (`grams: [f32; 6]`, `oxidation: f32`, `order: f32`, `ids: [u8; 6]`, `bond: BondPhase`).
- **Core domain rules**:
  - Sparse 6-slot mass-conserving elemental storage (`try_add_element`, `take_element`, `take_element_id`, `total_grams`, `mass_kg`, `element_grams`, `element_fraction`).
  - `derive_props(temp_k)`: continuous solid-solution alloy strengthening (`4 * dom * (1 - dom)`), interstitial carbon hardening, Wiedemann–Franz thermal conductivity, oxidation-penalized resistivity, Curie-limited ferromagnetism (`< 1043 K`), combustion enthalpy/ignition temperature, and biochemistry (hydration, digestible kcal/kg, fermentability, spoilage rate, putrefaction + heavy-metal toxicity).
  - `react_matter_pair`: mass-conserving exothermic combustion (`C -> CO2` 32.8 kJ/g, `H -> H2O` 120.0 kJ/g) & low-O₂ pyrolysis, aerobic sulfide roasting (`2 MS + 3 O2 -> 2 MO + 2 SO2`), symmetric Ellingham thermal reduction (carbon line vs metal oxide line) or electrolytic reduction (`V_decomp ≈ ΔG / 386`), molten alloy mixing, and high-T covalent vitrification/sintering.
  - `step_biochemistry`: anaerobic fermentation (276–335 K, preserves calories & lowers spoilage) vs. aerobic putrefaction (oxidizes organics, raises toxicity).
  - `stratum_hardness(mineral_id: u8) -> f32` const LUT for worldgen strata `0..=23`.

### 1.2 `geometry` — Continuous Shape, Contact Mechanics & Weathered Marks
- **Types**: `PhysicalGeometry`, `KinematicDeformOutcome`, `PhysicalMark`.
- **Byte layout invariant**: `size_of::<PhysicalMark>() == 16` (`motif_bits: u64`, `x: u16`, `y: u16`, `intensity_q: u16`, `hardness_q: u16`).
- **Core domain rules**:
  - Mode-free kinematic contact force (`apply_kinematic_force`): Hertzian contact duration (`1 ms` brittle to `10 ms` ductile), shear/anisotropy fiber yield, work-bounded frictional heating (`KE = J² / (2 * m_eff)`), asperity spark flash temperature, brittle conchoidal fracture with strict chip mass conservation, ductile hollowing/flattening, and fibrous cordage twisting.
  - `PhysicalGeometry` accessors: `from_matter`, `characteristic_length_m`, `planform_area_m2`, `rolling_resistance_coeff`, `aero_lift_coeff`.
  - `PhysicalMark`: decay rate `0.12 / h³` (clamped `[1e-5, 0.35]` per day) multiplied by `1 + 2.5 * moisture`; culled when `intensity_q <= 655`.

### 1.3 `ecology` — Fauna Cohorts & Pathogen Exposure
- **Types**: `FaunaCohort`.
- **Core domain rules**:
  - Daily logistic growth (`r = 0.04 * (1 - count / carrying_cap)`) via `&mut auton_core::DetRng`.
  - `harvest_one`: never drops cohort below `count == 1`; converts `body_mass_kg` into organic `MatterComp` (C 36%, H 8%, O 42%, N 11%, Ca 2%, P 1%).
  - `pathogen_exposure_risk(env_load, immune_strength, ablate_pathogens)`: returns `0.0` when ablated, non-finite, or `<= 0.01`; else clamped to `[0.0, 0.5]`.

### 1.4 `assembly` — Multi-Node Physical Assemblies (SI Solvers)
- **Constants**: `MAX_ASSEMBLY_NODES = 64`, `MAX_ASSEMBLY_JOINTS = 128`, `GRAVITY_M_S2 = 9.80665`, `AIR_DENSITY_KG_M3 = 1.225`, `WATER_DENSITY_KG_M3 = 1000.0`, `ATM_PRESSURE_PA = 101_325.0`, `GAS_CONSTANT_R = 8.31446`, `FARADAY_C_MOL = 96_485.33`.
- **Types**: `JointKind` (`#[repr(u8)]`), `AssemblyNode`, `AssemblyJoint`, `AssemblyTopologyCache`, `EmWavePulse`, `AssemblyEnv`, `AssemblyStepReport`, `StructuralAssembly`, `AssemblyError`.
- **Re-exports from `auton-core`**: `AssemblyId`, `AssemblyMarker`.
- **Core domain rules**:
  - Level-1 cached topology (`rebuild_topology_cache`): mass, Archimedes displaced volume (solid + sealed hollow), wing area/lift/drag, axle rolling friction, BFS conductive-graph connectivity over `ConductiveTouch` edges, galvanic EMF (`max E° - min E°` with `IonicBrine` bridge), symmetric Faraday/Lorentz coupling constant `k`, compliant gap actuation current, sealed cavity volume & piston area, optical focus gain, Helmholtz acoustic fundamental.
  - Level-2 passive SI integration (`step_si`):
    - Exact exponential thermal relaxation + Carnot-bounded ideal-gas steam work extraction (strict First-Law boiler cooling).
    - Exact closed-form exponential rotor evolution & integrated Joule heat / charge depletion (`Q = ∫I dt`, `E_J = ∫I²R dt`) guaranteeing discrete-time passivity at any `dt ∈ [0.01, 60.0]`.
    - `CompliantGap` relay actuation and `dI/dt` `EmWavePulse` emission.
    - `FlexibleTether` Hookean tension and tensile overload snapping.
    - Sub-stepped (1..=10) 3D kinematics: Archimedes buoyancy (no launch impulse on lift-off), rolling friction, quadratic aero drag, lift with barometric density decay (`exp(-z / 8500)`).

### 1.5 `grid` — Sparse 2.5D Cellular Automata Grid
- **Constants**: `CHUNK_DIM = 32`, `CHUNK_TILES = 1024`, `MAX_CHUNK_MARKS = 64`.
- **Types**: `TilePos`, `ChunkCoord`, `BaseTileStrata`, `StaticChunk`, `StaticBaseGrid`, `DynamicTileState`, `ChunkWaterFlux`, `HotTilePlanes`, `ColdTilePlanes`, `ActiveChunk`, `StepPhysicsPeaks`, `DirtySparseGrid`, `GridError`.
- **Byte layout invariants**:
  - `size_of::<BaseTileStrata>() == 20` (`elev_q: u32`, `river_f16: u16`, `temp_q: i16`, `meta_u16: u16`, `precip_q: u8`, `moist_q: u8`, `soil_q: u8`, `strata5: [u8; 5]`, packing 8 × 5-bit mineral IDs).
  - `HotTilePlanes`: `#[repr(align(32))]`, 8 × `[f32; 1024]` = 32 KiB.
  - `ColdTilePlanes`: 5 × `[f32; 1024]` + 1 × `[u64; 1024]` = 28 KiB, lazily allocated (`Option<Box<ColdTilePlanes>>`).
  - `StaticChunk::Uniform` collapses uniform chunks (e.g. ocean) to a single `BaseTileStrata`.
  - `marks: BTreeMap<ChunkCoord, Vec<PhysicalMark>>` decoupled from `ActiveChunk` so carvings never pin 32 KiB chunks in RAM.
- **Core domain rules**:
  - Bitmask-scanned active-physics (`active_physics_bitmask`) and loaded (`loaded_bitmask`) chunk sets.
  - Hourly physics (`tick.is_hour_boundary()`): sparse border snapshots, thermal diffusion across seams, downhill shallow-water flow with river replenishment, moisture seepage, pathogen advection/seeding/heat sterilization/ablation, air-flow & scent decay.
  - Daily physics (`tick.is_day_boundary()`): flora logistic recovery to soil/moisture carrying capacity, detritus & compaction decay, roughness relaxation, peak tracking, chunk reclamation when at equilibrium and unpopulated, `PhysicalMark` weathering.
  - Deterministic cross-chunk flux application sorted by `(dest_chunk, dest_ly, dest_lx, src_chunk)`.
  - Clean-slate additions: `DirtySparseGrid::try_new` (returns `Result<Self, GridError>`), `validate(&self) -> Result<(), GridError>`, bounds-checked tile/chunk accessors.

### 1.6 `hpa` — 2-Level Hierarchical HPA* Portal Graph
- **Types**: `PassabilitySpec`, `AStarScratch`, `PortalGraph`, `PortalError`.
- **Core domain rules**:
  - Level-0 chunk border portals (`DIR_E/W/S/N`) + 16-bit internal side-to-side connectivity mask (`internal_conn`) computed from 4-connected passable flood-fill per chunk.
  - Level-1 `8×8` chunk super-cluster (`L1_SHIFT = 3`) bridges for long-range routing (`chunk_dist > 24`).
  - Bounded open-addressed `AStarScratch` (4096 slots, 256-entry route cache keyed by `(start, goal)` and cluster versions).
  - Clean-slate fixes:
    - Removed global mutable `static NEXT_PORTAL_UID: AtomicU64`; caller supplies `graph_uid: u64` (or `build_with_spec` takes it explicitly).
    - `PortalGraph` stores its `PassabilitySpec` so `flush_dirty` reuses the exact spec instead of resetting to defaults.
    - Fallible bounds-checked constructors and queries returning `Result<_, PortalError>`.

---

## 2. Cross-Crate Updates for Clean-Slate `auton-core`

| Legacy Usage | Clean-Slate `auton-core` Replacement |
| --- | --- |
| `AssemblyId::new(idx, gen)` (coerces gen 0 → 1) | `GenId::try_new(idx, gen)` returning `Result<AssemblyId, PoolError>` |
| Doc reference to `SoaPool` in `assembly.rs` | `SlotPool<AssemblyMarker, StructuralAssembly>` |
| `Tick::is_hour_boundary()` / `is_day_boundary()` | Preserved; any tick advance uses `Tick::checked_next` / `saturating_next` |
| `clamp_finite`, `cbrtf`, `cosf`, `expf`, `exp2f_det`, `lnf`, `powf`, `sinf`, `sqrtf` | Preserved; checked variants (`checked_lnf`, `checked_ln_1pf`, `checked_sqrtf`, `checked_powf`) available where domain errors should not silently coerce to `0.0` |
| `DetRng::gen_bool` | Preserved (100% safe pure-Rust ChaCha8) |

---

## 3. Legacy Hazards & Defects Found in `legacy_ref/auton-ca`

| Module | File | Hazard | Severity |
| --- | --- | --- | --- |
| `hpa` | `hpa.rs` | Global mutable state: `static NEXT_PORTAL_UID: AtomicU64` and `pub fn next_portal_uid()` | High |
| `hpa` | `hpa.rs` | `flush_dirty` discards the original `PassabilitySpec` passed to `build_with_spec` and silently reverts to `Default` | High |
| `hpa` | `hpa.rs` | Unchecked indexing in `c_idx`, `l1_idx_chunk`, `has_direct_portal`, `next_chunk_step_with_scratch`; `chunks_x - 1` panics if `0` | High |
| `hpa` | `hpa.rs` | `AStarScratch::upsert` silently drops states after 32 linear-probe steps on collision overflow | Medium |
| `element` | `element.rs` | `add_element` / `take_element_id` guard `<= 0.0` which is `false` for `NaN`, allowing `NaN` to poison `grams` | High |
| `element` | `element.rs` | `derive_props`, `from_pairs`, and `step_biochemistry` use `f32::clamp` (propagates `NaN`) instead of `clamp_finite` | High |
| `element` | `element.rs` | `total_grams` and `derive_hardness` do not filter out `NaN`, `±Inf`, or `id >= ELEMENT_COUNT` | Medium |
| `element` | `element.rs` | Swallowed `bool` returns (`let _ = gas.add_element(...)`, `let _ = a.add_element(...)`, `let _ = push_gas(...)`) risk silent mass loss | High |
| `element` | `element.rs` | `step_biochemistry` checks `temp_k < 276.0 \|\| temp_k > 335.0 \|\| moisture < 0.1` — `NaN` bypasses all three guards | High |
| `geometry` | `geometry.rs` | `PhysicalMark::step_weathering` does not sanitize `dt_days` (`NaN` or negative values corrupt/resurrect marks) | High |
| `geometry` | `geometry.rs` | `apply_kinematic_force` swallows `chip.add_element` return and lacks `is_finite()` guard on `tool_hardness` | Medium |
| `geometry` | `geometry.rs` | `PhysicalGeometry::aero_lift_coeff` / `characteristic_length_m` / `planform_area_m2` do not guard all fields against `NaN`/`Inf` | Medium |
| `assembly` | `assembly.rs` | `step_si` does not sanitize all `AssemblyEnv` fields (`water_flow_m_s`, `wind_speed_m_s`, `external_thrust_n`, `terrain_elev_m`, etc.) against `NaN`/`Inf` | High |
| `assembly` | `assembly.rs` | `add_node` (`Option<u8>`) and `bind` (`bool`) discard failure reason; `bind` uses `.max()` which masks `NaN` | Medium |
| `assembly` | `assembly.rs` | `step_si` does not guard `x_m`, `y_m`, `z_m` against non-finite drift after integration | Medium |
| `grid` | `grid.rs` | `DirtySparseGrid::new` panics via `assert!` on invalid dimensions instead of returning `Result` | High |
| `grid` | `grid.rs` | Unchecked indexing panics on out-of-bounds `(x, y)` / `(cx, cy)` across `StaticBaseGrid` and `DirtySparseGrid` | High |
| `grid` | `grid.rs` | `f16_bits_to_f32` produces `Inf`/`NaN` for `exp == 0x1F` and mis-decodes subnormals (`exp == 0, mant != 0`) | High |
| `grid` | `grid.rs` | `BaseTileStrata::elevation_m()` returns unsanitized `f32::from_bits(self.elev_q)` (corrupted snapshots can inject `NaN`/`Inf`) | Medium |
| `grid` | `grid.rs` | `step_active_physics_with_peaks` calls `base_ref.get(m.x, m.y)` on deserialized `PhysicalMark` without bounds check | High |
| `grid` | `grid.rs` | `ensure_chunk_loaded_with_season` adds `seasonal_temp_offset_c` without `clamp_finite` | Medium |
| `grid` | `grid.rs` | No `DirtySparseGrid::validate()` to verify bitmask lengths, `active_chunks.len() == chunks_x * chunks_y`, and `marks` bounds after deserialization | High |
| `grid` | `grid.rs` | `arr1024*` serde helpers allocate via unbounded `Vec::deserialize` (mitigated only upstream by `auton-core` snapshot limits) | Low |

**Unsafe code**: None found anywhere in `legacy_ref/auton-ca/`.

---

## 4. Whitelisted Differential Oracles (for Stage 1B PBT)

Pure functions in `legacy_ref/auton-ca/` safe to reference **read-only** as differential oracles in Stage 1B:
- `/home/moose/git/auton/legacy_ref/auton-ca/src/element.rs`: `MatterComp::derive_props`, `MatterComp::derive_hardness`, `react_matter_pair`, `step_biochemistry`, `stratum_hardness`
- `/home/moose/git/auton/legacy_ref/auton-ca/src/geometry.rs`: `PhysicalGeometry::rolling_resistance_coeff`, `PhysicalGeometry::aero_lift_coeff`, `apply_kinematic_force`, `PhysicalMark::decay_rate_per_day`
- `/home/moose/git/auton/legacy_ref/auton-ca/src/assembly.rs`: `StructuralAssembly::rebuild_topology_cache`, `StructuralAssembly::step_si`
- `/home/moose/git/auton/legacy_ref/auton-ca/src/ecology.rs`: `pathogen_exposure_risk`

---

## 5. Quantitative Invariants & Regression Floor

1. **Byte Layouts (compile-time asserted)**:
   - `size_of::<MatterComp>() == 40`
   - `size_of::<PhysicalMark>() == 16`
   - `size_of::<BaseTileStrata>() == 20`
   - `align_of::<HotTilePlanes>() == 32`, `size_of::<HotTilePlanes>() == 32_768`
   - `CHUNK_DIM == 32`, `CHUNK_TILES == 1024`, `MAX_CHUNK_MARKS == 64`
2. **Chemistry & Conservation (`element`)**:
   - Element-wise mass conservation in `react_matter_pair`: `|sum_init(el) - sum_end(el)| < 1e-3 g` for Fe, O, C, H, S, Al, Zn, Cu, Sn across combustion, roasting, reduction, and alloying.
   - `Al2O3` resists carbon thermal reduction at `1550 K` (`oxidation` unchanged within `1e-5`) and reduces electrolytically at `4.5 V`, `1250 K`.
   - Unroasted sulfide (`ZnS`, 0 g O) stays `BondPhase::CovalentNetwork` under thermal reduction.
   - Smooth alloy curve: `0.01%` Sn in Cu changes hardness by `< 0.02`; `12%` Sn increases hardness by `> 0.3`.
   - Aerobic putrefaction yields `toxicity > fermented.toxicity + 0.15` and fewer `edible_kcal_per_kg` than anaerobic fermentation over 8 days at `300 K`.
   - Non-finite inputs (`NaN`, `±Inf`) or invalid element IDs (`>= 24`) never panic and never poison `MatterComp` or `DerivedMatterProps`.
3. **Geometry & Marks (`geometry`)**:
   - Brittle fracture strictly conserves mass: `|target_g + chip_g - init_g| < 1e-3`.
   - Hard glancing strike (flint on flint, `tang >= 0.35`, `impulse >= 15 N·s`) reaches `spark_temp_k > 650 K`.
   - Over 30 days at `moisture = 0.6`, soft mud (`h = 0.6`) decays to `< 0.05` while hard stone (`h = 6.5`) retains `> 0.90`.
   - `NaN` or negative `dt_days` / `impulse_n_s` never resurrect marks or emit non-finite outputs.
4. **Structural Assembly SI Physics (`assembly`)**:
   - Galvanic power balance: `|em_source_power_w - (joule_heat_w + em_mech_power_w)| < 1e-4` with `joule_heat_w >= 0.0`.
   - Generator passivity at `dt = 10.0 s`: `em_mech_power_w <= 0.0`, no angular-velocity sign overshoot, and deposited Joule heat `<= (ke_before - ke_after) + 1e-2 J`.
   - Steam cavity at zero ambient cooling strictly cools boiler (`First Law`).
   - Solid dense rock sinks; hollow hull floats without launch impulse at `dt = 10.0 s` (`z <= terrain + water_depth + 0.5`).
   - Tether holds moderate stretch and snaps on overload.
5. **Grid Physics (`grid`)**:
   - Closed-basin water conservation: `|init_w - end_w| < 1e-3`.
   - Thermal diffusion crosses chunk seams (`25.0 < nb_temp < 120.0`).
   - Pathogen ablation (`ablate_pathogens = true`) zeroes `pathogen_load` across updated chunks.
   - `BaseTileStrata` round-trips 8 × 5-bit strata IDs losslessly; `f16` decoding is always finite and non-negative.
   - `DirtySparseGrid::validate()` rejects mismatched bitmasks, invalid dimensions, and out-of-bounds `marks`.
6. **HPA* Routing (`hpa`)**:
   - Routes around walls and updates symmetrically after `mark_dirty` + `flush_dirty`.
   - `flush_dirty` preserves the original `PassabilitySpec`.
   - Zero global mutable state; identical graphs and queries yield identical steps.

---

## 6. Open Questions (Hostile Critic Pass)

1. **`PortalGraph` runtime identity without global `AtomicU64`:** Should `PortalGraph::build_with_spec` accept an explicit `graph_uid: u64` from the caller, derive a deterministic hash of `(chunks_x, chunks_y, adj, l1_adj, spec)`, or use `version` + a caller-managed epoch in `AStarScratch`?
2. **Full-slot `MatterComp` overflow behavior:** When all 6 slots are occupied and a reaction (`react_matter_pair`, `step_biochemistry`, or `apply_kinematic_force`) tries to add a 7th element, should it return `Err(ElementError::SlotTableFull)` and abort that transfer, or merge into an inert/ambient sink?
3. **`DirtySparseGrid` out-of-bounds contract:** Should tile/chunk accessors (`effective_elevation_m`, `water_depth_at`, `wall_height_at`, `excavate_tile`) return `Result<_, GridError>` everywhere, or provide `try_*` alongside clamped/total helpers for hot inner loops?
4. **`f16` river discharge encoding:** Should `BaseTileStrata::river_f16` enforce IEEE-754 half-precision subnormal decoding + clamp `exp == 0x1F` to `0.0` (or `65504.0`), or switch to a fixed-point `u16` scale?
5. **`AStarScratch` collision overflow:** On bounded 4096-slot table overflow (dense labyrinth maps), should `AStarScratch` return an explicit `PortalError::SearchTableFull`, silently stop like legacy, or allow an optional growable backing buffer?
6. **Deserialized `StructuralAssembly` invariants:** Should `StructuralAssembly` expose a `validate(&self) -> Result<(), AssemblyError>` method (checking `nodes.len() <= MAX_ASSEMBLY_NODES`, `joints.len() <= MAX_ASSEMBLY_JOINTS`, valid node indices, finite fields) analogous to `SlotPool::validate` and `DirtySparseGrid::validate`?
