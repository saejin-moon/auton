//! Blind property-based testing gate for `auton-sim` (Stage 1B).
//!
//! Written solely against `specs/auton-sim/SPEC.md` and the locked public facade
//! in `crates/auton-sim/src/lib.rs`.

use auton_core::{AgentMarker, GenId, ProfileConfig, Tick};
use auton_sim::{
    ArchiveError, ArchiveLimits, DynamicWorldKeyframe, ProvenanceRing, StepProfile, WorldSim,
    decode_keyframe_zst, encode_keyframe_zst,
};
use proptest::prelude::*;

fn small_world_config(seed: u64) -> ProfileConfig {
    ProfileConfig::research_default(seed, 64)
}

fn total_phase_ns(p: &StepProfile) -> u128 {
    u128::from(p.wheel_drain_ns)
        + u128::from(p.ca_physics_ns)
        + u128::from(p.phase1_agents_ns)
        + u128::from(p.phase1_barrier_ns)
        + u128::from(p.phase2_portals_ns)
        + u128::from(p.phase2_assemblies_ns)
        + u128::from(p.reschedule_ns)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(8))]

    /// Sequential stepping and forced-Rayon stepping must produce bit-exact
    /// identical canonical hashes (both full and config-excluded) across
    /// small random seeds, agent counts, and tick horizons.
    #[test]
    fn prop_worldsim_seq_vs_forced_rayon_hash_equivalence(
        seed in any::<u64>(),
        agents in 16usize..=32,
        ticks in 24usize..=72,
    ) {
        let cfg = small_world_config(seed);
        let mut seq_sim = WorldSim::new(cfg.clone(), agents)
            .expect("WorldSim::new (seq) should succeed for valid 64x64 config");
        let mut par_sim = WorldSim::new(cfg, agents)
            .expect("WorldSim::new (rayon) should succeed for valid 64x64 config");

        let mut seq_due: Vec<GenId<AgentMarker>> = Vec::new();
        let mut par_due: Vec<GenId<AgentMarker>> = Vec::new();

        for _ in 0..ticks {
            seq_sim
                .step_tick(false, &mut seq_due, None)
                .expect("sequential step_tick failed");
            par_sim
                .step_tick_forced_rayon(&mut par_due, None)
                .expect("forced-Rayon step_tick failed");
        }

        prop_assert_eq!(seq_sim.tick(), par_sim.tick());
        prop_assert_eq!(
            seq_sim.canonical_hash().expect("seq canonical_hash failed"),
            par_sim.canonical_hash().expect("par canonical_hash failed"),
        );
        prop_assert_eq!(
            seq_sim
                .canonical_state_hash_excluding_config()
                .expect("seq no-cfg hash failed"),
            par_sim
                .canonical_state_hash_excluding_config()
                .expect("par no-cfg hash failed"),
        );
    }

    /// `verify_all_finite()` must hold initially and after arbitrary short
    /// sequential or parallel tick runs.
    #[test]
    fn prop_worldsim_verify_all_finite_after_short_runs(
        seed in any::<u64>(),
        agents in 8usize..=32,
        ticks in 1usize..=48,
        parallel in any::<bool>(),
    ) {
        let cfg = small_world_config(seed);
        let mut sim = WorldSim::new(cfg, agents)
            .expect("WorldSim::new should succeed for valid 64x64 config");
        sim.verify_all_finite()
            .expect("initial world state must be strictly finite");

        let mut due: Vec<GenId<AgentMarker>> = Vec::new();
        for _ in 0..ticks {
            sim.step_tick(parallel, &mut due, None)
                .expect("step_tick failed");
        }

        prop_assert!(sim.verify_all_finite().is_ok());
    }

    /// `StepProfile` counters must be additive and monotonically non-decreasing
    /// across successive `step_tick_profiled` calls.
    #[test]
    fn prop_step_profile_additive_and_monotonic(
        seed in any::<u64>(),
        agents in 8usize..=24,
        first_ticks in 1usize..=16,
        second_ticks in 1usize..=16,
        parallel in any::<bool>(),
    ) {
        let cfg = small_world_config(seed);
        let mut sim = WorldSim::new(cfg, agents)
            .expect("WorldSim::new should succeed for valid 64x64 config");
        let mut due: Vec<GenId<AgentMarker>> = Vec::new();
        let mut prof = StepProfile::default();

        prop_assert_eq!(prof.ticks, 0);
        prop_assert_eq!(total_phase_ns(&prof), 0);

        for _ in 0..first_ticks {
            sim.step_tick_profiled(parallel, &mut due, None, &mut prof)
                .expect("step_tick_profiled (phase 1) failed");
        }
        let after_first = prof.clone();
        prop_assert_eq!(after_first.ticks, first_ticks as u64);

        for _ in 0..second_ticks {
            sim.step_tick_profiled(parallel, &mut due, None, &mut prof)
                .expect("step_tick_profiled (phase 2) failed");
        }

        prop_assert_eq!(prof.ticks, (first_ticks + second_ticks) as u64);
        prop_assert!(prof.wheel_drain_ns >= after_first.wheel_drain_ns);
        prop_assert!(prof.ca_physics_ns >= after_first.ca_physics_ns);
        prop_assert!(prof.phase1_agents_ns >= after_first.phase1_agents_ns);
        prop_assert!(prof.phase1_barrier_ns >= after_first.phase1_barrier_ns);
        prop_assert!(prof.phase2_portals_ns >= after_first.phase2_portals_ns);
        prop_assert!(prof.phase2_assemblies_ns >= after_first.phase2_assemblies_ns);
        prop_assert!(prof.reschedule_ns >= after_first.reschedule_ns);
        prop_assert!(prof.rayon_color_calls >= after_first.rayon_color_calls);
        prop_assert!(prof.seq_color_calls >= after_first.seq_color_calls);

        let first_total = total_phase_ns(&after_first);
        let second_delta = total_phase_ns(&prof)
            .checked_sub(first_total)
            .expect("total phase ns must not decrease");
        prop_assert_eq!(first_total + second_delta, total_phase_ns(&prof));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// `encode_keyframe_zst` / `decode_keyframe_zst` must roundtrip losslessly
    /// under default limits and reject payloads exceeding `ArchiveLimits`.
    #[test]
    fn prop_keyframe_zst_roundtrip_and_limit_rejection(
        seed in any::<u64>(),
        tick_val in 0u64..=100_000,
        grid_width in prop_oneof![Just(32u16), Just(64u16), Just(128u16)],
        grid_height in prop_oneof![Just(32u16), Just(64u16), Just(128u16)],
        payload in prop::collection::vec(any::<u8>(), 0..=4096),
        level in -1i32..=3,
    ) {
        let mut config = ProfileConfig::research_default(seed, u32::from(grid_width));
        config.grid_width = u32::from(grid_width);
        config.grid_height = u32::from(grid_height);

        let kf = DynamicWorldKeyframe {
            config: config.clone(),
            tick: Tick::new(tick_val),
            grid_width,
            grid_height,
            payload: payload.clone(),
        };

        let encoded = encode_keyframe_zst(&kf, level)
            .expect("encode_keyframe_zst should succeed for valid keyframe");

        let decoded = decode_keyframe_zst(&encoded, ArchiveLimits::default())
            .expect("decode_keyframe_zst should succeed under default limits");

        prop_assert_eq!(decoded.tick, kf.tick);
        prop_assert_eq!(decoded.grid_width, kf.grid_width);
        prop_assert_eq!(decoded.grid_height, kf.grid_height);
        prop_assert_eq!(decoded.payload, kf.payload);
        prop_assert_eq!(decoded.config.world_seed, config.world_seed);
        prop_assert_eq!(decoded.config.grid_width, config.grid_width);
        prop_assert_eq!(decoded.config.grid_height, config.grid_height);

        // Serialized keyframe is always larger than 4 bytes, so a 4-byte cap must reject.
        let too_small = ArchiveLimits {
            max_decompressed_bytes: 4,
        };
        let err = decode_keyframe_zst(&encoded, too_small)
            .expect_err("oversized payload must be rejected by ArchiveLimits");
        prop_assert!(
            matches!(err, ArchiveError::DecompressionLimitExceeded { limit_bytes: 4 }),
            "expected DecompressionLimitExceeded, got: {:?}",
            err
        );

        // Flipping a single byte inside the frame must fail integrity/framing checks.
        let mut corrupted = encoded;
        let idx = corrupted.len() / 2;
        corrupted[idx] ^= 0xFF;
        prop_assert!(decode_keyframe_zst(&corrupted, ArchiveLimits::default()).is_err());
    }

    /// `ProvenanceRing` must keep `ram_len() <= capacity` and assign strictly
    /// monotonic edge IDs over arbitrary record sequences.
    #[test]
    fn prop_provenance_ring_bounded_ram_and_monotonic_ids(
        cap in 1usize..=64,
        start_id in 0u64..=10_000,
        records in prop::collection::vec(
            (any::<u64>(), any::<u64>(), any::<u8>(), any::<u64>(), any::<u64>()),
            1..=200,
        ),
    ) {
        let mut ring = ProvenanceRing::with_start_id(cap, None, start_id);
        let mut prev_id: Option<u64> = None;

        for (tick_val, actor_id, verb, target_id, cause_edge_id) in &records {
            let id = ring
                .record(Tick::new(*tick_val), *actor_id, *verb, *target_id, *cause_edge_id)
                .expect("ProvenanceRing::record should succeed without overflow");

            prop_assert!(
                ring.ram_len() <= cap,
                "ram_len {} exceeded capacity {}",
                ring.ram_len(),
                cap
            );
            if let Some(prev) = prev_id {
                prop_assert!(
                    id > prev,
                    "edge IDs must strictly increase: prev={}, got={}",
                    prev,
                    id
                );
            } else {
                prop_assert!(
                    id >= start_id,
                    "first edge ID {} must be >= start_id {}",
                    id,
                    start_id
                );
            }
            prev_id = Some(id);
        }

        let drained = ring.drain_all();
        prop_assert_eq!(ring.ram_len(), 0);
        prop_assert!(drained.len() <= records.len());
        for pair in drained.windows(2) {
            prop_assert!(
                pair[0].0 < pair[1].0,
                "drained edge IDs must remain strictly ascending: {} vs {}",
                pair[0].0,
                pair[1].0
            );
        }
    }
}
