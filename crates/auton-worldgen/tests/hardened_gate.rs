//! Stage 3B Blind Test-Hardener gate for `auton-worldgen`.
//!
//! Mutant mapping:
//! - **M10** (`estimate_transient_bytes`, `PER_CELL_BYTES: 27 -> 26`):
//!   KILLED by `m10_estimate_transient_bytes_exact_formula` and
//!   `m10_validate_with_limits_enforces_exact_27_byte_floor`.
//! - **M13** (`priority_flood_fill`, `if nz <= cur_e` -> `if nz < cur_e`):
//!   `priority_flood_fill` is private. The public API tests below verify
//!   drainage monotonicity, zero interior sinks, river discharge properties,
//!   and flat-plateau neighbor invariants across generated `64x64` and
//!   `128x128` worlds. Note: on continuous fBM-derived terrain with random
//!   uplift, exact `nz == cur_e` flat plateaus between adjacent interior cells
//!   may rarely or never occur, in which case `<=` vs `<` can be observationally
//!   equivalent on those seeds unless a sink-fill raises two cells to the exact
//!   same elevation.
//! - **M14** (`classify_biome`, `if elev_m <= 0.0` -> `if elev_m < 0.0`):
//!   EQUIVALENT / UNREACHABLE via the public API. `classify_biome` is private,
//!   and generated tile elevations stay strictly `>= 0.5` m (land) or
//!   `<= -0.5` m (ocean), so `elev_m == 0.0` is never produced. The test
//!   `m14_generated_tiles_avoid_zero_elevation_boundary` records this invariant
//!   on generated worlds.

use auton_worldgen::{
    Biome, WorldgenConfig, WorldgenError, WorldgenLimits, estimate_transient_bytes, generate_world,
};

const EXPECTED_PER_CELL_BYTES: u64 = 27;

#[test]
fn m10_estimate_transient_bytes_exact_formula() {
    assert_eq!(estimate_transient_bytes(0, 0), 0);
    assert_eq!(estimate_transient_bytes(0, 64), 0);
    assert_eq!(estimate_transient_bytes(64, 0), 0);

    // Non-multiple-of-8 cell counts pin the bitset `n.div_ceil(8)` term.
    assert_eq!(estimate_transient_bytes(1, 1), EXPECTED_PER_CELL_BYTES + 1);
    assert_eq!(
        estimate_transient_bytes(3, 3),
        9 * EXPECTED_PER_CELL_BYTES + 2
    );

    let cases: &[(u16, u16)] = &[
        (64, 64),
        (128, 128),
        (256, 256),
        (1024, 1024),
        (32768, 32768),
        (u16::MAX, u16::MAX),
    ];

    for &(w, h) in cases {
        let n = (w as u64) * (h as u64);
        let expected = n * EXPECTED_PER_CELL_BYTES + n.div_ceil(8);
        let actual = estimate_transient_bytes(w, h);
        assert!(
            actual >= expected,
            "estimate_transient_bytes({w}, {h}) = {actual} < lower bound {expected}"
        );
        assert_eq!(
            actual, expected,
            "estimate_transient_bytes({w}, {h}) must equal 27*n + ceil(n/8)"
        );
    }
}

#[test]
fn m10_validate_with_limits_enforces_exact_27_byte_floor() {
    for &(w, h) in &[(64u16, 64u16), (256u16, 256u16), (32768u16, 32768u16)] {
        let n = (w as u64) * (h as u64);
        let exact = n * EXPECTED_PER_CELL_BYTES + n.div_ceil(8);

        let cfg = WorldgenConfig {
            width: w,
            height: h,
            ..WorldgenConfig::default()
        };

        let exact_limits = WorldgenLimits {
            max_transient_bytes: exact,
        };
        assert!(
            cfg.validate_with_limits(&exact_limits).is_ok(),
            "limit == exact estimate ({exact}) should pass for {w}x{h}"
        );

        let under_limits = WorldgenLimits {
            max_transient_bytes: exact - 1,
        };
        assert_eq!(
            cfg.validate_with_limits(&under_limits),
            Err(WorldgenError::MemoryBudgetExceeded {
                estimated_bytes: exact,
                limit_bytes: exact - 1,
            }),
            "limit == exact - 1 should fail with MemoryBudgetExceeded for {w}x{h}"
        );
    }
}

fn count_interior_sinks_and_flats(grid: &auton_ca::DirtySparseGrid) -> (usize, usize) {
    let w = grid.width as usize;
    let h = grid.height as usize;
    let mut strict_sinks = 0usize;
    let mut flat_no_lower = 0usize;

    for y in 1..(h - 1) {
        for x in 1..(w - 1) {
            let e = grid.base.get(x, y).elevation_m();
            if e <= 0.0 {
                continue;
            }
            let mut has_lower = false;
            let mut has_equal = false;
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = (x as isize + dx) as usize;
                    let ny = (y as isize + dy) as usize;
                    let ne = grid.base.get(nx, ny).elevation_m();
                    if ne < e {
                        has_lower = true;
                    } else if ne == e {
                        has_equal = true;
                    }
                }
            }
            if !has_lower {
                if has_equal {
                    flat_no_lower += 1;
                } else {
                    strict_sinks += 1;
                }
            }
        }
    }
    (strict_sinks, flat_no_lower)
}

#[test]
fn m13_drainage_monotonicity_and_discharge_on_generated_worlds() {
    let configs = [
        WorldgenConfig {
            width: 64,
            height: 64,
            seed: 42,
            seal_passes: false,
            ..WorldgenConfig::default()
        },
        WorldgenConfig {
            width: 64,
            height: 64,
            seed: 7,
            seal_passes: true,
            ..WorldgenConfig::default()
        },
        WorldgenConfig {
            width: 128,
            height: 128,
            seed: 42,
            seal_passes: false,
            ..WorldgenConfig::default()
        },
        WorldgenConfig {
            width: 128,
            height: 128,
            seed: 1337,
            seal_passes: true,
            ..WorldgenConfig::default()
        },
    ];

    for cfg in configs {
        let (grid, summary) = generate_world(&cfg).expect("worldgen should succeed");
        assert_eq!(summary.width, cfg.width);
        assert_eq!(summary.height, cfg.height);
        assert!(summary.max_river_discharge.is_finite() && summary.max_river_discharge > 0.0);
        assert!(summary.vegetated_land_tiles > 0);

        let (strict_sinks, flat_no_lower) = count_interior_sinks_and_flats(&grid);
        assert_eq!(
            strict_sinks, 0,
            "seed {} ({}x{}, seal={}) produced {strict_sinks} strict interior sinks",
            cfg.seed, cfg.width, cfg.height, cfg.seal_passes
        );
        assert_eq!(
            flat_no_lower, 0,
            "seed {} ({}x{}, seal={}) produced {flat_no_lower} flat-plateau interior tiles with no strictly lower neighbor",
            cfg.seed, cfg.width, cfg.height, cfg.seal_passes
        );

        // Verify all generated river discharges are finite and non-negative,
        // and that the grid peak matches the summary peak.
        let mut max_q = 0.0f32;
        for y in 0..cfg.height as usize {
            for x in 0..cfg.width as usize {
                let q = grid.base.get(x, y).river_discharge();
                assert!(q.is_finite() && q >= 0.0, "invalid discharge {q} at ({x},{y})");
                if q > max_q {
                    max_q = q;
                }
            }
        }
        assert!(
            max_q > 0.0 && (summary.max_river_discharge - max_q).abs() <= 1.0,
            "summary max discharge {} drifted from packed grid max {max_q}",
            summary.max_river_discharge
        );
    }
}

#[test]
fn m14_generated_tiles_avoid_zero_elevation_boundary() {
    // M14 (`classify_biome`: `if elev_m <= 0.0` -> `if elev_m < 0.0`) is inside
    // a private helper. Publicly generated tiles strictly avoid the (-0.5, 0.5)
    // band around 0.0 m, making `<= 0.0` vs `< 0.0` unreachable/equivalent via
    // the public API.
    let cfg = WorldgenConfig {
        width: 128,
        height: 128,
        seed: 42,
        ..WorldgenConfig::default()
    };
    let (grid, _summary) = generate_world(&cfg).expect("worldgen should succeed");
    for y in 0..cfg.height as usize {
        for x in 0..cfg.width as usize {
            let tile = grid.base.get(x, y);
            let e = tile.elevation_m();
            assert!(e.is_finite(), "non-finite elevation at ({x},{y})");
            assert!(
                e <= -0.5 || e >= 0.5,
                "elevation {e} at ({x},{y}) fell inside the (-0.5, 0.5) gap"
            );
            let is_ocean = tile.biome_id() == Biome::PelagicOcean as u8;
            assert_eq!(is_ocean, e < 0.0, "ocean biome mismatch at ({x},{y}) elev={e}");
        }
    }
}
