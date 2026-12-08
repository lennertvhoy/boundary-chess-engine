use assert_cmd::Command;
use predicates::str::contains;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .expect("CLI crate should live under crates/infinite-chess-cli")
}

#[test]
fn cli_match_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    command
        .current_dir(repo_root())
        .args([
            "match",
            "--fixture",
            "src/fixtures/example-containment.json",
            "--white",
            "material_only_depth1",
            "--black",
            "topology_depth1",
            "--window",
            "6",
            "--max-plies",
            "10",
            "--node-budget",
            "20000",
        ])
        .assert()
        .success()
        .stdout(contains("Match:"))
        .stdout(contains("Result:"));
}

#[test]
fn cli_match_shared_budget_is_a_hard_work_unit_cap() {
    let output = Command::cargo_bin("infinite-chess-cli")
        .unwrap()
        .current_dir(repo_root())
        .args([
            "match",
            "--fixture",
            "src/fixtures/example-containment.json",
            "--white",
            "combined_depth2_q",
            "--black",
            "combined_depth2_q",
            "--window",
            "4",
            "--max-plies",
            "2",
            "--node-budget",
            "5",
            "--move-cap",
            "50",
            "--json",
        ])
        .output()
        .expect("match command should run");
    assert!(output.status.success());

    let result: Value = serde_json::from_slice(&output.stdout).expect("match JSON expected");
    assert_eq!(result["category"], "BudgetExceeded");
    assert_eq!(result["budget_hit"], true);
    assert!(result["total_work_units"].as_u64().unwrap() <= 5);
    assert_eq!(
        result["total_work_units"].as_u64().unwrap(),
        result["total_nodes"].as_u64().unwrap() + result["total_q_nodes"].as_u64().unwrap()
    );
}

#[test]
fn cli_trusted_holdout_json_is_deterministic_and_fail_closed() {
    let run = || {
        let output = Command::cargo_bin("infinite-chess-cli")
            .unwrap()
            .current_dir(repo_root())
            .args([
                "trusted-holdout",
                "--depth",
                "1",
                "--window",
                "4",
                "--move-cap",
                "200",
                "--work-budget",
                "20000",
                "--quiescence",
                "on",
                "--q-depth",
                "1",
                "--json",
            ])
            .output()
            .expect("trusted holdout command should run");
        assert!(output.status.success());
        output.stdout
    };

    let first = run();
    let second = run();
    assert_eq!(first, second, "trusted holdout JSON must be deterministic");

    let report: Value = serde_json::from_slice(&first).expect("trusted holdout JSON expected");
    assert_eq!(report["protocol"]["id"], "ice031b_trusted_target_v1");
    assert_eq!(report["protocol"]["quiescence_enabled"], true);
    assert_eq!(report["protocol"]["main_move_ordering_enabled"], false);
    assert_eq!(
        report["authority"]["corpus_id"],
        "ice031c_holdout_corpus_v1"
    );
    assert_eq!(report["authority"]["pin_verified"], true);
    assert_eq!(
        report["authority"]["corpus_sha256"].as_str().unwrap().len(),
        64
    );
    assert_eq!(report["summary"]["total_cases"], 31);
    assert_eq!(report["summary"]["confirmatory_case_count"], 5);
    assert_eq!(report["summary"]["material_decisive_confirmatory_cases"], 3);
    assert_eq!(report["summary"]["invariance_negative_control_count"], 24);
    assert_eq!(report["summary"]["protocol_negative_case_count"], 2);
    assert_eq!(report["summary"]["transformed_case_count"], 24);
    assert_eq!(report["summary"]["exact_target_cases"], 29);
    assert_eq!(report["summary"]["unknown_target_cases"], 2);
    assert_eq!(report["summary"]["domain_aligned_cases"], 29);
    assert_eq!(
        report["summary"]["excluded_horizon_fixture_ids"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    let cases = report["cases"].as_array().expect("case reports expected");
    let negative = cases
        .iter()
        .find(|case| case["case_id"] == "protocol-negative-missing-king")
        .expect("missing-king negative control expected");
    assert_eq!(negative["target"]["status"], "unknown");
    assert_eq!(negative["target"]["table"]["status"], "unknown");
    assert_eq!(negative["target"]["table"]["complete"], false);
    assert!(negative["target"]["blocker"].is_object());
    assert_eq!(negative["target"]["tied_best"], Value::Null);
}

#[test]
fn cli_trusted_holdout_budget_exhaustion_stays_unknown() {
    let output = Command::cargo_bin("infinite-chess-cli")
        .unwrap()
        .current_dir(repo_root())
        .args([
            "trusted-holdout",
            "--depth",
            "1",
            "--window",
            "4",
            "--work-budget",
            "1",
            "--json",
        ])
        .output()
        .expect("trusted holdout command should run");
    assert!(output.status.success());

    let report: Value =
        serde_json::from_slice(&output.stdout).expect("trusted holdout JSON expected");
    assert_eq!(report["summary"]["exact_target_cases"], 0);
    assert_eq!(report["summary"]["unknown_target_cases"], 31);
    assert_eq!(
        report["summary"]["topology_recall_at_1"]["status"],
        "unknown"
    );
}

#[test]
fn cli_ladder_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    command
        .current_dir(repo_root())
        .args([
            "ladder",
            "--fixtures-dir",
            "src/fixtures",
            "--window",
            "4",
            "--max-plies",
            "2",
            "--node-budget",
            "2000",
        ])
        .assert()
        .success()
        .stdout(contains("Ladder:"));
}

#[test]
fn cli_search_adaptive_move_cap_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    command
        .current_dir(repo_root())
        .args([
            "search",
            "src/fixtures/example-containment.json",
            "--depth",
            "2",
            "--window",
            "8",
            "--move-cap",
            "50",
            "--adaptive-move-cap",
            "on",
            "--root-move-cap",
            "200",
            "--eval-cache",
            "on",
        ])
        .assert()
        .success()
        .stdout(contains("Move cap policy:"))
        .stdout(contains("Root moves:"))
        .stdout(contains("Eval cache:"));
}

#[test]
fn cli_sweep_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    command
        .current_dir(repo_root())
        .args([
            "sweep",
            "--fixtures-dir",
            "src/fixtures",
            "--window",
            "8",
            "--max-plies",
            "20",
            "--node-budget",
            "50000",
            "--profiles",
            "combined_depth2",
            "--move-caps",
            "50,100",
        ])
        .assert()
        .success()
        .stdout(contains("Move-cap sweep:"));
}

#[test]
fn cli_perft_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    command
        .current_dir(repo_root())
        .args([
            "perft",
            "src/fixtures/compat/kings-only-sparse.json",
            "--depth",
            "1",
            "--window",
            "8",
        ])
        .assert()
        .success()
        .stdout(contains("Actual nodes:"))
        .stdout(contains("Window-bounded perft"));
}

#[test]
fn prints_containment_analysis_for_fixture() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    command
        .current_dir(repo_root())
        .args(["analyze", "src/fixtures/example-containment.json"])
        .assert()
        .success()
        .stdout(contains("Side to analyze: white"))
        .stdout(contains("Safe-square count before:"))
        .stdout(contains("Candidate moves:"))
        .stdout(contains("containment score:"))
        .stdout(contains("baselines:"));
}

#[test]
fn cli_search_fast_eval_ply_threshold_json_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let output = command
        .current_dir(repo_root())
        .args([
            "search",
            "src/fixtures/example-containment.json",
            "--depth",
            "2",
            "--window",
            "8",
            "--move-cap",
            "200",
            "--fast-eval-ply-threshold",
            "1",
            "--json",
        ])
        .output()
        .expect("command should run");
    assert!(
        output.status.success(),
        "search with --fast-eval-ply-threshold should succeed"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value =
        serde_json::from_str(&stdout).expect("search --json output should be valid JSON");
    assert!(
        parsed.get("result").is_some(),
        "JSON output should contain a 'result' field"
    );
}

#[test]
fn cli_search_learned_eval_model_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let output = command
        .current_dir(repo_root())
        .args([
            "search",
            "src/fixtures/example-containment.json",
            "--depth",
            "2",
            "--window",
            "8",
            "--move-cap",
            "200",
            "--learned-eval-model",
            "crates/infinite-chess-cli/tests/fixtures/linear.json",
            "--json",
        ])
        .output()
        .expect("command should run");
    assert!(
        output.status.success(),
        "search with --learned-eval-model should succeed"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value =
        serde_json::from_str(&stdout).expect("search --json output should be valid JSON");
    assert!(
        parsed.get("result").is_some(),
        "JSON output should contain a 'result' field"
    );
}

#[test]
fn cli_match_learned_profile_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    command
        .current_dir(repo_root())
        .args([
            "match",
            "--fixture",
            "src/fixtures/example-containment.json",
            "--white",
            "learned_depth2",
            "--black",
            "combined_depth2",
            "--window",
            "8",
            "--max-plies",
            "5",
            "--node-budget",
            "10000",
            "--move-cap",
            "200",
            "--learned-eval-model",
            "crates/infinite-chess-cli/tests/fixtures/linear.json",
        ])
        .assert()
        .success()
        .stdout(contains("Match:"))
        .stdout(contains("Result:"));
}

#[test]
fn cli_ladder_learned_eval_model_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    command
        .current_dir(repo_root())
        .args([
            "ladder",
            "--fixtures-dir",
            "src/fixtures",
            "--window",
            "4",
            "--max-plies",
            "2",
            "--node-budget",
            "2000",
            "--move-cap",
            "50",
            "--learned-eval-model",
            "crates/infinite-chess-cli/tests/fixtures/linear.json",
        ])
        .assert()
        .success()
        .stdout(contains("Ladder:"));
}

#[test]
fn cli_search_reports_legality_filtering_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let output = command
        .current_dir(repo_root())
        .args([
            "search",
            "src/fixtures/ice025a-legality-pinned-slider.json",
            "--depth",
            "2",
            "--window",
            "3",
            "--move-cap",
            "50",
            "--json",
        ])
        .output()
        .expect("command should run");
    assert!(
        output.status.success(),
        "search on legality fixture should succeed"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value =
        serde_json::from_str(&stdout).expect("search --json output should be valid JSON");
    let result = parsed
        .get("result")
        .expect("result object should be present");
    assert!(
        result.get("illegal_filtered_count").is_some(),
        "result should report illegal_filtered_count"
    );
    assert!(
        result.get("root_move_count_pseudo").is_some(),
        "result should report root_move_count_pseudo"
    );
    assert!(
        result.get("root_move_count_legal").is_some(),
        "result should report root_move_count_legal"
    );
}

#[test]
fn cli_search_reports_boundary_unknown_legality_smoke() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let output = command
        .current_dir(repo_root())
        .args([
            "search",
            "src/fixtures/ice025a-legality-boundary-unknown.json",
            "--depth",
            "1",
            "--window",
            "1",
            "--move-cap",
            "50",
            "--json",
        ])
        .output()
        .expect("command should run");
    assert!(
        output.status.success(),
        "search on boundary fixture should succeed"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value =
        serde_json::from_str(&stdout).expect("search --json output should be valid JSON");
    let result = parsed
        .get("result")
        .expect("result object should be present");
    let coverage = result
        .get("root_window_edge_coverage_count")
        .and_then(Value::as_u64)
        .expect("root_window_edge_coverage_count should be a number");
    assert!(
        coverage > 0,
        "all king moves in a radius-1 window touch the boundary, so rootWindowEdgeCoverageCount should be > 0"
    );
}

#[test]
fn cli_perft_depth_one_reports_legal_classification_counts() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let output = command
        .current_dir(repo_root())
        .args([
            "perft",
            "src/fixtures/ice025a-legality-boundary-unknown.json",
            "--depth",
            "1",
            "--window",
            "1",
            "--json",
        ])
        .output()
        .expect("command should run");
    assert!(output.status.success(), "perft depth 1 should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout).expect("perft --json output should be JSON");
    let pseudo = parsed
        .get("pseudo_legal_candidates")
        .and_then(Value::as_u64)
        .expect("pseudo_legal_candidates should be a number");
    let legal = parsed
        .get("legal_nodes")
        .and_then(Value::as_u64)
        .expect("legal_nodes should be a number");
    let illegal = parsed
        .get("illegal_filtered")
        .and_then(Value::as_u64)
        .expect("illegal_filtered should be a number");
    let coverage = parsed
        .get("window_edge_coverage_count")
        .and_then(Value::as_u64)
        .expect("window_edge_coverage_count should be a number");
    assert_eq!(
        pseudo,
        legal + illegal,
        "pseudo-legal candidates should equal legal nodes plus illegal filtered"
    );
    assert!(
        coverage > 0,
        "boundary fixture should report window-edge coverage candidates"
    );
}

#[test]
fn cli_perft_depth_two_is_deterministic() {
    let run = || {
        let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
        let output = command
            .current_dir(repo_root())
            .args([
                "perft",
                "src/fixtures/ice025a-legality-boundary-unknown.json",
                "--depth",
                "2",
                "--window",
                "2",
                "--json",
            ])
            .output()
            .expect("command should run");
        assert!(output.status.success(), "perft depth 2 should succeed");
        let stdout = String::from_utf8_lossy(&output.stdout);
        serde_json::from_str::<Value>(&stdout).expect("perft --json output should be JSON")
    };
    let first = run();
    let second = run();
    assert_eq!(
        first, second,
        "repeated perft depth 2 should be deterministic"
    );
}

#[test]
fn cli_perft_expectation_mismatch_returns_failure() {
    let path = std::env::temp_dir().join(format!(
        "boundary-chess-engine-perft-mismatch-{}.json",
        std::process::id()
    ));
    std::fs::write(&path, mismatched_perft_fixture()).expect("temporary fixture should be written");

    let output = Command::cargo_bin("infinite-chess-cli")
        .unwrap()
        .current_dir(repo_root())
        .args(["perft", path.to_str().unwrap(), "--depth", "1", "--json"])
        .output()
        .expect("perft command should run");
    let _ = std::fs::remove_file(&path);

    assert!(
        !output.status.success(),
        "a failed expectation must fail the CLI"
    );
    let parsed: Value = serde_json::from_slice(&output.stdout)
        .expect("failed perft should still emit its JSON result");
    assert_eq!(parsed["pass"], false);
}

#[test]
fn cli_perft_suite_expectation_mismatch_returns_failure() {
    let directory = std::env::temp_dir().join(format!(
        "boundary-chess-engine-perft-suite-mismatch-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).expect("temporary fixture directory should be created");
    std::fs::write(directory.join("mismatch.json"), mismatched_perft_fixture())
        .expect("temporary fixture should be written");

    let output = Command::cargo_bin("infinite-chess-cli")
        .unwrap()
        .current_dir(repo_root())
        .args([
            "perft-suite",
            "--fixtures-dir",
            directory.to_str().unwrap(),
            "--depth",
            "1",
            "--json",
        ])
        .output()
        .expect("perft suite command should run");
    let _ = std::fs::remove_dir_all(&directory);

    assert!(
        !output.status.success(),
        "a failed suite row must fail the CLI"
    );
    let parsed: Value = serde_json::from_slice(&output.stdout)
        .expect("failed perft suite should still emit its JSON result");
    assert_eq!(parsed["failed"], 1);
}

#[test]
fn cli_legal_moves_promotion_keys_are_canonical_and_unique() {
    let output = Command::cargo_bin("infinite-chess-cli")
        .unwrap()
        .current_dir(repo_root())
        .args([
            "legal-moves",
            "src/fixtures/perft/promotion-focus.json",
            "--json",
        ])
        .output()
        .expect("legal-moves command should run");
    assert!(output.status.success());

    let parsed: Value = serde_json::from_slice(&output.stdout).expect("legal-moves JSON expected");
    let keys: BTreeSet<String> = parsed["moves"]
        .as_array()
        .expect("moves should be an array")
        .iter()
        .map(|move_| move_["key"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        keys.len(),
        9,
        "promotion choices need distinct canonical keys"
    );
    for promotion in ["queen", "rook", "bishop", "knight"] {
        assert!(
            keys.contains(&format!("5,7>5,8={promotion}")),
            "missing canonical promotion key for {promotion}"
        );
    }
}

fn mismatched_perft_fixture() -> &'static str {
    r#"{
  "name": "Intentional perft mismatch",
  "category": "test",
  "sideToAnalyze": "white",
  "compatMode": "finiteStandard",
  "castlingRights": {
    "whiteKingside": false,
    "whiteQueenside": false,
    "blackKingside": false,
    "blackQueenside": false
  },
  "position": {
    "pieces": [
      { "piece": "K", "at": [5, 1] },
      { "piece": "k", "at": [5, 8] }
    ]
  },
  "candidateMoves": [],
  "expected": {
    "perftDepth": 1,
    "perftNodes": 999
  }
}"#
}

#[test]
fn cli_search_ice025a_pinned_fixture_still_filters_illegal_moves() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let output = command
        .current_dir(repo_root())
        .args([
            "search",
            "src/fixtures/ice025a-legality-pinned-slider.json",
            "--depth",
            "2",
            "--window",
            "3",
            "--move-cap",
            "50",
            "--json",
        ])
        .output()
        .expect("command should run");
    assert!(
        output.status.success(),
        "search on pinned fixture should succeed"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout).expect("search --json output should be JSON");
    let result = parsed
        .get("result")
        .expect("result object should be present");
    let illegal = result
        .get("illegal_filtered_count")
        .and_then(Value::as_u64)
        .expect("illegal_filtered_count should be a number");
    let pseudo = result
        .get("root_move_count_pseudo")
        .and_then(Value::as_u64)
        .expect("root_move_count_pseudo should be a number");
    let legal = result
        .get("root_move_count_legal")
        .and_then(Value::as_u64)
        .expect("root_move_count_legal should be a number");
    assert!(
        illegal > 0,
        "pinned slider fixture should filter illegal off-pin-line moves"
    );
    assert!(
        pseudo > legal,
        "pseudo-legal count should exceed legal/unknown count after filtering"
    );
}

#[test]
fn cli_search_ice025a_boundary_fixture_still_reports_window_edge_coverage() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let output = command
        .current_dir(repo_root())
        .args([
            "search",
            "src/fixtures/ice025a-legality-boundary-unknown.json",
            "--depth",
            "1",
            "--window",
            "1",
            "--move-cap",
            "50",
            "--json",
        ])
        .output()
        .expect("command should run");
    assert!(
        output.status.success(),
        "search on boundary fixture should succeed"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout).expect("search --json output should be JSON");
    let result = parsed
        .get("result")
        .expect("result object should be present");
    let coverage = result
        .get("root_window_edge_coverage_count")
        .and_then(Value::as_u64)
        .expect("root_window_edge_coverage_count should be a number");
    assert!(
        coverage > 0,
        "boundary fixture should report window-edge coverage candidates"
    );
}

#[test]
fn cli_adjudicate_is_deterministic() {
    let run = || {
        let output = Command::cargo_bin("infinite-chess-cli")
            .unwrap()
            .current_dir(repo_root())
            .args([
                "adjudicate",
                "--fixtures-dir",
                "src/fixtures",
                "--depth",
                "2",
                "--window",
                "8",
                "--move-cap",
                "50",
                "--json",
            ])
            .output()
            .expect("adjudicate command should run");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout)
            .expect("adjudicate output should be valid JSON")
    };
    let first = run();
    let second = run();
    assert_eq!(first, second, "adjudicate output should be deterministic");
}

#[test]
fn cli_escape_cert_produces_and_verifies_certificate() {
    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let output = command
        .current_dir(repo_root())
        .args([
            "escape-cert",
            "src/fixtures/rook-sac-cage.json",
            "--defender",
            "black",
            "--json",
        ])
        .output()
        .expect("escape-cert command should run");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: Value = serde_json::from_slice(&output.stdout)
        .expect("escape-cert --json output should be valid JSON");
    let certificate = parsed
        .get("certificate")
        .expect("certificate should be present");
    assert!(
        certificate.get("outcome").is_some(),
        "certificate should carry an outcome discriminator"
    );
    let verification = parsed
        .get("verification")
        .expect("verification should run by default");
    assert_eq!(
        verification.get("valid").and_then(Value::as_bool),
        Some(true),
        "produced certificate should pass the independent verifier: {verification}"
    );
}

#[test]
fn cli_search_symbolic_events_report_coverage_only_when_enabled() {
    let fixture = "src/fixtures/rook-sac-cage.json";

    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let off_output = command
        .current_dir(repo_root())
        .args([
            "search",
            fixture,
            "--depth",
            "1",
            "--symbolic-events",
            "off",
            "--json",
        ])
        .output()
        .expect("search should run");
    assert!(off_output.status.success());
    let off: Value = serde_json::from_slice(&off_output.stdout).expect("valid JSON");
    assert!(
        off["result"]["symbolic_coverage"].is_null(),
        "coverage must be absent when symbolic events are disabled"
    );

    let mut command = Command::cargo_bin("infinite-chess-cli").unwrap();
    let on_output = command
        .current_dir(repo_root())
        .args([
            "search",
            fixture,
            "--depth",
            "1",
            "--symbolic-events",
            "on",
            "--json",
        ])
        .output()
        .expect("search should run");
    assert!(on_output.status.success());
    let on: Value = serde_json::from_slice(&on_output.stdout).expect("valid JSON");
    let coverage = &on["result"]["symbolic_coverage"];
    assert!(
        coverage.is_object(),
        "coverage census must be reported when symbolic events are enabled"
    );
    let unbounded = coverage["unresolved_unbounded"].as_u64().unwrap_or(0);
    assert!(
        unbounded > 0,
        "rook rays on an open board must surface unresolved unbounded families: {coverage}"
    );
}

#[test]
fn cli_ablate_reports_factorial_contract_and_separates_horizon_stratum() {
    let output = Command::cargo_bin("infinite-chess-cli")
        .unwrap()
        .current_dir(repo_root())
        .args([
            "ablate",
            "--fixtures-dir",
            "src/fixtures",
            "--category",
            "horizon-stress",
            "--depth",
            "1",
            "--window",
            "8",
            "--move-cap",
            "500",
            "--json",
        ])
        .output()
        .expect("ablate command should run");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value =
        serde_json::from_slice(&output.stdout).expect("ablate --json output should be valid JSON");
    assert_eq!(
        report["protocol"], "ice031_exploratory_factorial_v1",
        "the protocol version should be explicit"
    );
    assert_eq!(report["summary"]["fixture_count"], 4);
    assert_eq!(report["summary"]["original_fixture_count"], 0);
    assert_eq!(report["summary"]["constructed_horizon_fixture_count"], 4);
    assert_eq!(report["summary"]["treatment_rows"], 16);
    assert_eq!(report["summary"]["cap_hit_rows"], 0);

    let rows = report["rows"].as_array().expect("rows should be an array");
    for symbolic_events in [false, true] {
        for fixture_id in [
            "horizon-bounded-tail-capture",
            "horizon-deep-capture",
            "horizon-line-intersection",
            "horizon-off-ray-check",
        ] {
            let cells: Vec<_> = rows
                .iter()
                .filter(|row| {
                    row["fixture_id"] == fixture_id && row["symbolic_events"] == symbolic_events
                })
                .collect();
            assert_eq!(cells.len(), 2, "each fixed-domain pair needs two cells");
            assert_eq!(
                cells[0]["root_candidate_keys"], cells[1]["root_candidate_keys"],
                "topology evaluation must not change the candidate domain"
            );
        }
    }

    let unavailable: Vec<_> = report["metric_authority"]
        .as_array()
        .expect("metric authority should be an array")
        .iter()
        .filter(|metric| metric["status"] == "unavailable")
        .collect();
    assert_eq!(
        unavailable.len(),
        4,
        "oracle-dependent metrics must remain explicitly unavailable"
    );
}
