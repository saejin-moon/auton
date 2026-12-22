//! hardened black-box tests for `auton-cli`
//!
//! note: gpu-absence check is hardware-dependent on gpu hosts, and temp-file
//! cleanup on write failure isn't reachable via cli flags alone

use std::process::Command;

fn auton_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_auton"))
}

/// 1025 distinct comma-separated seeds must fail with exit 2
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

/// `hash=` token must be exact length 12 lowercase hex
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
