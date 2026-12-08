//! Keeps the ICE-031C authority manifest honest in CI.
//!
//! `authority/ice031c-authority-manifest.json` records SHA-256 hashes of the
//! frozen holdout corpus, its pin, the excluded horizon fixtures, and the
//! frozen report. Before this test those hashes were checked by hand only, so
//! a changed artifact would have gone unnoticed.
//!
//! Two kinds of entries, treated differently on purpose:
//!
//! - Data and evidence artifacts must never change. A mismatch fails the test.
//! - `implementation` entries record the source files as they were at freeze
//!   time. Source files are expected to change with later slices, so drift
//!   there is printed, not failed. What must stay true for the implementation
//!   is its behaviour: `infinite-chess-cli/tests/frozen_report.rs` requires
//!   the default trusted-holdout run to reproduce the frozen report byte for
//!   byte.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

const MANIFEST: &str = "authority/ice031c-authority-manifest.json";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .expect("core crate should live under crates/infinite-chess-core")
        .to_path_buf()
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn file_sha256(relative: &str) -> Result<String, String> {
    fs::read(repo_root().join(relative))
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|error| format!("{relative}: cannot read ({error})"))
}

fn manifest() -> Value {
    let text = fs::read_to_string(repo_root().join(MANIFEST)).expect("authority manifest exists");
    serde_json::from_str(&text).expect("authority manifest is valid JSON")
}

fn text<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("manifest field {pointer} is missing or not a string"))
}

/// Every (path, expected hash) pair for artifacts that must never change.
fn frozen_data_entries(manifest: &Value) -> Vec<(String, String)> {
    let mut entries = vec![
        (
            text(manifest, "/corpus/spec").to_string(),
            text(manifest, "/corpus/spec_sha256").to_string(),
        ),
        (
            text(manifest, "/corpus/pin").to_string(),
            text(manifest, "/corpus/pin_sha256").to_string(),
        ),
        (
            text(manifest, "/frozen_report/report").to_string(),
            text(manifest, "/frozen_report/report_sha256").to_string(),
        ),
    ];
    for section in ["excluded_exploratory_stratum"] {
        let object = manifest[section]
            .as_object()
            .unwrap_or_else(|| panic!("manifest section {section} is missing"));
        for (key, value) in object {
            // Path entries contain a slash; prose fields such as "reason" do not.
            if key.contains('/') {
                let hash = value
                    .as_str()
                    .unwrap_or_else(|| panic!("{section}/{key} is not a hash string"));
                entries.push((key.clone(), hash.to_string()));
            }
        }
    }
    entries
}

fn mismatches(entries: &[(String, String)]) -> Vec<String> {
    entries
        .iter()
        .filter_map(|(path, expected)| match file_sha256(path) {
            Ok(actual) if &actual == expected => None,
            Ok(actual) => Some(format!("{path}: manifest {expected}, file {actual}")),
            Err(error) => Some(error),
        })
        .collect()
}

#[test]
fn sha256_helper_matches_the_published_test_vector() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn frozen_data_and_evidence_artifacts_match_the_manifest() {
    let manifest = manifest();
    let entries = frozen_data_entries(&manifest);
    // corpus, pin, frozen report, and four horizon fixtures
    assert_eq!(
        entries.len(),
        7,
        "the manifest lists a different number of frozen artifacts than this test knows about"
    );
    let bad = mismatches(&entries);
    assert!(
        bad.is_empty(),
        "frozen authority artifacts changed after the freeze; restore them or freeze a new manifest version:\n{}",
        bad.join("\n")
    );
}

#[test]
fn manifest_pin_and_embedded_corpus_agree() {
    let manifest = manifest();
    let pin_text = fs::read_to_string(repo_root().join(text(&manifest, "/corpus/pin")))
        .expect("corpus pin exists");
    let pin: Value = serde_json::from_str(&pin_text).expect("corpus pin is valid JSON");
    let manifest_hash = text(&manifest, "/corpus/spec_sha256");
    assert_eq!(text(&pin, "/corpus_sha256"), manifest_hash);
    assert_eq!(
        text(&pin, "/corpus_id"),
        text(&manifest, "/protocol/corpus_id")
    );
    // The bytes compiled into the library are the bytes the manifest froze.
    assert_eq!(
        infinite_chess_core::holdout_corpus::corpus_sha256(),
        manifest_hash
    );
}

#[test]
fn implementation_hashes_are_a_freeze_time_record() {
    let manifest = manifest();
    let object = manifest["implementation"]
        .as_object()
        .expect("manifest has an implementation section");
    assert!(!object.is_empty());
    let entries: Vec<(String, String)> = object
        .iter()
        .map(|(path, hash)| {
            let hash = hash.as_str().expect("implementation hash is a string");
            assert_eq!(hash.len(), 64, "{path}: not a SHA-256 hex digest");
            (path.clone(), hash.to_string())
        })
        .collect();
    for (path, _) in &entries {
        assert!(
            repo_root().join(path).is_file(),
            "{path} is named in the manifest but no longer exists"
        );
    }
    // Informational: shown with `cargo test -- --nocapture`.
    for line in mismatches(&entries) {
        println!("changed since the ICE-031C freeze (allowed): {line}");
    }
}

#[test]
fn a_changed_artifact_is_reported() {
    let entries = vec![(
        "authority/ice031c-corpus-pin.json".to_string(),
        "0".repeat(64),
    )];
    let bad = mismatches(&entries);
    assert_eq!(bad.len(), 1);
    assert!(bad[0].starts_with("authority/ice031c-corpus-pin.json: manifest 000"));
    let missing = mismatches(&[("authority/no-such-file.json".to_string(), "0".repeat(64))]);
    assert!(missing[0].contains("cannot read"));
}
