// CA Hourly Stencil & Daily Growth Compute Kernel (ca_step.wgsl)
// Workgroup size: (16, 16, 1); dispatch: (2, 2, chunk_count) covering 32x32 tiles per chunk.

struct CaParams {
    chunk_count: u32,
    is_hour: u32,
    is_day: u32,
    ablate_pathogens: u32,
    seasonal_temp_offset_c: f32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
}

struct CaChunkMeta {
    nb_w: u32,
    nb_e: u32,
    nb_n: u32,
    nb_s: u32,
    crowd_seed: f32,
    still_active: u32,
    coord_x: u32,
    coord_y: u32,
}

struct CaBaseTile {
    elev_m: f32,
    river_discharge: f32,
    temp_mean_c: f32,
    surface_moisture: f32,
    soil_npk: f32,
    biome_id: u32,
    rough_target: f32,
    _pad: f32,
}

struct CaTileState {
    water_depth_m: f32,
    temperature_c: f32,
    flora_kcal: f32,
    pathogen_load: f32,
    detritus_mass: f32,
    moisture_delta: f32,
    surface_roughness: f32,
    compaction: f32,
    elev_delta_m: f32,
    roof_occlusion: f32,
    _p0: f32,
    _p1: f32,
}

struct CaChunkPeak {
    max_temp_bits: atomic<u32>,
    max_temp_pos: atomic<u32>,
    peak_path_bits: atomic<u32>,
    peak_path_pos: atomic<u32>,
}

const CHUNK_DIM: u32 = 32u;
const CHUNK_TILES: u32 = 1024u;
const NO_NEIGHBOR: u32 = 0xFFFFFFFFu;

@group(0) @binding(0) var<uniform> params: CaParams;
@group(0) @binding(1) var<storage, read> chunk_meta: array<CaChunkMeta>;
@group(0) @binding(2) var<storage, read> base_tiles: array<CaBaseTile>;
@group(0) @binding(3) var<storage, read> ca_in: array<CaTileState>;
@group(0) @binding(4) var<storage, read_write> ca_out: array<CaTileState>;
@group(0) @binding(5) var<storage, read_write> chunk_peaks: array<CaChunkPeak>;

fn encode_ord_f32(v: f32) -> u32 {
    let bits = bitcast<u32>(v);
    if ((bits & 0x80000000u) != 0u) {
        return ~bits;
    }
    return bits ^ 0x80000000u;
}

fn neighbor_idx(chunk_slot: u32, lx: i32, ly: i32, cmeta: CaChunkMeta) -> u32 {
    var nb_slot = chunk_slot;
    var nx = lx;
    var ny = ly;
    if (lx < 0) {
        nb_slot = cmeta.nb_w;
        nx = i32(CHUNK_DIM) - 1;
    } else if (lx >= i32(CHUNK_DIM)) {
        nb_slot = cmeta.nb_e;
        nx = 0;
    }
    if (ly < 0) {
        nb_slot = cmeta.nb_n;
        ny = i32(CHUNK_DIM) - 1;
    } else if (ly >= i32(CHUNK_DIM)) {
        nb_slot = cmeta.nb_s;
        ny = 0;
    }
    if (nb_slot == NO_NEIGHBOR || nb_slot >= params.chunk_count) {
        return NO_NEIGHBOR;
    }
    return nb_slot * CHUNK_TILES + u32(ny) * CHUNK_DIM + u32(nx);
}

@compute @workgroup_size(16, 16, 1)
fn ca_step_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let lx = gid.x;
    let ly = gid.y;
    let chunk_slot = gid.z;
    if (chunk_slot >= params.chunk_count || lx >= CHUNK_DIM || ly >= CHUNK_DIM) {
        return;
    }

    let cmeta = chunk_meta[chunk_slot];
    let idx = chunk_slot * CHUNK_TILES + ly * CHUNK_DIM + lx;
    let base = base_tiles[idx];
    var st = ca_in[idx];

    if (params.is_hour != 0u && cmeta.still_active != 0u) {
        // River recharge
        if (base.river_discharge > 25.0 && st.water_depth_m < 0.40) {
            st.water_depth_m = min(0.40, st.water_depth_m + 0.02);
        }

        let self_temp = st.temperature_c;
        let self_head = base.elev_m + st.elev_delta_m + st.water_depth_m;
        var temp_flux: f32 = 0.0;
        var water_flux: f32 = 0.0;
        var seepage: f32 = 0.0;
        var path_inflow: f32 = 0.0;

        let ilx = i32(lx);
        let ily = i32(ly);
        var offsets = array<vec2<i32>, 4>(
            vec2<i32>(-1, 0),
            vec2<i32>(1, 0),
            vec2<i32>(0, -1),
            vec2<i32>(0, 1),
        );

        for (var k: u32 = 0u; k < 4u; k = k + 1u) {
            let off = offsets[k];
            let nidx = neighbor_idx(chunk_slot, ilx + off.x, ily + off.y, cmeta);
            if (nidx == NO_NEIGHBOR) {
                continue;
            }
            let nb_base = base_tiles[nidx];
            let nb_st = ca_in[nidx];

            // Symmetric thermal stencil (threshold 0.02, factor 0.08)
            let dt = nb_st.temperature_c - self_temp;
            if (abs(dt) > 0.02) {
                temp_flux = temp_flux + dt * 0.08;
            }

            // Seepage & water head outflow/inflow (min drop 0.05, conservative 0.25x inflow)
            if (nb_st.water_depth_m > 0.05) {
                seepage = seepage + 0.005 * min(nb_st.water_depth_m, 1.0);
            }
            let nb_head = nb_base.elev_m + nb_st.elev_delta_m + nb_st.water_depth_m;
            let drop_out = self_head - nb_head;
            let drop_in = nb_head - self_head;
            if (drop_out > 0.05 && st.water_depth_m > 0.0) {
                water_flux = water_flux - min(st.water_depth_m * 0.25, drop_out * 0.1);
            }
            if (drop_in > 0.05 && nb_st.water_depth_m > 0.0) {
                water_flux = water_flux + 0.25 * min(nb_st.water_depth_m * 0.25, drop_in * 0.1);
            }

            // Pathogen advection
            if (nb_st.pathogen_load > st.pathogen_load) {
                path_inflow = path_inflow + (nb_st.pathogen_load - st.pathogen_load) * 0.04;
            }
        }

        st.water_depth_m = clamp(st.water_depth_m + water_flux, 0.0, 12.0);
        st.moisture_delta = clamp(st.moisture_delta + seepage, 0.0, 0.6);

        // Ambient thermal relaxation with roof occlusion shelter
        let ambient_c = base.temp_mean_c + params.seasonal_temp_offset_c;
        let shelter = clamp(st.roof_occlusion, 0.0, 1.0);
        let relax_rate = mix(0.12, 0.04, shelter);
        let relaxed_temp = self_temp + temp_flux + (ambient_c - self_temp) * relax_rate;
        st.temperature_c = clamp(relaxed_temp, -60.0, 2000.0);

        // Pathogen advection / seeding / sterilization / decay
        if (params.ablate_pathogens != 0u) {
            st.pathogen_load = 0.0;
        } else {
            var p = st.pathogen_load + path_inflow + cmeta.crowd_seed * 0.002;
            if (st.temperature_c > 60.0) {
                p = p * 0.2;
            } else {
                p = p * 0.96;
            }
            st.pathogen_load = clamp(p, 0.0, 1.0);
        }
    }

    if (params.is_day != 0u) {
        let eff_elev = base.elev_m + st.elev_delta_m;
        if (eff_elev > 0.0 && eff_elev < 195.0 && st.water_depth_m < 0.8) {
            let moisture = clamp(base.surface_moisture + st.moisture_delta, 0.0, 1.0);
            let carry_cap = max(0.0, 200.0 * base.soil_npk * (0.2 + 0.8 * moisture));
            let growth = (carry_cap - st.flora_kcal) * 0.05;
            st.flora_kcal = clamp(st.flora_kcal + growth, 0.0, max(carry_cap, st.flora_kcal));
        }

        // Detritus decay
        st.detritus_mass = max(0.0, st.detritus_mass * 0.92);

        // Idle pathogen update for inactive chunks
        if (cmeta.still_active == 0u) {
            if (params.ablate_pathogens != 0u) {
                st.pathogen_load = 0.0;
            } else {
                st.pathogen_load = clamp(st.pathogen_load * 0.95, 0.0, 1.0);
            }
        }

        // Compaction & roughness relaxation
        st.compaction = clamp(st.compaction * 0.96, 0.0, 1.0);
        st.surface_roughness = clamp(
            st.surface_roughness + (base.rough_target - st.surface_roughness) * 0.05,
            0.0,
            1.0,
        );

        // Per-chunk peak reduction
        let packed_pos = (ly << 16u) | lx;
        let t_ord = encode_ord_f32(st.temperature_c);
        let prev_t = atomicMax(&chunk_peaks[chunk_slot].max_temp_bits, t_ord);
        if (t_ord > prev_t) {
            atomicStore(&chunk_peaks[chunk_slot].max_temp_pos, packed_pos);
        }

        let p_ord = encode_ord_f32(st.pathogen_load);
        let prev_p = atomicMax(&chunk_peaks[chunk_slot].peak_path_bits, p_ord);
        if (p_ord > prev_p) {
            atomicStore(&chunk_peaks[chunk_slot].peak_path_pos, packed_pos);
        }
    }

    ca_out[idx] = st;
}
