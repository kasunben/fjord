#![cfg(not(target_arch = "wasm32"))]
//! Fixture tests for `fjord.json`: the Rust parser and the published JSON
//! Schema (`schemas/fjord-v1.json`) must agree.
//!
//! * `valid/`: accepted by both.
//! * `invalid/`: rejected by both.
//! * `invalid-semantic/`: cross-field rules the schema cannot express;
//!   accepted by the schema, rejected by the parser.

use std::{fs, path::PathBuf};

use fjord_core::manifest::{Manifest, SCHEMA_URL};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixtures(kind: &str) -> Vec<(String, String)> {
    let dir = root().join("tests/fixtures/manifest").join(kind);
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read_to_string(&p).unwrap())
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no fixtures in {}", dir.display());
    files
}

fn schema_json() -> serde_json::Value {
    let path = root().join("../../schemas/fjord-v1.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn schema() -> jsonschema::Validator {
    jsonschema::validator_for(&schema_json()).expect("schema compiles")
}

fn schema_accepts(validator: &jsonschema::Validator, text: &str) -> bool {
    validator.is_valid(&serde_json::from_str(text).unwrap())
}

#[test]
fn valid_fixtures_are_accepted() {
    let validator = schema();
    for (name, text) in fixtures("valid") {
        if let Err(e) = Manifest::from_json(&text) {
            panic!("{name}: parser rejected a valid manifest: {e}");
        }
        assert!(
            schema_accepts(&validator, &text),
            "{name}: schema rejected a valid manifest"
        );
    }
}

#[test]
fn invalid_fixtures_are_rejected() {
    let validator = schema();
    for (name, text) in fixtures("invalid") {
        assert!(
            Manifest::from_json(&text).is_err(),
            "{name}: parser accepted an invalid manifest"
        );
        assert!(
            !schema_accepts(&validator, &text),
            "{name}: schema accepted an invalid manifest"
        );
    }
}

#[test]
fn semantic_fixtures_are_rejected_by_parser_only() {
    let validator = schema();
    for (name, text) in fixtures("invalid-semantic") {
        assert!(
            Manifest::from_json(&text).is_err(),
            "{name}: parser accepted an invalid manifest"
        );
        assert!(
            schema_accepts(&validator, &text),
            "{name}: schema now rejects this; move the fixture to invalid/"
        );
    }
}

#[test]
fn new_manifest_matches_schema() {
    let manifest = Manifest::new("01JDX5W6Q8T2Z3N4M5P6R7S8T9");
    assert!(schema_accepts(&schema(), &manifest.to_json_pretty()));
}

#[test]
fn schema_id_matches_published_url() {
    assert_eq!(schema_json()["$id"], SCHEMA_URL);
}
