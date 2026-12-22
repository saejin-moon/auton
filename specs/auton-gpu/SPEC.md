# `auton-gpu` Clean-Slate Specification (Stage 0B)

- **Scope**: `/home/moose/git/auton/crates/auton-gpu`
- **Legacy reference (read-only)**: `/home/moose/git/auton/legacy_ref/auton-gpu`
- **Compatibility mode**: `clean-slate`
- **Public facade stub**: [lib.rs](file:///home/moose/git/auton/crates/auton-gpu/src/lib.rs)
- **Safety tag**: None — `[high-assurance]` is **NOT** required because the legacy `unsafe` custom `RawWaker` executor is eliminated in favor of safe `std::task::Wake` (or `tokio`).

---

## 1. Extracted Domain Concepts & Public Surface

`auton-gpu` is an optional `wgpu`/WGSL compute backend for two batched kernels:
1. **CA Hourly Stencil & Daily Growth (`ca_step.wgsl`, entry `ca_step_main`)**
2. **Reactive Agent Body Integration & Wake-Queue Emission (`agent_body.wgsl`, entry `agent_body_main`)**

In clean-slate mode, `auton-gpu` exposes self-contained, `#[repr(C)]` `Pod + Zeroable` DTOs and typed errors, eliminating direct coupling to `auton-ca` (`DirtySparseGrid`, `StepPhysicsPeaks`) and `auton-mind` (`HotAgentState`, `CachedPhenotype`) internals. It depends only on ratified `auton_core::Tick` from the foundation crate (plus `wgpu` and `bytemuck`).

### 1.1 Backend Selection & Crossover
- `BackendMode`: `Auto` (default) | `Cpu` | `Gpu`.
  - `BackendMode::parse(&str) -> Result<Self, GpuError>` accepts ASCII case-insensitive `"auto" | "cpu" | "gpu"`.
- Crossover constants:
  - `AUTO_GPU_MIN_GRID_WIDTH: u16 = 4096`
  - `AUTO_GPU_MIN_AGENTS: usize = 25_000`
- `should_use_gpu(mode: BackendMode, grid_width: u16, agents: usize) -> bool`:
  - `Cpu => false`
  - `Gpu => true`
  - `Auto => grid_width >= AUTO_GPU_MIN_GRID_WIDTH || agents >= AUTO_GPU_MIN_AGENTS`

### 1.2 Hardware Capabilities & Engine Lifecycle
- `GpuCapabilities`: `adapter_name: String`, `max_storage_binding_bytes: u32`, `max_buffer_bytes: u64`, `max_workgroups_per_dim: u32`, `is_software_adapter: bool`.
- `GpuEngine::try_new() -> Result<Option<Self>, GpuError>`:
  - Probes a non-CPU (`DeviceType != Cpu`) high-performance adapter via `wgpu::Instance::default()`.
  - Returns `Ok(None)` cleanly when no hardware adapter exists.
  - Returns `Err(GpuError::AdapterRequestFailed | DeviceRequestFailed | ShaderValidationFailed)` on real backend errors instead of conflating them with missing hardware.
  - Uses 100% safe blocking wait (`std::task::Wake` + `Condvar` or `tokio`) with **zero `unsafe`**.

### 1.3 `GpuHotAgent` — 64-Byte Record Layout (`#[repr(C)]`, `Pod`, `Zeroable`)

| Offset | Field | Type | Meaning |
| --- | --- | --- | --- |
| `0..4` | `id_lo` | `u32` | Agent handle slot index |
| `4..8` | `id_hi` | `u32` | Agent handle generation |
| `8..12` | `x_f32` | `f32` | Continuous X tile coordinate |
| `12..16` | `y_f32` | `f32` | Continuous Y tile coordinate |
| `16..20` | `energy_kcal` | `f32` | Current energy reserve |
| `20..24` | `cap_kcal` | `f32` | Maximum energy capacity |
| `24..28` | `basal_kcal` | `f32` | Basal burn rate (kcal/day) |
| `28..32` | `hydration` | `f32` | Normalized hydration `[0, 1]` |
| `32..36` | `hyd_loss` | `f32` | Hydration loss rate (per day) |
| `36..40` | `core_temp_c` | `f32` | Core body temperature (°C) |
| `40..44` | `thermal_pref_c` | `f32` | Preferred core temperature (°C) |
| `44..48` | `thermal_span_c` | `f32` | Thermal tolerance span (°C) |
| `48..52` | `homeothermy` | `f32` | Homeothermic weight `[0, 1]` |
| `52..56` | `integrity` | `f32` | Tissue integrity `[0, 1]` |
| `56..60` | `fatigue` | `f32` | Fatigue `[0, 1]` |
| `60..64` | `flags_stride` | `u32` | Packed `AgentBodyFlags` |

`AgentBodyFlags` bit layout:
- bit `[0]`: `alive`
- bit `[1]`: `held_item`
- bit `[2]`: `mounted`
- bit `[3]`: `has_peer_nearby`
- bits `[4..8]`: `active_prim` (`0 = Move`, `9 = Ingest`, `15 = Rest`)
- bits `[8..16]`: `wake_phase` (`0..=255`)
- bits `[16..32]`: reserved (`0`)

Compile-time guarantee: `size_of::<GpuHotAgent>() == 64`.

### 1.4 `ca_step.wgsl` Contract (`ca_step_main`, `@workgroup_size(16, 16, 1)`)

- Dispatch dimensions: `(2, 2, chunk_count)` covering `32 x 32` (`CHUNK_TILES = 1024`) tiles per active chunk.
- Bindings (`@group(0)`):
  - `@binding(0)` uniform `CaParams` (`chunk_count`, `is_hour`, `is_day`, `ablate_pathogens`, `seasonal_temp_offset_c`, padding).
  - `@binding(1)` storage read `array<CaChunkMeta>` (`32B` per chunk: `nb_w/e/n/s`, `crowd_seed`, `still_active`, `coord_x`, `coord_y`; `u32::MAX` = no neighbor).
  - `@binding(2)` storage read `array<CaBaseTile>` (`32B` per tile: `elev_m`, `river_discharge`, `temp_mean_c`, `surface_moisture`, `soil_npk`, `biome_id`, `rough_target`, `_pad`).
  - `@binding(3)` storage read `array<CaTileState>` (`48B` per tile: `water_depth_m`, `temperature_c`, `flora_kcal`, `pathogen_load`, `detritus_mass`, `moisture_delta`, `surface_roughness`, `compaction`, `elev_delta_m`, `roof_occlusion`, `_p0`, `_p1`).
  - `@binding(4)` storage read_write `array<CaTileState>` (output state, same layout as binding 3).
  - `@binding(5)` storage read_write `array<CaChunkPeak>` (`16B` per chunk: order-preserving `max_temp_bits`, `max_temp_pos`, `peak_path_bits`, `peak_path_pos`).
- State transitions:
  - **Hourly** (`is_hour && still_active != 0`): river recharge (`river_discharge > 25.0`, `water_depth_m < 0.40`), symmetric 4-neighbor thermal stencil (threshold `0.02`, factor `0.08`), neighbor seepage, water head outflow/inflow (`eff_head = elev_m + elev_delta_m + water_depth_m`, min drop `0.05`, conservative `0.25x` inflow scale), pathogen advection/seeding/heat sterilization/decay (forced `0.0` when `ablate_pathogens != 0`), ambient thermal relaxation with roof occlusion shelter, clamped outputs (`water_depth_m ∈ [0, 12]`, `moisture_delta ∈ [0, 0.6]`, `temperature_c ∈ [-60, 2000]`, `pathogen_load ∈ [0, 1]`).
  - **Daily** (`is_day`): flora carrying capacity & growth (`eff_elev ∈ (0, 195)`, `water_depth_m < 0.8`), detritus decay (`0.92x`), idle pathogen update (`still_active == 0`), compaction/roughness relaxation, per-chunk peak reduction (`max_temp_c`, `peak_pathogen`, packed `(y << 16) | x`).
- Error contract: `step_active_ca` validates `meta.len() == base_tiles.len() / 1024 == ca_in.len() / 1024 == ca_out.len() / 1024`, `nb_*` in `0..chunk_count | u32::MAX`, `seasonal_temp_offset_c.is_finite()`, buffer byte sizes against `max_storage_binding_bytes`/`max_buffer_bytes`, and `chunk_count <= max_workgroups_per_dim`. It performs **no** silent CPU fallback.

### 1.5 `agent_body.wgsl` Contract (`agent_body_main`, `@workgroup_size(256, 1, 1)`)

- Dispatch dimensions: `(agent_count.div_ceil(256), 1, 1)`.
- Bindings (`@group(0)`):
  - `@binding(0)` uniform `AgentParams` (`agent_count`, `tick_lo`, `width`, `height`, `dt_days`, `max_stride_tiles`, `seed_lo`, `wake_period`).
  - `@binding(1)` storage read_write `array<GpuHotAgent>` (`64B` per agent).
  - `@binding(2)` storage read_write `array<u32>` (`wake_queue`, capacity `>= agent_count`).
  - `@binding(3)` storage read_write `atomic<u32>` (`wake_counter`).
- State transitions (skipping agents with `alive == 0`):
  - Vital integration: `energy_kcal`, `hydration`, `fatigue`, `core_temp_c` relaxation toward `thermal_pref_c * homeothermy + 20.0 * (1 - homeothermy)`, `integrity` loss on starvation/dehydration or healing when well-fed/hydrated.
  - Death: if `integrity <= 0.0`, clear `alive` bit, append agent index to `wake_queue`, return.
  - Primitive action: `Rest (15)` recovers fatigue; `Move (0)` hashes `(id_lo ^ (i * 2654435761), seed_lo, tick_lo)` for angle and moves up to `max_stride_tiles`, clamped to `[0, width - 1] x [0, height - 1]`.
  - Wake emission: emits index when dead, crisis (`energy < 0.32 * cap || hydration < 0.30 || integrity < 0.55`), `held_item | mounted | has_peer_nearby`, or periodic `(tick_lo + wake_phase) % wake_period == 0`.
- Error contract: `step_agent_bodies` validates `width >= 1`, `height >= 1`, finite non-negative `dt_days`/`max_stride_tiles`, `wake_period >= 1`, buffer size limits, and workgroup limits; bounds-guards `slot < agent_count` in the shader; returns `Result<usize, GpuError>` (wake count).

---

## 2. Legacy Hazards & Defects Found in `legacy_ref/auton-gpu`

| Area | Location | Hazard | Severity |
| --- | --- | --- | --- |
| `unsafe` | `src/lib.rs` (`block_on`) | Custom `RawWakerVTable` using `Arc::from_raw`/`into_raw`/`mem::forget` and raw pointer deref `&*(ptr as *const Thread)` with unguarded `thread::park()` loop (deadlock/UB risk). | **Critical** |
| Panics / Unwraps | `src/lib.rs` (`step_active_ca`, `step_agent_bodies`) | Repeated `.unwrap()` on `Option<wgpu::Buffer>` and `active_chunks[ci]`; `device.poll(...)` result discarded (`let _ =`); `map_async` error callback discarded (`|_| {}`), causing panic in `get_mapped_range()` on device loss. | **High** |
| Buffer / Binding Limits | `src/lib.rs` (`ensure_ca_capacity`, `ensure_agent_capacity`) | No checks against `max_storage_buffer_binding_size`, `max_buffer_size`, or `max_compute_workgroups_per_dimension` (`65535`); unchecked `u32` casts and byte-size arithmetic. | **High** |
| Shader OOB | `ca_step.wgsl`, `agent_body.wgsl` | `nb_slot` is not bounds-checked against `params.chunk_count`; `wake_queue[slot]` is not bounds-checked against `params.agent_count`. | **High** |
| Silent CPU Fallback | `src/lib.rs` (`step_active_ca`, `try_new`) | `work_indices.is_empty()` silently delegates to CPU `grid.step_active_physics_with_peaks(...)`; `try_new` discards adapter error via `.ok()`, hiding backend faults as "no GPU". | **High** |
| Peak Reduction Race | `ca_step.wgsl` | Two-step `atomicMax` on `max_temp_bits`/`peak_path_bits` followed by separate `atomicStore` on `pos` allows torn `(value, pos)` pairs under concurrent contention. | **High** |
| NaN / Inf & Underflow | `agent_body.wgsl`, `ca_step.wgsl`, `src/lib.rs` | `params.width - 1u` / `height - 1u` underflows `u32` if `0`; `NaN` propagates through `clamp` and poisons `atomicMax` peaks forever; `NaN` integrity skips death (`<= 0.0` is false); `decode_ord_f32(0)` silently returns `-60.0`; `apply_to` assigns unsanitized floats. | **High** |
| PCIe Readback Bottleneck | `src/lib.rs` | Per-tick `HashMap`/staging `Vec` allocations, per-tick re-upload of static `base_tiles`, per-tick `BindGroup` recreation, full `ca_out` readback, and **two sequential synchronous readback stalls** per `step_agent_bodies` call. | **Medium** |
| Legacy Crate Coupling | `Cargo.toml`, `src/lib.rs` | Direct coupling to `auton-ca` (`DirtySparseGrid`, `StepPhysicsPeaks`) and `auton-mind` (`HotAgentState`, `CachedPhenotype`), plus embedded CPU `marks`/cold-field decay inside GPU step and dead `let _ = clamp_finite;`. | **Medium** |

---

## 3. Quantitative Invariants & Regression Floor

1. **Byte-Layout Invariants** (checked at compile time):
   - `size_of::<GpuHotAgent>() == 64`
   - `size_of::<CaChunkMeta>() == 32`
   - `size_of::<CaBaseTile>() == 32`
   - `size_of::<CaTileState>() == 48`
   - `size_of::<CaChunkPeak>() == 16`
   - All `#[repr(C)]` structs implement `bytemuck::Pod + Zeroable` with explicit padding and no implicit holes.
2. **Crossover Function (`should_use_gpu`)**:
   - `should_use_gpu(Cpu, w, n) == false` for all `(w, n)`.
   - `should_use_gpu(Gpu, w, n) == true` for all `(w, n)`.
   - `should_use_gpu(Auto, 4095, 24_999) == false`.
   - `should_use_gpu(Auto, 4096, 0) == true`.
   - `should_use_gpu(Auto, 0, 25_000) == true`.
3. **Hardware-Optional Graceful Skip**:
   - `GpuEngine::try_new()` must return `Ok(None)` (never panic) on machines with no non-CPU `wgpu` adapter.
   - Hardware-dependent tests must log a skip message and pass cleanly when `try_new()` returns `Ok(None)`.
4. **GPU-vs-CPU Numerical Tolerance** (when hardware adapter is available):
   - Hourly CA temperature delta: `max |temp_gpu - temp_cpu| < 1e-2` °C.
   - Daily CA peak temperature delta: `|max_temp_gpu - max_temp_cpu| < 1e-2` °C.
   - All output floats in both kernels (`ca_out`, `peaks`, `agents`) must be finite (no `NaN`/`±Inf`).
5. **Agent Body Scale & Sparse Wake Floor** (when hardware adapter is available):
   - Dispatching `50_000` agents completes without buffer/workgroup errors.
   - Crisis/periodic wake emission yields `0 < wake_count < 50_000`.
   - Dead agents (`integrity <= 0.0`) have `alive == 0` and are emitted exactly once in `wake_queue`.
6. **Input Validation & Bounds**:
   - Rejects `width == 0 || height == 0`, negative/non-finite `dt_days`, negative/non-finite `max_stride_tiles`, non-finite `seasonal_temp_offset_c`, mismatched CA slice lengths, out-of-range neighbor slots, and sizes exceeding adapter limits with typed `GpuError` variants (no panics).

---

## 4. Hostile Critic Pass & Open Questions

1. **Torn Peak Reduction Encoding**: Should `ca_step.wgsl` pack `(t_ord, pos)` into a `u64` atomic (requiring `SHADER_INT64_ATOMIC_MIN_MAX` if supported) or encode a quantized 16-bit value + 16-bit local tile index into a single `atomic<u32>` so `(value, pos)` updates are strictly atomic on all WebGPU/Vulkan baseline devices?
2. **Ambient Temperature in `agent_body.wgsl`**: The legacy shader hardcodes `20.0` °C for ambient thermal relaxation. Should a clean-slate revision accept an optional per-agent `ambient_temp_c` (or tile temperature lookup buffer), or preserve the `20.0` °C constant for v1 parity?
3. **Static `base_tiles` Residency**: Should `GpuEngine` expose a separate upload handle/method for static `CaBaseTile` data to avoid re-uploading unchanged terrain across PCIe on every hourly/daily tick?
4. **Wake-Queue Single Readback**: Should `step_agent_bodies` fuse the `wake_counter` + `wake_queue` copy into a single command submission (reading `wake_queue` up to capacity or fixed chunk) vs keeping the two-stage readback when `wake_n << agent_count`?
5. **Crate Dependencies (`Cargo.toml`)**: `crates/auton-gpu/Cargo.toml` currently lists `auton-ca` and `auton-mind`. Should those dependencies be removed in favor of thin adapter modules in `auton-sim` (keeping `auton-gpu` decoupled)?
6. **Deterministic Mass Conservation**: In `ca_step.wgsl`, neighbor inflow is scaled conservatively by `0.25x` while outflow is not split across neighbors, so water volume can drift slightly from exact conservation. Is that approximation acceptable within the `< 1e-2` tolerance floor, or should Stage 1 switch to a two-pass flux-balanced step?
