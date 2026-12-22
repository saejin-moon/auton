//! Stage 3B Blind Test-Hardener gate for `auton-cli`.
//!
//! Black-box tests targeting surviving mutants from Stage 3A against the
//! public `auton` CLI binary (`env!("CARGO_BIN_EXE_auton")`).
//!
//! # Mutant Coverage Mapping
//!
//! - **M05_seedlist_comma_cap** (`SeedList::parse`): killed by
//!   [`batch_rejects_1025_distinct_comma_separated_seeds`]. Passes exactly 1025
//!   distinct comma-separated seeds (`0..=1024`) to `batch --seeds` and asserts
//!   exit code `2` with the max-count diagnostic on stderr. Under the mutant
//!   (`>=` -> `>`), the 1025th seed is accepted instead of rejected.
//! - **M10_format_hash_prefix_len** (`format_hash_prefix`): killed by
//!   [`sweep_prints_exact_12_char_hex_hash_prefix`]. Runs a fast
//!   `sweep --size 32 --agents 4 --years 0` and asserts that the `hash=` token
//!   on the `EvoMind/Culture:` summary line is strictly 12 lowercase ASCII hex
//!   characters (not truncated to 11 or extended).
//! - **M09_ensure_gpu_requested** (`ensure_gpu_if_requested`): **not killable
//!   black-box on this host** (hardware-dependent / equivalent on GPU hosts).
//!   This host provides GPU hardware (RTX 3000 Ada), so `--backend gpu`
//!   legitimately succeeds when invoked.
//! - **M12_batch_tmp_cleanup** (`write_batch_summary_parquet`): **not reachable
//!   via black-box CLI**. This is an internal temp-file cleanup path inside the
//!   binary crate and is not directly exposed through CLI flags without
//!   injecting a mid-write I/O failure.

use std::process::Command;

fn auton_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_auton"))
}

/// Kills M05_seedlist_comma_cap: `batch --seeds` with exactly 1025 distinct
/// comma-separated seeds must fail validation with exit code 2.
#[test]
fn batch_rejects_1025_distinct_comma_separated_seeds() {
    let seeds = (0..1025)
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let out_dir = std::env::temp_dir().join("auton_hardened_gate_1025_seeds");

    let output = auton_bin()
        .args(["batch", "--out-dir"])
        .arg(&out_dir)
        .args(["--seeds", &seeds])
        .output()
        .expect("failed to execute auton batch");

    assert_eq!(
        output.status.code(),
        Some(2),
        "expected exit code 2 for 1025 comma-separated seeds, got {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("count exceeds maximum 1024"),
        "expected max-count diagnostic in stderr, got: {stderr}"
    );
}

/// Kills M10_format_hash_prefix_len: `sweep --size 32 --agents 4 --years 0`
/// must emit a `hash=<12 hex chars>` token of exact length 12.
#[test]
fn sweep_prints_exact_12_char_hex_hash_prefix() {
    let output = auton_bin()
        .args(["sweep", "--size", "32", "--agents", "4", "--years", "0"])
        .output()
        .expect("failed to execute auton sweep");

    assert_eq!(
        output.status.code(),
        Some(0),
        "expected exit code 0 for sweep, got {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let culture_line = stdout
        .lines()
        .find(|line| line.starts_with("EvoMind/Culture:"))
        .unwrap_or_else(|| panic!("missing EvoMind/Culture summary line in stdout:\n{stdout}"));

    let hash_token = culture_line
        .split_whitespace()
        .find_map(|tok| tok.strip_prefix("hash="))
        .unwrap_or_else(|| panic!("missing hash= token in line: {culture_line}"));

    assert_eq!(
        hash_token.len(),
        12,
        "expected exact 12-char hash prefix, got {} chars ({hash_token:?}) in line: {culture_line}",
        hash_token.len()
    );
    assert!(
        hash_token
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "expected lowercase ASCII hex chars in hash prefix, got {hash_token:?}"
    );
}
