//! Round-trip vectors for the note formats. The same tests run natively
//! (`cargo test`) and on wasm32 (`cargo test --target wasm32-unknown-unknown`,
//! using `wasm-bindgen-test-runner`), and compare against the same expected
//! text, so both targets must produce byte-identical output.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use fjord_core::{
    access::Sensitivity,
    id::{device_id_from_random, ulid_from_parts},
    note::WikiNote,
    sidecar::RawSidecar,
    time::Timestamp,
};

/// Pages already in canonical form: parse then serialise gives the same text.
const CANONICAL_PAGES: &[&str] = &[
    "# No frontmatter\n\nJust a body.\n",
    "---\nid: 01JDX6A1B2C3D4E5F6G7H8J9K0\ntitle: Example Concept\ntype: concept\nsensitivity: private\ntags: [example, rust/wasm]\nsources: [01JDX5Z0000000000000000000]\ncreated: 2026-11-30T19:00:00Z\nupdated: 2026-11-30T19:30:00Z\n---\n# Example Concept\n\nBody with --- inside.\n",
    "---\ntitle: \"Yes\"\nsensitivity: secret\nlocked: true\naliases:\n- One\n- Two\n# a comment\n---\n",
    "---\ntitle: \"Ratio: 3:1 # not a comment\"\ntags: [\"a,b\", \"42\"]\n---\nbody",
    "---\ntitle: Café ünïcödé 日本語\n---\n",
];

/// Pages people may write by hand, with the canonical text Fjord writes back.
const NORMALISED_PAGES: &[(&str, &str)] = &[
    (
        "---\ntitle: 'It''s here'   # quoted\ntags:\n  - a\n  - \"b\"\nlocked: false\n---\nx\n",
        "---\ntitle: It's here\ntags: [a, b]\n---\nx\n",
    ),
    (
        "---\r\ntitle: T\r\nsensitivity: ~\r\n---\r\nline\r\n",
        "---\ntitle: T\n---\nline\r\n",
    ),
    ("---\n---\nempty frontmatter\n", "empty frontmatter\n"),
];

const SIDECAR: &str = "{\n  \"id\": \"01JDX5Z0000000000000000000\",\n  \"client\": \"phone\",\n  \"device_id\": \"p9x2ab\",\n  \"captured_at\": \"2026-11-30T19:00:00Z\",\n  \"original_name\": \"Scan 12.pdf\",\n  \"sensitivity\": \"internal\",\n  \"tags\": [\n    \"receipts\"\n  ]\n}\n";

#[test]
fn canonical_pages_round_trip_exactly() {
    for text in CANONICAL_PAGES {
        let note = WikiNote::parse(text).unwrap();
        assert_eq!(note.to_markdown(), *text);
    }
}

#[test]
fn hand_written_pages_normalise() {
    for (input, expected) in NORMALISED_PAGES {
        let note = WikiNote::parse(input).unwrap();
        assert_eq!(note.to_markdown(), *expected);
        assert_eq!(WikiNote::parse(expected).unwrap(), note);
    }
}

#[test]
fn parsed_fields() {
    let note = WikiNote::parse(CANONICAL_PAGES[2]).unwrap();
    let fm = &note.frontmatter;
    assert_eq!(fm.title.as_deref(), Some("Yes"));
    assert_eq!(fm.sensitivity, Some(Sensitivity::Secret));
    assert!(fm.locked);
    assert_eq!(fm.extra, ["aliases:\n- One\n- Two", "# a comment"]);
}

#[test]
fn sidecar_round_trips_exactly() {
    let sidecar = RawSidecar::from_json(SIDECAR).unwrap();
    assert_eq!(sidecar.client, "phone");
    assert_eq!(sidecar.to_json_pretty(), SIDECAR);
}

#[test]
fn generated_ids_and_times_are_identical_across_targets() {
    assert_eq!(
        ulid_from_parts(1_796_065_200_000, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
        "01M8PX81W0041061050R3GG28A"
    );
    assert_eq!(device_id_from_random([3, 14, 15, 92, 65, 35]), "3efw13");
    assert_eq!(
        Timestamp::from_unix_seconds(1_796_065_200).as_str(),
        "2026-11-30T19:00:00Z"
    );
}
