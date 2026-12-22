// Reactive Agent Body Integration & Wake-Queue Emission Kernel (agent_body.wgsl)
// Workgroup size: (256, 1, 1); dispatch: (ceil(agent_count / 256), 1, 1).

struct AgentParams {
    agent_count: u32,
    tick_lo: u32,
    width: u32,
    height: u32,
    dt_days: f32,
    max_stride_tiles: f32,
    seed_lo: u32,
    wake_period: u32,
}

struct GpuHotAgent {
    id_lo: u32,
    id_hi: u32,
    x_f32: f32,
    y_f32: f32,
    energy_kcal: f32,
    cap_kcal: f32,
    basal_kcal: f32,
    hydration: f32,
    hyd_loss: f32,
    core_temp_c: f32,
    thermal_pref_c: f32,
    thermal_span_c: f32,
    homeothermy: f32,
    integrity: f32,
    fatigue: f32,
    flags_stride: u32,
}

const ALIVE_BIT: u32 = 1u;
const SPECIAL_WAKE_MASK: u32 = 0x0Eu; // held_item (1<<1) | mounted (1<<2) | has_peer_nearby (1<<3)
const PRIM_MOVE: u32 = 0u;
const PRIM_REST: u32 = 15u;
const TWO_PI: f32 = 6.28318530718;

@group(0) @binding(0) var<uniform> params: AgentParams;
@group(0) @binding(1) var<storage, read_write> agents: array<GpuHotAgent>;
@group(0) @binding(2) var<storage, read_write> wake_queue: array<u32>;
@group(0) @binding(3) var<storage, read_write> wake_counter: atomic<u32>;

fn hash3(a: u32, b: u32, c: u32) -> u32 {
    var h = a ^ (b * 2246822519u) ^ (c * 3266489917u);
    h = (h ^ (h >> 15u)) * 2246822519u;
    h = (h ^ (h >> 13u)) * 3266489917u;
    return h ^ (h >> 16u);
}

fn emit_wake(idx: u32) {
    let slot = atomicAdd(&wake_counter, 1u);
    if (slot < params.agent_count) {
        wake_queue[slot] = idx;
    }
}

@compute @workgroup_size(256, 1, 1)
fn agent_body_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= params.agent_count) {
        return;
    }

    var a = agents[i];
    if ((a.flags_stride & ALIVE_BIT) == 0u) {
        return;
    }

    // Immediate death check before any vital healing can resurrect integrity <= 0.0
    if (a.integrity <= 0.0) {
        a.integrity = 0.0;
        a.flags_stride = a.flags_stride & (~ALIVE_BIT);
        agents[i] = a;
        emit_wake(i);
        return;
    }

    let dt = max(0.0, params.dt_days);
    let cap = max(a.cap_kcal, 1.0);

    // Vital integration
    a.energy_kcal = clamp(a.energy_kcal - a.basal_kcal * dt, 0.0, cap);
    a.hydration = clamp(a.hydration - a.hyd_loss * dt, 0.0, 1.0);

    let hw = clamp(a.homeothermy, 0.0, 1.0);
    let target_temp = a.thermal_pref_c * hw + 20.0 * (1.0 - hw);
    a.core_temp_c = a.core_temp_c + (target_temp - a.core_temp_c) * min(1.0, dt * 4.0);

    let starving = a.energy_kcal <= 0.0;
    let dehydrated = a.hydration <= 0.0;
    if (starving || dehydrated) {
        a.integrity = a.integrity - 0.10 * dt;
    } else if (a.energy_kcal > 0.5 * cap && a.hydration > 0.5) {
        a.integrity = min(1.0, a.integrity + 0.02 * dt);
    }

    // Death check
    if (a.integrity <= 0.0) {
        a.integrity = 0.0;
        a.flags_stride = a.flags_stride & (~ALIVE_BIT);
        agents[i] = a;
        emit_wake(i);
        return;
    }

    // Primitive action
    let active_prim = (a.flags_stride >> 4u) & 0x0Fu;
    let max_x = f32(params.width - 1u);
    let max_y = f32(params.height - 1u);

    if (active_prim == PRIM_REST) {
        a.fatigue = clamp(a.fatigue - 0.25 * dt, 0.0, 1.0);
    } else if (active_prim == PRIM_MOVE) {
        let h = hash3(a.id_lo ^ (i * 2654435761u), params.seed_lo, params.tick_lo);
        let angle = (f32(h & 0xFFFFu) / 65536.0) * TWO_PI;
        let step_frac = f32((h >> 16u) & 0xFFFFu) / 65535.0;
        let dist = params.max_stride_tiles * step_frac;
        a.x_f32 = clamp(a.x_f32 + cos(angle) * dist, 0.0, max_x);
        a.y_f32 = clamp(a.y_f32 + sin(angle) * dist, 0.0, max_y);
        a.fatigue = clamp(a.fatigue + 0.04 * dt, 0.0, 1.0);
    }

    agents[i] = a;

    // Wake emission
    let crisis = a.energy_kcal < (0.32 * cap) || a.hydration < 0.30 || a.integrity < 0.55;
    let special = (a.flags_stride & SPECIAL_WAKE_MASK) != 0u;
    let wake_phase = (a.flags_stride >> 8u) & 0xFFu;
    let periodic = ((params.tick_lo + wake_phase) % params.wake_period) == 0u;

    if (crisis || special || periodic) {
        emit_wake(i);
    }
}
