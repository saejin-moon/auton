//! Stage 1A blind EBT gate tests for `auton-cli` (`auton` binary).
//!
//! Black-box CLI contract tests driven through `CARGO_BIN_EXE_auton`.

use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn auton() -> Command {
    Command::new(env!("CARGO_BIN_EXE_auton"))
}

fn run(args: &[&str]) -> Output {
    auton().args(args).output().expect("failed to execute auton binary")
}

fn exit_code(output: &Output) -> Option<i32> {
    output.status.code()
}

fn stdout_str(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_str(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_exit(output: &Output, expected: i32, context: &str) {
    let actual = exit_code(output);
    assert_eq!(
        actual,
        Some(expected),
        "{context}: expected exit {expected}, got {actual:?}\nstdout:\n{}\nstderr:\n{}",
        stdout_str(output),
        stderr_str(output),
    );
}

fn unique_tmp_path(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before UNIX_EPOCH")
        .as_nanos();
    std::env::temp_dir().join(format!("auton_cli_ebt_{label}_{}_{nanos}", std::process::id()))
}

// ---------------------------------------------------------------------------
// Help & introspection
// ---------------------------------------------------------------------------

#[test]
fn help_exits_zero_and_lists_all_subcommands() {
    let out = run(&["--help"]);
    assert_exit(&out, 0, "--help");
    let text = stdout_str(&out);
    for cmd in [
        "info",
        "worldgen",
        "sweep",
        "view",
        "soundness",
        "synopsis",
        "profile",
        "export",
        "batch",
    ] {
        assert!(
            text.contains(cmd),
            "--help output missing subcommand `{cmd}`:\n{text}"
        );
    }
}

#[test]
fn info_exits_zero_and_prints_clock_and_struct_sizes() {
    let out = run(&["info"]);
    assert_exit(&out, 0, "info");
    let text = stdout_str(&out);
    for token in [
        "MINUTES_PER_TICK",
        "TICKS_PER_DAY",
        "TICKS_PER_YEAR",
        "tile_meters",
        "chunk_size",
        "max_move_tiles_per_tick",
    ] {
        assert!(
            text.contains(token),
            "`info` output missing expected field `{token}`:\n{text}"
        );
    }
    assert!(
        text.contains("bytes") || text.contains(" B") || text.contains("size"),
        "`info` output should report compiled struct sizes:\n{text}"
    );
}

// ---------------------------------------------------------------------------
// Soundness (ignored by default to keep gate runs fast)
// ---------------------------------------------------------------------------

#[test]
#[ignore]
fn soundness_default_dimensions_exits_zero_with_overall_pass() {
    let out = run(&["soundness", "--size", "128", "--agents", "120"]);
    assert_exit(&out, 0, "soundness --size 128 --agents 120");
    let text = stdout_str(&out);
    assert!(
        text.contains("Overall: PASS"),
        "expected `Overall: PASS` in soundness output:\n{text}"
    );
}

// ---------------------------------------------------------------------------
// GridSize validation (exit 2)
// ---------------------------------------------------------------------------

#[test]
fn invalid_size_rejected_with_exit_2() {
    for bad_size in ["0", "31", "33", "32769", "32800", "65536"] {
        let out = run(&["worldgen", "--size", bad_size]);
        assert_exit(&out, 2, &format!("worldgen --size {bad_size}"));

        let out = run(&["sweep", "--size", bad_size, "--years", "0"]);
        assert_exit(&out, 2, &format!("sweep --size {bad_size}"));

        let out = run(&[
            "batch",
            "--out-dir",
            "/tmp/auton_ebt_unused_batch",
            "--size",
            bad_size,
        ]);
        assert_exit(&out, 2, &format!("batch --size {bad_size}"));
    }
}

// ---------------------------------------------------------------------------
// Mutual exclusion & dependent flag constraints (exit 2)
// ---------------------------------------------------------------------------

#[test]
fn sweep_archive_and_snapshot_dir_are_mutually_exclusive() {
    let out = run(&[
        "sweep",
        "--archive",
        "foo.sqlite",
        "--snapshot-dir",
        "bar/",
    ]);
    assert_exit(&out, 2, "sweep --archive foo.sqlite --snapshot-dir bar/");
}

#[test]
fn sweep_resume_requires_archive() {
    let out = run(&["sweep", "--resume"]);
    assert_exit(&out, 2, "sweep --resume without --archive");
}

#[test]
fn sweep_checkpoint_every_requires_archive() {
    let out = run(&["sweep", "--checkpoint-every", "100"]);
    assert_exit(&out, 2, "sweep --checkpoint-every 100 without --archive");
}

#[test]
fn batch_include_provenance_requires_parquet() {
    let out = run(&[
        "batch",
        "--out-dir",
        "/tmp/auton_ebt_unused_batch",
        "--include-provenance",
    ]);
    assert_exit(&out, 2, "batch --include-provenance without --parquet");
}

// ---------------------------------------------------------------------------
// Typed enum validation (exit 2)
// ---------------------------------------------------------------------------

#[test]
fn sweep_invalid_profile_exits_2() {
    let out = run(&["sweep", "--profile", "typo"]);
    assert_exit(&out, 2, "sweep --profile typo");
}

#[test]
fn sweep_invalid_backend_exits_2() {
    let out = run(&["sweep", "--backend", "typo"]);
    assert_exit(&out, 2, "sweep --backend typo");
}

#[test]
fn profile_invalid_backend_exits_2() {
    let out = run(&["profile", "--backend", "typo"]);
    assert_exit(&out, 2, "profile --backend typo");
}

#[test]
fn batch_invalid_profile_exits_2() {
    let out = run(&[
        "batch",
        "--out-dir",
        "/tmp/auton_ebt_unused_batch",
        "--profile",
        "typo",
    ]);
    assert_exit(&out, 2, "batch --profile typo");
}

// ---------------------------------------------------------------------------
// Batch --seeds and --ablations validation (exit 2)
// ---------------------------------------------------------------------------

#[test]
fn batch_duplicate_seeds_exits_2() {
    let out = run(&[
        "batch",
        "--out-dir",
        "/tmp/auton_ebt_unused_batch",
        "--seeds",
        "1,1",
    ]);
    assert_exit(&out, 2, "batch --seeds 1,1");
}

#[test]
fn batch_seed_range_exceeding_1024_exits_2() {
    let out = run(&[
        "batch",
        "--out-dir",
        "/tmp/auton_ebt_unused_batch",
        "--seeds",
        "1..2000",
    ]);
    assert_exit(&out, 2, "batch --seeds 1..2000");
}

#[test]
fn batch_invalid_seed_specs_exit_2() {
    for bad_seeds in ["", "50..40", "42..42", "42,,43", "abc"] {
        let out = run(&[
            "batch",
            "--out-dir",
            "/tmp/auton_ebt_unused_batch",
            "--seeds",
            bad_seeds,
        ]);
        assert_exit(&out, 2, &format!("batch --seeds {bad_seeds:?}"));
    }
}

#[test]
fn batch_invalid_ablations_exit_2() {
    for bad_ablations in ["", "unknown_scenario", "baseline,not_real"] {
        let out = run(&[
            "batch",
            "--out-dir",
            "/tmp/auton_ebt_unused_batch",
            "--ablations",
            bad_ablations,
        ]);
        assert_exit(&out, 2, &format!("batch --ablations {bad_ablations:?}"));
    }
}

// ---------------------------------------------------------------------------
// View bind address validation (exit 2)
// ---------------------------------------------------------------------------

#[test]
fn view_invalid_bind_address_exits_2() {
    let out = run(&[
        "view",
        "--archive",
        "/nonexistent/archive.sqlite",
        "--bind",
        "not-an-ip-address",
    ]);
    assert_exit(&out, 2, "view --bind not-an-ip-address");
}

// ---------------------------------------------------------------------------
// Missing archive runtime errors (exit 1)
// ---------------------------------------------------------------------------

#[test]
fn synopsis_nonexistent_archive_exits_1() {
    let missing = unique_tmp_path("missing_synopsis.sqlite");
    let out = run(&["synopsis", "--archive", missing.to_str().unwrap()]);
    assert_exit(&out, 1, "synopsis on nonexistent archive");
    let err = stderr_str(&out);
    assert!(
        err.contains("error:"),
        "expected `error:` on stderr for missing synopsis archive, got:\n{err}"
    );
}

#[test]
fn export_nonexistent_archive_exits_1() {
    let missing = unique_tmp_path("missing_export.sqlite");
    let out_dir = unique_tmp_path("export_out");
    let out = run(&[
        "export",
        "--archive",
        missing.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_dir_all(&out_dir);
    assert_exit(&out, 1, "export on nonexistent archive");
    let err = stderr_str(&out);
    assert!(
        err.contains("error:"),
        "expected `error:` on stderr for missing export archive, got:\n{err}"
    );
}

// ---------------------------------------------------------------------------
// Explicit GPU backend handling (exit 0 with GPU or explicit exit 1 error)
// ---------------------------------------------------------------------------

#[test]
fn sweep_backend_gpu_handles_absence_explicitly() {
    let out = run(&[
        "sweep",
        "--backend",
        "gpu",
        "--size",
        "32",
        "--agents",
        "10",
        "--years",
        "0",
    ]);
    match exit_code(&out) {
        Some(0) => {
            // GPU is available and sweep succeeded cleanly.
        }
        Some(1) => {
            let err = stderr_str(&out);
            assert!(
                err.contains("error:") && err.to_ascii_lowercase().contains("gpu"),
                "explicit `--backend gpu` failure must emit an `error:` mentioning GPU on stderr, got:\n{err}"
            );
        }
        other => {
            panic!(
                "sweep --backend gpu must exit 0 (GPU present) or 1 (explicit GPU error), got {other:?}\nstdout:\n{}\nstderr:\n{}",
                stdout_str(&out),
                stderr_str(&out),
            );
        }
    }
}
