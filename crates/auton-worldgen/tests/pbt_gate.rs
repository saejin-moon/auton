//! Stage 1B Blind Property-Based Testing gate for `auton-worldgen`.
//!
//! Encodes public contract invariants from `specs/auton-worldgen/SPEC.md`
//! without reading implementation internals or legacy reference code.

use auton_ca::CHUNK_DIM;
use auton_worldgen::{
    estimate_transient_bytes, generate_world, stratum_to_matter_comp, Biome, ClimateConfig,
    Lithology, StratumMineral, WorldgenConfig, WorldgenError, WorldgenLimits, BIOME_COUNT,
    LITHOLOGY_COUNT, MAX_VALLEY_COUNT, MINERAL_COUNT, MIN_VALLEY_COUNT,
};
use proptest::prelude::*;

fn arb_climate_config() -> impl Strategy<Value = ClimateConfig> {
    let temp = prop_oneof![
        -100.0f32..=100.0f32,
        Just(0.0f32),
        Just(-0.0f32),
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
    ];
    let span = prop_oneof![
        -50.0f32..=100.0f32,
        Just(0.0f32),
        Just(-0.0f32),
        Just(-0.001f32),
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
    ];
    let tilt = prop_oneof![
        -10.0f32..=100.0f32,
        Just(0.0f32),
        Just(90.0f32),
        Just(-0.001f32),
        Just(90.001f32),
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
    ];
    (temp, span, any::<bool>(), tilt).prop_map(
        |(warm_edge_temp_c, lat_temp_span_c, wind_from_east, axial_tilt_deg)| ClimateConfig {
            warm_edge_temp_c,
            lat_temp_span_c,
            wind_from_east,
            axial_tilt_deg,
        },
    )
}

fn arb_any_f32() -> impl Strategy<Value = f32> {
    prop_oneof![
        -1e6f32..=1e6f32,
        1e-4f32..=1e6f32,
        Just(0.0f32),
        Just(-0.0f32),
        Just(f32::MIN_POSITIVE),
        Just(-f32::MIN_POSITIVE),
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
    ]
}

fn expected_climate_valid(c: &ClimateConfig) -> bool {
    c.warm_edge_temp_c.is_finite()
        && c.lat_temp_span_c.is_finite()
        && c.lat_temp_span_c >= 0.0
        && c.axial_tilt_deg.is_finite()
        && (0.0..=90.0).contains(&c.axial_tilt_deg)
}

fn expected_dims_valid(width: u16, height: u16) -> bool {
    width > 0
        && height > 0
        && (width as usize) % CHUNK_DIM == 0
        && (height as usize) % CHUNK_DIM == 0
}

fn arb_dim_candidate() -> impl Strategy<Value = u16> {
    let cd = CHUNK_DIM as u16;
    prop_oneof![
        Just(0u16),
        Just(1u16),
        Just(cd.saturating_sub(1)),
        Just(cd),
        Just(cd.saturating_mul(2)),
        Just(cd.saturating_mul(4)),
        Just(cd.saturating_mul(2).saturating_add(1)),
        0u16..=512u16,
    ]
}

fn arb_aligned_dim_up_to_32768() -> impl Strategy<Value = u16> {
    let cd = CHUNK_DIM as u16;
    let max_chunks = 32768u16 / cd;
    (1u16..=max_chunks).prop_map(move |c| c * cd)
}

proptest! {
    #[test]
    fn lithology_try_from_u8_accepts_iff_in_bounds(v in any::<u8>()) {
        let got = Lithology::try_from_u8(v);
        if (v as usize) < LITHOLOGY_COUNT {
            let lith = got.expect("expected Some for in-bounds Lithology id");
            prop_assert_eq!(lith as u8, v);
            let erod = lith.erodibility();
            prop_assert!(erod.is_finite() && erod > 0.0);
        } else {
            prop_assert_eq!(got, None);
        }
    }

    #[test]
    fn biome_try_from_u8_accepts_iff_in_bounds(v in any::<u8>()) {
        let got = Biome::try_from_u8(v);
        if (v as usize) < BIOME_COUNT {
            let biome = got.expect("expected Some for in-bounds Biome id");
            prop_assert_eq!(biome as u8, v);
        } else {
            prop_assert_eq!(got, None);
        }
    }

    #[test]
    fn stratum_mineral_try_from_u8_accepts_iff_in_bounds(v in any::<u8>()) {
        let got = StratumMineral::try_from_u8(v);
        if (v as usize) < MINERAL_COUNT {
            let mineral = got.expect("expected Some for in-bounds StratumMineral id");
            prop_assert_eq!(mineral as u8, v);
        } else {
            prop_assert_eq!(got, None);
        }
    }

    #[test]
    fn stratum_to_matter_comp_rejects_invalid_grams_and_accepts_positive_finite(
        mineral_id in 0u8..(MINERAL_COUNT as u8),
        grams in arb_any_f32(),
    ) {
        let mineral = StratumMineral::try_from_u8(mineral_id).expect("valid mineral id");
        let res = stratum_to_matter_comp(mineral, grams);
        let method_res = mineral.to_matter_comp(grams);

        if grams.is_finite() && grams > 0.0 {
            let comp = res.expect("expected Ok for finite positive grams");
            let method_comp = method_res.expect("method should agree on valid grams");
            prop_assert_eq!(comp.total_grams().to_bits(), method_comp.total_grams().to_bits());
        } else {
            prop_assert!(
                matches!(res, Err(WorldgenError::InvalidGrams { .. })),
                "expected InvalidGrams for grams={grams:?}, got {res:?}"
            );
            prop_assert!(
                matches!(method_res, Err(WorldgenError::InvalidGrams { .. })),
                "expected method InvalidGrams for grams={grams:?}, got {method_res:?}"
            );
        }
    }

    #[test]
    fn stratum_to_matter_comp_conserves_mass(
        mineral_id in 0u8..(MINERAL_COUNT as u8),
        grams in 1e-4f32..=1e6f32,
    ) {
        let mineral = StratumMineral::try_from_u8(mineral_id).expect("valid mineral id");
        let comp = stratum_to_matter_comp(mineral, grams)
            .expect("valid positive finite grams should succeed");
        let total = comp.total_grams();
        prop_assert!(total.is_finite(), "total_grams must be finite, got {total}");
        let tol = 1e-2 * (grams / 1000.0).max(1.0);
        prop_assert!(
            (total - grams).abs() < tol,
            "mass drift for {:?} at {}g: total={} tol={}",
            mineral,
            grams,
            total,
            tol
        );
    }

    #[test]
    fn climate_config_validate_matches_contract(climate in arb_climate_config()) {
        let res = climate.validate();
        if expected_climate_valid(&climate) {
            prop_assert_eq!(res, Ok(()));
        } else {
            prop_assert!(
                matches!(res, Err(WorldgenError::InvalidClimateParameter { .. })),
                "expected InvalidClimateParameter for {:?}, got {:?}",
                climate,
                res
            );
        }
    }

    #[test]
    fn worldgen_config_validate_matches_contract(
        width in arb_dim_candidate(),
        height in arb_dim_candidate(),
        seed in any::<u64>(),
        valley_count in 0u8..=12u8,
        seal_passes in any::<bool>(),
        climate in arb_climate_config(),
    ) {
        let cfg = WorldgenConfig {
            width,
            height,
            seed,
            valley_count,
            seal_passes,
            climate,
        };
        let dims_ok = expected_dims_valid(width, height);
        let valley_ok = (MIN_VALLEY_COUNT..=MAX_VALLEY_COUNT).contains(&valley_count);
        let climate_ok = expected_climate_valid(&climate);

        let res = cfg.validate();
        if dims_ok && valley_ok && climate_ok {
            prop_assert_eq!(res, Ok(()));
        } else {
            prop_assert!(
                matches!(
                    res,
                    Err(WorldgenError::InvalidDimensions { .. }
                        | WorldgenError::InvalidValleyCount { .. }
                        | WorldgenError::InvalidClimateParameter { .. })
                ),
                "expected validation error for {:?}, got {:?}",
                cfg,
                res
            );
        }
    }

    #[test]
    fn estimate_transient_bytes_monotonic_and_no_u64_overflow(
        w1 in arb_aligned_dim_up_to_32768(),
        w2 in arb_aligned_dim_up_to_32768(),
        h1 in arb_aligned_dim_up_to_32768(),
        h2 in arb_aligned_dim_up_to_32768(),
    ) {
        let (w_lo, w_hi) = if w1 <= w2 { (w1, w2) } else { (w2, w1) };
        let (h_lo, h_hi) = if h1 <= h2 { (h1, h2) } else { (h2, h1) };

        let b_lo_lo = estimate_transient_bytes(w_lo, h_lo);
        let b_hi_lo = estimate_transient_bytes(w_hi, h_lo);
        let b_lo_hi = estimate_transient_bytes(w_lo, h_hi);
        let b_hi_hi = estimate_transient_bytes(w_hi, h_hi);

        prop_assert!(b_lo_lo > 0);
        prop_assert!(b_lo_lo <= b_hi_lo, "not monotonic in width: ({w_lo},{h_lo})={b_lo_lo} > ({w_hi},{h_lo})={b_hi_lo}");
        prop_assert!(b_lo_lo <= b_lo_hi, "not monotonic in height: ({w_lo},{h_lo})={b_lo_lo} > ({w_lo},{h_hi})={b_lo_hi}");
        prop_assert!(b_hi_lo <= b_hi_hi);
        prop_assert!(b_lo_hi <= b_hi_hi);
        prop_assert!(b_hi_hi < u64::MAX);
    }

    #[test]
    fn validate_with_limits_rejects_below_estimate(
        width in prop_oneof![Just(32u16), Just(64u16)],
        height in prop_oneof![Just(32u16), Just(64u16)],
        seed in any::<u64>(),
    ) {
        let cfg = WorldgenConfig {
            width,
            height,
            seed,
            valley_count: 4,
            seal_passes: false,
            climate: ClimateConfig::default(),
        };
        let est = estimate_transient_bytes(width, height);
        prop_assert!(est > 0);
        let tight = WorldgenLimits {
            max_transient_bytes: est.saturating_sub(1),
        };
        let res = cfg.validate_with_limits(&tight);
        prop_assert!(
            matches!(res, Err(WorldgenError::MemoryBudgetExceeded { .. })),
            "expected MemoryBudgetExceeded for est={est} limit={}, got {res:?}",
            tight.max_transient_bytes
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(8))]

    #[test]
    fn generate_world_deterministic_and_valid_summary(
        seed in any::<u64>(),
        size in prop_oneof![Just(32u16), Just(64u16)],
        valley_count in MIN_VALLEY_COUNT..=MAX_VALLEY_COUNT,
        seal_passes in any::<bool>(),
        wind_from_east in any::<bool>(),
    ) {
        let cfg = WorldgenConfig {
            width: size,
            height: size,
            seed,
            valley_count,
            seal_passes,
            climate: ClimateConfig {
                wind_from_east,
                ..ClimateConfig::default()
            },
        };

        let (_grid_a, summary_a) = generate_world(&cfg).expect("valid config should generate world");
        let (_grid_b, summary_b) = generate_world(&cfg).expect("repeat generation should succeed");

        prop_assert_eq!(&summary_a, &summary_b, "worldgen must be deterministic for seed={}", seed);
        prop_assert_eq!(summary_a.width, size);
        prop_assert_eq!(summary_a.height, size);
        prop_assert!(summary_a.min_elevation_m.is_finite());
        prop_assert!(summary_a.max_elevation_m.is_finite());
        prop_assert!(summary_a.min_elevation_m <= summary_a.max_elevation_m);
        prop_assert!(summary_a.max_river_discharge.is_finite());
        prop_assert!(summary_a.max_river_discharge >= 0.0);

        let total_tiles = (size as usize) * (size as usize);
        let max_chunks = (size as usize / CHUNK_DIM) * (size as usize / CHUNK_DIM);
        prop_assert!(summary_a.vegetated_land_tiles <= total_tiles);
        prop_assert!(summary_a.mineral_deposit_tiles <= total_tiles);
        prop_assert!(summary_a.distinct_mineral_types <= MINERAL_COUNT);
        prop_assert!(summary_a.distinct_biomes <= BIOME_COUNT);
        prop_assert!(summary_a.distinct_basins_with_ores <= valley_count as usize);
        prop_assert!(summary_a.chunk_count <= max_chunks);
    }
}

#[test]
fn lithology_erodibility_matches_spec() {
    assert_eq!(Lithology::Granite.erodibility(), 0.55);
    assert_eq!(Lithology::Basalt.erodibility(), 0.65);
    assert_eq!(Lithology::Metamorphic.erodibility(), 0.72);
    assert_eq!(Lithology::Limestone.erodibility(), 0.90);
    assert_eq!(Lithology::Sandstone.erodibility(), 1.05);
    assert_eq!(Lithology::Shale.erodibility(), 1.25);
}

#[test]
fn estimate_transient_bytes_32768_max_does_not_overflow() {
    let b = estimate_transient_bytes(32768, 32768);
    assert!(b > 0);
    assert!(b < u64::MAX);
    assert!(b >= estimate_transient_bytes(16384, 32768));
    assert!(b >= estimate_transient_bytes(32768, 16384));
}
