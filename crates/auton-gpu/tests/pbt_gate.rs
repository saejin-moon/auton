//! Stage 1B Blind Property-Based Test (PBT) gate for `auton-gpu`.
//!
//! Derived strictly from `specs/auton-gpu/SPEC.md` and the public contract in `src/lib.rs`.
//! No implementation details are assumed.

use auton_gpu::{
    should_use_gpu, AgentBodyFlags, BackendMode, CaBaseTile, CaChunkMeta, CaChunkPeak,
    CaTileState, GpuError, GpuHotAgent, AUTO_GPU_MIN_AGENTS, AUTO_GPU_MIN_GRID_WIDTH,
    GPU_HOT_AGENT_SIZE,
};
use bytemuck::{bytes_of, from_bytes};
use proptest::prelude::*;
use std::mem::size_of;

/// Arbitrary `f32` covering normal values, `-0.0`, subnormals, `±Inf`, and arbitrary `NaN` payloads.
fn arb_f32_bits() -> impl Strategy<Value = f32> {
    prop_oneof![
        4 => any::<u32>().prop_map(f32::from_bits),
        1 => prop_oneof![
            Just(0.0_f32),
            Just(-0.0_f32),
            Just(f32::NAN),
            Just(f32::from_bits(0x7FC0_0001)),
            Just(f32::from_bits(0xFFC0_0001)),
            Just(f32::INFINITY),
            Just(f32::NEG_INFINITY),
            Just(f32::MIN),
            Just(f32::MAX),
            Just(f32::MIN_POSITIVE),
            Just(f32::from_bits(1)), // smallest positive subnormal
            Just(f32::from_bits(0x8000_0001)), // smallest magnitude negative subnormal
        ],
    ]
}

fn arb_backend_mode() -> impl Strategy<Value = BackendMode> {
    prop_oneof![
        Just(BackendMode::Auto),
        Just(BackendMode::Cpu),
        Just(BackendMode::Gpu),
    ]
}

fn arb_grid_width() -> impl Strategy<Value = u16> {
    prop_oneof![
        3 => any::<u16>(),
        1 => AUTO_GPU_MIN_GRID_WIDTH.saturating_sub(2)..=AUTO_GPU_MIN_GRID_WIDTH.saturating_add(2),
    ]
}

fn arb_agent_count() -> impl Strategy<Value = usize> {
    prop_oneof![
        3 => any::<usize>(),
        1 => AUTO_GPU_MIN_AGENTS.saturating_sub(2)..=AUTO_GPU_MIN_AGENTS.saturating_add(2),
    ]
}

fn arb_case_permutation(base: &'static str) -> impl Strategy<Value = String> {
    let len = base.len();
    proptest::collection::vec(any::<bool>(), len).prop_map(move |upper_mask| {
        base.bytes()
            .zip(upper_mask)
            .map(|(b, upper)| {
                if upper {
                    b.to_ascii_uppercase() as char
                } else {
                    b.to_ascii_lowercase() as char
                }
            })
            .collect()
    })
}

fn arb_ca_chunk_meta() -> impl Strategy<Value = CaChunkMeta> {
    (
        any::<u32>(),
        any::<u32>(),
        any::<u32>(),
        any::<u32>(),
        arb_f32_bits(),
        any::<u32>(),
        any::<u32>(),
        any::<u32>(),
    )
        .prop_map(
            |(nb_w, nb_e, nb_n, nb_s, crowd_seed, still_active, coord_x, coord_y)| CaChunkMeta {
                nb_w,
                nb_e,
                nb_n,
                nb_s,
                crowd_seed,
                still_active,
                coord_x,
                coord_y,
            },
        )
}

fn arb_ca_base_tile() -> impl Strategy<Value = CaBaseTile> {
    (
        arb_f32_bits(),
        arb_f32_bits(),
        arb_f32_bits(),
        arb_f32_bits(),
        arb_f32_bits(),
        any::<u32>(),
        arb_f32_bits(),
        arb_f32_bits(),
    )
        .prop_map(
            |(
                elev_m,
                river_discharge,
                temp_mean_c,
                surface_moisture,
                soil_npk,
                biome_id,
                rough_target,
                _pad,
            )| CaBaseTile {
                elev_m,
                river_discharge,
                temp_mean_c,
                surface_moisture,
                soil_npk,
                biome_id,
                rough_target,
                _pad,
            },
        )
}

fn arb_ca_tile_state() -> impl Strategy<Value = CaTileState> {
    (
        (
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
        ),
        (
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
        ),
    )
        .prop_map(
            |(
                (
                    water_depth_m,
                    temperature_c,
                    flora_kcal,
                    pathogen_load,
                    detritus_mass,
                    moisture_delta,
                ),
                (surface_roughness, compaction, elev_delta_m, roof_occlusion, _p0, _p1),
            )| CaTileState {
                water_depth_m,
                temperature_c,
                flora_kcal,
                pathogen_load,
                detritus_mass,
                moisture_delta,
                surface_roughness,
                compaction,
                elev_delta_m,
                roof_occlusion,
                _p0,
                _p1,
            },
        )
}

fn arb_ca_chunk_peak() -> impl Strategy<Value = CaChunkPeak> {
    (any::<u32>(), any::<u32>(), any::<u32>(), any::<u32>()).prop_map(
        |(max_temp_bits, max_temp_pos, peak_path_bits, peak_path_pos)| CaChunkPeak {
            max_temp_bits,
            max_temp_pos,
            peak_path_bits,
            peak_path_pos,
        },
    )
}

fn arb_gpu_hot_agent() -> impl Strategy<Value = GpuHotAgent> {
    (
        (any::<u32>(), any::<u32>(), any::<u32>()),
        (
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
        ),
        (
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
            arb_f32_bits(),
        ),
    )
        .prop_map(
            |(
                (id_lo, id_hi, flags_stride),
                (x_f32, y_f32, energy_kcal, cap_kcal, basal_kcal, hydration, hyd_loss),
                (core_temp_c, thermal_pref_c, thermal_span_c, homeothermy, integrity, fatigue),
            )| GpuHotAgent {
                id_lo,
                id_hi,
                x_f32,
                y_f32,
                energy_kcal,
                cap_kcal,
                basal_kcal,
                hydration,
                hyd_loss,
                core_temp_c,
                thermal_pref_c,
                thermal_span_c,
                homeothermy,
                integrity,
                fatigue,
                flags_stride,
            },
        )
}

proptest! {
    #[test]
    fn should_use_gpu_matches_spec(
        mode in arb_backend_mode(),
        grid_width in arb_grid_width(),
        agents in arb_agent_count(),
    ) {
        let expected = match mode {
            BackendMode::Cpu => false,
            BackendMode::Gpu => true,
            BackendMode::Auto => {
                grid_width >= AUTO_GPU_MIN_GRID_WIDTH || agents >= AUTO_GPU_MIN_AGENTS
            }
        };
        prop_assert_eq!(should_use_gpu(mode, grid_width, agents), expected);
    }

    #[test]
    fn backend_mode_parse_accepts_case_permutations(
        (raw, expected) in prop_oneof![
            arb_case_permutation("auto").prop_map(|s| (s, BackendMode::Auto)),
            arb_case_permutation("cpu").prop_map(|s| (s, BackendMode::Cpu)),
            arb_case_permutation("gpu").prop_map(|s| (s, BackendMode::Gpu)),
        ]
    ) {
        prop_assert_eq!(BackendMode::parse(&raw), Ok(expected));
    }

    #[test]
    fn backend_mode_parse_rejects_non_matching_strings(s in "\\PC*") {
        let is_valid = s.eq_ignore_ascii_case("auto")
            || s.eq_ignore_ascii_case("cpu")
            || s.eq_ignore_ascii_case("gpu");
        if !is_valid {
            let res = BackendMode::parse(&s);
            prop_assert_eq!(res, Err(GpuError::InvalidBackendMode { value: s }));
        }
    }

    #[test]
    fn agent_body_flags_round_trip_and_bit_layout(
        alive in any::<bool>(),
        held_item in any::<bool>(),
        mounted in any::<bool>(),
        has_peer_nearby in any::<bool>(),
        active_prim in any::<u8>(),
        wake_phase in any::<u8>(),
    ) {
        let flags = AgentBodyFlags::pack(
            alive,
            held_item,
            mounted,
            has_peer_nearby,
            active_prim,
            wake_phase,
        );
        let masked_prim = active_prim & (AgentBodyFlags::PRIM_MASK as u8);

        // Accessor round-trip invariants
        prop_assert_eq!(flags.is_alive(), alive);
        prop_assert_eq!(flags.has_held_item(), held_item);
        prop_assert_eq!(flags.is_mounted(), mounted);
        prop_assert_eq!(flags.has_peer_nearby(), has_peer_nearby);
        prop_assert_eq!(flags.active_prim(), masked_prim);
        prop_assert_eq!(flags.wake_phase(), wake_phase);

        // Exact bit layout invariants from SPEC §1.3
        let expected_bits = (u32::from(alive) << 0)
            | (u32::from(held_item) << 1)
            | (u32::from(mounted) << 2)
            | (u32::from(has_peer_nearby) << 3)
            | (u32::from(masked_prim) << 4)
            | (u32::from(wake_phase) << 8);
        prop_assert_eq!(flags.0, expected_bits);
        prop_assert_eq!(flags.0 & 0xFFFF_0000, 0);
    }

    #[test]
    fn gpu_hot_agent_flags_accessor_round_trip(
        mut agent in arb_gpu_hot_agent(),
        raw_flags in any::<u32>(),
    ) {
        let flags = AgentBodyFlags(raw_flags);
        agent.set_flags(flags);
        prop_assert_eq!(agent.flags_stride, raw_flags);
        prop_assert_eq!(agent.flags(), flags);
    }

    #[test]
    fn sanitize_inplace_guarantees_finite_and_clamped_position(
        mut agent in arb_gpu_hot_agent(),
        width in 1u16..=u16::MAX,
        height in 1u16..=u16::MAX,
    ) {
        prop_assert_eq!(agent.sanitize_inplace(width, height), Ok(()));
        prop_assert!(agent.all_fields_finite());

        let max_x = f32::from(width - 1);
        let max_y = f32::from(height - 1);
        prop_assert!(agent.x_f32 >= 0.0 && agent.x_f32 <= max_x);
        prop_assert!(agent.y_f32 >= 0.0 && agent.y_f32 <= max_y);

        // Idempotence: sanitizing an already-sanitized record must not change any bits.
        let snapshot = bytes_of(&agent).to_vec();
        prop_assert_eq!(agent.sanitize_inplace(width, height), Ok(()));
        prop_assert_eq!(bytes_of(&agent), snapshot.as_slice());
    }

    #[test]
    fn sanitize_inplace_rejects_zero_dimensions(
        mut agent in arb_gpu_hot_agent(),
        (width, height) in prop_oneof![
            any::<u16>().prop_map(|h| (0u16, h)),
            any::<u16>().prop_map(|w| (w, 0u16)),
        ],
    ) {
        prop_assert_eq!(
            agent.sanitize_inplace(width, height),
            Err(GpuError::InvalidGridDimensions {
                width: u32::from(width),
                height: u32::from(height),
            })
        );
    }

    #[test]
    fn decode_max_temp_c_never_panics_and_returns_finite_or_none(
        peak in arb_ca_chunk_peak(),
    ) {
        let decoded = peak.decode_max_temp_c();
        if peak.max_temp_bits == 0 {
            prop_assert_eq!(decoded, None);
        }
        if let Some(temp_c) = decoded {
            prop_assert!(temp_c.is_finite());
        }
    }

    #[test]
    fn pod_round_trip_ca_chunk_meta(val in arb_ca_chunk_meta()) {
        prop_assert_eq!(size_of::<CaChunkMeta>(), 32);
        let raw = bytes_of(&val);
        prop_assert_eq!(raw.len(), 32);
        let back: &CaChunkMeta = from_bytes(raw);
        prop_assert_eq!(bytes_of(back), raw);
    }

    #[test]
    fn pod_round_trip_ca_base_tile(val in arb_ca_base_tile()) {
        prop_assert_eq!(size_of::<CaBaseTile>(), 32);
        let raw = bytes_of(&val);
        prop_assert_eq!(raw.len(), 32);
        let back: &CaBaseTile = from_bytes(raw);
        prop_assert_eq!(bytes_of(back), raw);
    }

    #[test]
    fn pod_round_trip_ca_tile_state(val in arb_ca_tile_state()) {
        prop_assert_eq!(size_of::<CaTileState>(), 48);
        let raw = bytes_of(&val);
        prop_assert_eq!(raw.len(), 48);
        let back: &CaTileState = from_bytes(raw);
        prop_assert_eq!(bytes_of(back), raw);
    }

    #[test]
    fn pod_round_trip_ca_chunk_peak(val in arb_ca_chunk_peak()) {
        prop_assert_eq!(size_of::<CaChunkPeak>(), 16);
        let raw = bytes_of(&val);
        prop_assert_eq!(raw.len(), 16);
        let back: &CaChunkPeak = from_bytes(raw);
        prop_assert_eq!(bytes_of(back), raw);
    }

    #[test]
    fn pod_round_trip_agent_body_flags(raw_flags in any::<u32>()) {
        prop_assert_eq!(size_of::<AgentBodyFlags>(), 4);
        let val = AgentBodyFlags(raw_flags);
        let raw = bytes_of(&val);
        prop_assert_eq!(raw.len(), 4);
        let back: &AgentBodyFlags = from_bytes(raw);
        prop_assert_eq!(back, &val);
    }

    #[test]
    fn pod_round_trip_gpu_hot_agent(val in arb_gpu_hot_agent()) {
        prop_assert_eq!(size_of::<GpuHotAgent>(), GPU_HOT_AGENT_SIZE);
        let raw = bytes_of(&val);
        prop_assert_eq!(raw.len(), GPU_HOT_AGENT_SIZE);
        let back: &GpuHotAgent = from_bytes(raw);
        prop_assert_eq!(bytes_of(back), raw);
    }
}
