//! Stage 1A Black-Box EBT Gate tests for `auton-worldgen`.
//!
//! Covers the locked public contract in `specs/auton-worldgen/SPEC.md` and
//! `crates/auton-worldgen/src/lib.rs` without assuming internal implementation details.

use auton_ca::CHUNK_DIM;
use auton_worldgen::{
    estimate_transient_bytes, generate_world, generate_world_with_limits, stratum_to_matter_comp,
    Biome, ClimateConfig, Lithology, StratumMineral, WorldgenConfig, WorldgenError, WorldgenLimits,
    BIOME_COUNT, DEFAULT_MAX_TRANSIENT_BYTES, LITHOLOGY_COUNT, MAX_VALLEY_COUNT, MINERAL_COUNT,
    MIN_VALLEY_COUNT, STRATA_LAYER_COUNT,
};

fn small_valid_config() -> WorldgenConfig {
    let dim = (CHUNK_DIM.max(1) * 4) as u16;
    WorldgenConfig {
        width: dim,
        height: dim,
        seed: 42,
        valley_count: 4,
        seal_passes: false,
        climate: ClimateConfig::default(),
    }
}

fn config_128(seed: u64, seal_passes: bool) -> WorldgenConfig {
    WorldgenConfig {
        width: 128,
        height: 128,
        seed,
        valley_count: 4,
        seal_passes,
        climate: ClimateConfig::default(),
    }
}

#[test]
fn domain_constants_match_spec() {
    assert_eq!(LITHOLOGY_COUNT, 6);
    assert_eq!(BIOME_COUNT, 8);
    assert_eq!(MINERAL_COUNT, 24);
    assert_eq!(STRATA_LAYER_COUNT, 8);
    assert_eq!(MIN_VALLEY_COUNT, 2);
    assert_eq!(MAX_VALLEY_COUNT, 6);
    assert_eq!(DEFAULT_MAX_TRANSIENT_BYTES, 4 * 1024 * 1024 * 1024);
}

#[test]
fn lithology_try_from_u8_and_erodibility() {
    let expected = [
        (0u8, Lithology::Granite, 0.55f32),
        (1, Lithology::Basalt, 0.65),
        (2, Lithology::Metamorphic, 0.72),
        (3, Lithology::Limestone, 0.90),
        (4, Lithology::Sandstone, 1.05),
        (5, Lithology::Shale, 1.25),
    ];

    for (id, variant, erod) in expected {
        let parsed = Lithology::try_from_u8(id);
        assert_eq!(parsed, Some(variant), "id {id}");
        assert_eq!(variant as u8, id);
        assert!((variant.erodibility() - erod).abs() < 1e-6, "id {id}");
    }

    for id in (LITHOLOGY_COUNT as u8)..=u8::MAX {
        assert_eq!(Lithology::try_from_u8(id), None, "out-of-range id {id}");
    }
}

#[test]
fn biome_try_from_u8_strict_bounds() {
    let expected = [
        (0u8, Biome::PelagicOcean),
        (1, Biome::WetlandBasin),
        (2, Biome::MesicGrassland),
        (3, Biome::DenseCanopy),
        (4, Biome::AridBarrens),
        (5, Biome::BorealTaiga),
        (6, Biome::Montane),
        (7, Biome::AlpineTundra),
    ];

    for (id, variant) in expected {
        assert_eq!(Biome::try_from_u8(id), Some(variant), "id {id}");
        assert_eq!(variant as u8, id);
    }

    for id in (BIOME_COUNT as u8)..=u8::MAX {
        assert_eq!(Biome::try_from_u8(id), None, "out-of-range id {id}");
    }
}

#[test]
fn stratum_mineral_try_from_u8_strict_bounds() {
    let expected = [
        (0u8, StratumMineral::SoilAlluvium),
        (1, StratumMineral::Clay),
        (2, StratumMineral::Flint),
        (3, StratumMineral::Limestone),
        (4, StratumMineral::Salt),
        (5, StratumMineral::Coal),
        (6, StratumMineral::BogIron),
        (7, StratumMineral::Malachite),
        (8, StratumMineral::Cassiterite),
        (9, StratumMineral::LeadSilver),
        (10, StratumMineral::PlacerCopperGold),
        (11, StratumMineral::Bedrock),
        (12, StratumMineral::Bauxite),
        (13, StratumMineral::BitumenOil),
        (14, StratumMineral::SulfurSulfide),
        (15, StratumMineral::Magnetite),
        (16, StratumMineral::ZincSphalerite),
        (17, StratumMineral::QuartzSilica),
        (18, StratumMineral::NitrateEvaporite),
        (19, StratumMineral::DolomiteMg),
        (20, StratumMineral::PhosphoriteP),
        (21, StratumMineral::IlmeniteTi),
        (22, StratumMineral::CobaltiteCo),
        (23, StratumMineral::SpodumeneLi),
    ];

    for (id, variant) in expected {
        assert_eq!(StratumMineral::try_from_u8(id), Some(variant), "id {id}");
        assert_eq!(variant as u8, id);
    }

    for id in (MINERAL_COUNT as u8)..=u8::MAX {
        assert_eq!(
            StratumMineral::try_from_u8(id),
            None,
            "out-of-range id {id}"
        );
    }
}

#[test]
fn stratum_to_matter_comp_rejects_invalid_grams() {
    let bad_masses = [
        0.0f32,
        -0.0,
        -1e-6,
        -100.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ];

    for id in 0..(MINERAL_COUNT as u8) {
        let mineral = StratumMineral::try_from_u8(id).expect("valid mineral id");
        for grams in bad_masses {
            let err = stratum_to_matter_comp(mineral, grams)
                .expect_err("invalid grams must be rejected");
            assert!(
                matches!(err, WorldgenError::InvalidGrams { .. }),
                "mineral {mineral:?}, grams {grams:?}, got {err:?}"
            );
            let method_err = mineral
                .to_matter_comp(grams)
                .expect_err("method must also reject invalid grams");
            assert!(
                matches!(method_err, WorldgenError::InvalidGrams { .. }),
                "mineral {mineral:?}, grams {grams:?}, got {method_err:?}"
            );
        }
    }
}

#[test]
fn stratum_to_matter_comp_accepts_fractional_and_conserves_mass() {
    let valid_masses = [0.1f32, 0.5, 1.0, 250.0, 1000.0];

    for id in 0..(MINERAL_COUNT as u8) {
        let mineral = StratumMineral::try_from_u8(id).expect("valid mineral id");
        for grams in valid_masses {
            let comp = stratum_to_matter_comp(mineral, grams)
                .expect("positive finite grams must succeed");
            let method_comp = mineral
                .to_matter_comp(grams)
                .expect("method must accept positive finite grams");
            assert_eq!(comp, method_comp, "mineral {mineral:?}, grams {grams}");

            let total = comp.total_grams();
            let tol = 1e-2 * (grams / 1000.0).max(1.0);
            assert!(
                total.is_finite() && (total - grams).abs() < tol,
                "mineral {mineral:?}, requested {grams}, got {total} (tol {tol})"
            );
        }
    }
}

#[test]
fn climate_config_validate_checks_finiteness_and_domain() {
    assert!(ClimateConfig::default().validate().is_ok());

    let boundary_ok = ClimateConfig {
        warm_edge_temp_c: 0.0,
        lat_temp_span_c: 0.0,
        wind_from_east: true,
        axial_tilt_deg: 0.0,
    };
    assert!(boundary_ok.validate().is_ok());

    let tilt_90 = ClimateConfig {
        axial_tilt_deg: 90.0,
        ..ClimateConfig::default()
    };
    assert!(tilt_90.validate().is_ok());

    let invalid_cases = [
        ClimateConfig {
            warm_edge_temp_c: f32::NAN,
            ..ClimateConfig::default()
        },
        ClimateConfig {
            warm_edge_temp_c: f32::INFINITY,
            ..ClimateConfig::default()
        },
        ClimateConfig {
            warm_edge_temp_c: f32::NEG_INFINITY,
            ..ClimateConfig::default()
        },
        ClimateConfig {
            lat_temp_span_c: -0.01,
            ..ClimateConfig::default()
        },
        ClimateConfig {
            lat_temp_span_c: f32::NAN,
            ..ClimateConfig::default()
        },
        ClimateConfig {
            lat_temp_span_c: f32::INFINITY,
            ..ClimateConfig::default()
        },
        ClimateConfig {
            axial_tilt_deg: -0.1,
            ..ClimateConfig::default()
        },
        ClimateConfig {
            axial_tilt_deg: 90.1,
            ..ClimateConfig::default()
        },
        ClimateConfig {
            axial_tilt_deg: f32::NAN,
            ..ClimateConfig::default()
        },
        ClimateConfig {
            axial_tilt_deg: f32::INFINITY,
            ..ClimateConfig::default()
        },
    ];

    for cfg in invalid_cases {
        let err = cfg.validate().expect_err("invalid climate must fail");
        assert!(
            matches!(err, WorldgenError::InvalidClimateParameter { .. }),
            "cfg {cfg:?}, got {err:?}"
        );
    }
}

#[test]
fn worldgen_config_validate_rejects_bad_dimensions_valley_count_and_climate() {
    assert!(WorldgenConfig::default().validate().is_ok());

    let valid = small_valid_config();
    assert!(valid.validate().is_ok());

    let unaligned = (CHUNK_DIM + 1) as u16;
    let bad_dims = [
        (0u16, valid.height),
        (valid.width, 0),
        (0, 0),
        (unaligned, valid.height),
        (valid.width, unaligned),
        (unaligned, unaligned),
    ];
    for (width, height) in bad_dims {
        let cfg = WorldgenConfig {
            width,
            height,
            ..valid
        };
        let err = cfg.validate().expect_err("bad dimensions must fail");
        assert!(
            matches!(err, WorldgenError::InvalidDimensions { .. }),
            "dims ({width}, {height}), got {err:?}"
        );
    }

    for count in [0u8, 1, 7, 255] {
        let cfg = WorldgenConfig {
            valley_count: count,
            ..valid
        };
        let err = cfg.validate().expect_err("bad valley count must fail");
        assert!(
            matches!(err, WorldgenError::InvalidValleyCount { .. }),
            "valley_count {count}, got {err:?}"
        );
    }

    for count in MIN_VALLEY_COUNT..=MAX_VALLEY_COUNT {
        let cfg = WorldgenConfig {
            valley_count: count,
            ..valid
        };
        assert!(cfg.validate().is_ok(), "valley_count {count} must pass");
    }

    let bad_climate = WorldgenConfig {
        climate: ClimateConfig {
            warm_edge_temp_c: f32::NAN,
            ..ClimateConfig::default()
        },
        ..valid
    };
    let err = bad_climate
        .validate()
        .expect_err("bad climate must fail config validation");
    assert!(matches!(
        err,
        WorldgenError::InvalidClimateParameter { .. }
    ));
}

#[test]
fn estimate_transient_bytes_is_monotonic_and_flags_32k_budget() {
    let b64 = estimate_transient_bytes(64, 64);
    let b128 = estimate_transient_bytes(128, 128);
    let b128x256 = estimate_transient_bytes(128, 256);
    let b256 = estimate_transient_bytes(256, 256);
    let b512 = estimate_transient_bytes(512, 512);
    let b32k = estimate_transient_bytes(32768, 32768);

    assert!(b64 > 0);
    assert!(b64 < b128);
    assert!(b128 < b128x256);
    assert!(b128x256 < b256);
    assert!(b256 < b512);
    assert!(b512 < b32k);
    assert!(
        b32k > DEFAULT_MAX_TRANSIENT_BYTES,
        "32768x32768 estimate ({b32k}) must exceed default 4 GiB limit ({DEFAULT_MAX_TRANSIENT_BYTES})"
    );
}

#[test]
fn validate_with_limits_enforces_memory_budget() {
    let cfg = small_valid_config();
    let est = estimate_transient_bytes(cfg.width, cfg.height);
    assert!(est > 0);

    let tight = WorldgenLimits {
        max_transient_bytes: est - 1,
    };
    let err = cfg
        .validate_with_limits(&tight)
        .expect_err("tight budget must fail");
    assert!(matches!(
        err,
        WorldgenError::MemoryBudgetExceeded {
            estimated_bytes,
            limit_bytes
        } if estimated_bytes == est && limit_bytes == est - 1
    ));

    let exact = WorldgenLimits {
        max_transient_bytes: est,
    };
    assert!(cfg.validate_with_limits(&exact).is_ok());

    let huge = WorldgenConfig {
        width: 32768,
        height: 32768,
        ..cfg
    };
    let huge_err = huge
        .validate_with_limits(&WorldgenLimits::default())
        .expect_err("32768x32768 must exceed default 4 GiB limit");
    assert!(matches!(
        huge_err,
        WorldgenError::MemoryBudgetExceeded { .. }
    ));
}

#[test]
fn generate_world_is_deterministic_with_valid_summary_and_chunks() {
    let cfg = config_128(42, false);
    let (grid_a, summary_a) = generate_world(&cfg).expect("first worldgen run");
    let (grid_b, summary_b) = generate_world(&cfg).expect("second worldgen run");

    assert_eq!(summary_a, summary_b);
    assert_eq!(grid_a.base, grid_b.base);

    let expected_chunks = (cfg.width as usize / CHUNK_DIM) * (cfg.height as usize / CHUNK_DIM);
    assert_eq!(summary_a.width, cfg.width);
    assert_eq!(summary_a.height, cfg.height);
    assert_eq!(summary_a.chunk_count, expected_chunks);
    assert_eq!(grid_a.base.chunks.len(), expected_chunks);

    assert!(summary_a.min_elevation_m.is_finite());
    assert!(summary_a.max_elevation_m.is_finite());
    assert!(summary_a.max_river_discharge.is_finite());
    assert!(summary_a.min_elevation_m <= summary_a.max_elevation_m);
    assert!(summary_a.max_river_discharge >= 0.0);

    // Quantitative floor invariants from SPEC.md for 128x128, seed = 42.
    assert!(summary_a.max_river_discharge > 200.0);
    assert!(summary_a.vegetated_land_tiles > 1200);
    assert!(summary_a.mineral_deposit_tiles > 200);
    assert!(summary_a.distinct_mineral_types >= 14);
    assert!(summary_a.distinct_biomes >= 5);
    assert!(summary_a.distinct_basins_with_ores >= 3);
}

#[test]
fn generate_world_seal_passes_raises_max_elevation() {
    let open = config_128(42, false);
    let sealed = config_128(42, true);

    let (_, sum_open) = generate_world(&open).expect("open passes worldgen");
    let (_, sum_sealed) = generate_world(&sealed).expect("sealed passes worldgen");

    assert!(sum_open.max_elevation_m.is_finite());
    assert!(sum_sealed.max_elevation_m.is_finite());
    assert!(
        sum_sealed.max_elevation_m > sum_open.max_elevation_m,
        "sealed ({}) must exceed open ({})",
        sum_sealed.max_elevation_m,
        sum_open.max_elevation_m
    );
}

#[test]
fn generate_world_with_limits_enforces_budget_and_validation() {
    let cfg = small_valid_config();
    let tiny = WorldgenLimits {
        max_transient_bytes: 1,
    };
    let err = generate_world_with_limits(&cfg, &tiny)
        .expect_err("tiny memory limit must abort before generation");
    assert!(matches!(err, WorldgenError::MemoryBudgetExceeded { .. }));

    let huge = WorldgenConfig {
        width: 32768,
        height: 32768,
        ..cfg
    };
    let huge_err = generate_world_with_limits(&huge, &WorldgenLimits::default())
        .expect_err("32768x32768 must be rejected by default budget");
    assert!(matches!(
        huge_err,
        WorldgenError::MemoryBudgetExceeded { .. }
    ));

    let bad_dims = WorldgenConfig {
        width: 0,
        ..cfg
    };
    let dim_err = generate_world(&bad_dims).expect_err("zero width must fail");
    assert!(matches!(dim_err, WorldgenError::InvalidDimensions { .. }));
}
