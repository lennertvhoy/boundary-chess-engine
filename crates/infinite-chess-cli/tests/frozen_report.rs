//! The implementation half of the ICE-031C authority freeze.
//!
//! The frozen envelope (depth 2, window radius 4, move cap 200, work budget
//! 20000, quiescence depth 1) is the CLI default. Running it must reproduce
//! `authority/ice031c-frozen-report.json` byte for byte. The existing smoke test runs
//! depth 1 and checks counts only, so before this test nothing in CI noticed a
//! change in a frozen score, ordering or metric.
//!
//! If this test fails after an intended protocol change, do not regenerate the
//! frozen report: freeze a new corpus/manifest version next to the old one.

use assert_cmd::Command;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const FROZEN_REPORT: &str = "authority/ice031c-frozen-report.json";

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .expect("CLI crate should live under crates/infinite-chess-cli")
}

fn frozen_report() -> Vec<u8> {
    fs::read(repo_root().join(FROZEN_REPORT)).expect("frozen report exists")
}

fn scratch_file(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(directory).expect("test scratch directory can be created");
    directory.join(name)
}

/// Line and byte position of the first difference, for a readable failure.
fn first_difference(expected: &[u8], actual: &[u8]) -> String {
    let position = expected
        .iter()
        .zip(actual.iter())
        .position(|(left, right)| left != right)
        .unwrap_or_else(|| expected.len().min(actual.len()));
    let line = expected[..position.min(expected.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1;
    format!(
        "first difference at byte {position} (line {line}); frozen report is {} bytes, this run produced {} bytes",
        expected.len(),
        actual.len()
    )
}

#[test]
fn default_trusted_holdout_reproduces_the_frozen_report_byte_for_byte() {
    let output = Command::cargo_bin("infinite-chess-cli")
        .unwrap()
        .current_dir(repo_root())
        .args(["trusted-holdout", "--json"])
        .output()
        .expect("trusted holdout command should run");
    assert!(output.status.success());

    // `--json` prints the payload followed by one newline; the durable report
    // is the same payload without it.
    let stdout = output.stdout;
    assert_eq!(stdout.last(), Some(&b'\n'));
    let payload = &stdout[..stdout.len() - 1];
    let frozen = frozen_report();
    assert!(
        payload == frozen.as_slice(),
        "the default trusted-holdout run no longer reproduces {FROZEN_REPORT}: {}",
        first_difference(&frozen, payload)
    );
}

#[test]
fn output_file_of_the_default_run_equals_the_frozen_report() {
    let path = scratch_file("frozen-report-reproduction.json");
    let _ = fs::remove_file(&path);
    Command::cargo_bin("infinite-chess-cli")
        .unwrap()
        .current_dir(repo_root())
        .args(["trusted-holdout", "--output"])
        .arg(&path)
        .assert()
        .success();
    let written = fs::read(&path).expect("report file was written");
    let frozen = frozen_report();
    assert!(
        written == frozen,
        "the --output file differs from {FROZEN_REPORT}: {}",
        first_difference(&frozen, &written)
    );
    let _ = fs::remove_file(&path);
}

#[test]
fn a_different_envelope_does_not_pass_as_the_frozen_report() {
    // Guards the comparison itself: depth 1 is a valid run but not the frozen one.
    let output = Command::cargo_bin("infinite-chess-cli")
        .unwrap()
        .current_dir(repo_root())
        .args(["trusted-holdout", "--depth", "1", "--json"])
        .output()
        .expect("trusted holdout command should run");
    assert!(output.status.success());
    let payload = &output.stdout[..output.stdout.len() - 1];
    let frozen = frozen_report();
    assert!(payload != frozen.as_slice());
    assert!(first_difference(&frozen, payload).starts_with("first difference at byte"));
}

/// How to read the frozen headline number (2026-11-15 review note).
/// Recall@1 divides by the number of tied target-best moves, so
/// on this corpus it cannot exceed the mean of 1/|tied best| = 0.3737. The
/// frozen report sits exactly on that ceiling: both treatments put a
/// target-best move first in all five confirmatory cases. The number is not a
/// 37 % hit rate and it does not separate the treatments.
#[test]
fn frozen_recall_at_1_is_the_tie_ceiling_and_both_treatments_hit_every_case() {
    let report: Value = serde_json::from_slice(&frozen_report()).expect("frozen report is JSON");
    let confirmatory: Vec<&Value> = report["cases"]
        .as_array()
        .expect("cases array")
        .iter()
        .filter(|case| case["stratum"] == "confirmatory_synthetic")
        .collect();
    assert_eq!(confirmatory.len(), 5);

    let mut ceiling_sum = 0.0;
    for case in &confirmatory {
        let tied_best = case["target"]["tied_best"]
            .as_array()
            .expect("confirmatory targets are exact and carry a tied-best set");
        assert!(!tied_best.is_empty());
        ceiling_sum += 1.0 / tied_best.len() as f64;
        assert_eq!(case["metrics"]["topology_top1_in_target"], true);
        assert_eq!(case["metrics"]["control_top1_in_target"], true);
    }
    let ceiling = ceiling_sum / confirmatory.len() as f64;

    for metric in ["topology_recall_at_1", "control_recall_at_1"] {
        let value = report["summary"][metric]["value"]
            .as_f64()
            .expect("recall@1 is available in the frozen report");
        assert!(
            (value - ceiling).abs() < 1e-9,
            "{metric} = {value}, tie ceiling = {ceiling}"
        );
    }
}
