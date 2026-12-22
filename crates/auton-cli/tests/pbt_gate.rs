//! Blind black-box property-based tests for `auton` CLI validation invariants.
//!
//! Encodes contract guarantees from `specs/auton-cli/SPEC.md` using `proptest`
//! and `std::process::Command` against `CARGO_BIN_EXE_auton`.

use proptest::prelude::*;
use std::process::{Command, Output};

fn run_auton(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_auton"))
        .args(args)
        .output()
        .expect("failed to execute auton binary")
}

fn invalid_grid_size() -> impl Strategy<Value = u32> {
    prop_oneof![
        0u32..32,
        32_769u32..=u32::MAX,
        (32u32..=32_768).prop_filter("must not be divisible by 32", |&s| s % 32 != 0),
    ]
}

fn unknown_backend() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9_-]{1,20}".prop_filter("must not match a valid BackendArg", |s| {
        !matches!(s.to_ascii_lowercase().as_str(), "auto" | "cpu" | "gpu")
    })
}

fn unknown_profile() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9_-]{1,20}".prop_filter("must not match a valid ProfileArg", |s| {
        !matches!(s.to_ascii_lowercase().as_str(), "research" | "persistent")
    })
}

fn malformed_seeds() -> impl Strategy<Value = String> {
    prop_oneof![
        // Inverted half-open range: start > end
        (1u64..1000, 0u64..999)
            .prop_filter("start must exceed end", |(a, b)| a > b)
            .prop_map(|(a, b)| format!("{a}..{b}")),
        // Inverted inclusive range: start > end
        (1u64..1000, 0u64..999)
            .prop_filter("start must exceed end", |(a, b)| a > b)
            .prop_map(|(a, b)| format!("{a}..={b}")),
        // Empty half-open range: start == end
        (0u64..1000).prop_map(|a| format!("{a}..{a}")),
        // Empty comma-separated entries
        (0u64..1000, 0u64..1000).prop_map(|(a, b)| format!("{a},,{b}")),
        Just(String::new()),
        // Non-numeric token
        "[a-zA-Z]{1,12}",
    ]
}

fn non_numeric_threads() -> impl Strategy<Value = String> {
    "[a-zA-Z_][a-zA-Z0-9_-]{0,12}"
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn prop_invalid_grid_size_exits_2(size in invalid_grid_size()) {
        let size_arg = format!("--size={size}");
        let output = run_auton(&["worldgen", &size_arg]);
        prop_assert_eq!(
            output.status.code(),
            Some(2),
            "expected exit code 2 for worldgen {}, got {:?}; stderr: {}",
            size_arg,
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn prop_unknown_backend_exits_2(backend in unknown_backend()) {
        let backend_arg = format!("--backend={backend}");
        let output = run_auton(&["sweep", &backend_arg]);
        prop_assert_eq!(
            output.status.code(),
            Some(2),
            "expected exit code 2 for sweep {}, got {:?}; stderr: {}",
            backend_arg,
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn prop_unknown_profile_exits_2(profile in unknown_profile()) {
        let profile_arg = format!("--profile={profile}");
        let output = run_auton(&["sweep", &profile_arg]);
        prop_assert_eq!(
            output.status.code(),
            Some(2),
            "expected exit code 2 for sweep {}, got {:?}; stderr: {}",
            profile_arg,
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn prop_malformed_seeds_exits_2(seeds in malformed_seeds()) {
        let seeds_arg = format!("--seeds={seeds}");
        let output = run_auton(&["batch", "--out-dir=target/pbt_unused_out", &seeds_arg]);
        prop_assert_eq!(
            output.status.code(),
            Some(2),
            "expected exit code 2 for batch {}, got {:?}; stderr: {}",
            seeds_arg,
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn prop_non_numeric_threads_exits_2(threads in non_numeric_threads()) {
        let threads_arg = format!("--threads={threads}");
        let output = run_auton(&[&threads_arg, "info"]);
        prop_assert_eq!(
            output.status.code(),
            Some(2),
            "expected exit code 2 for {} info, got {:?}; stderr: {}",
            threads_arg,
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
