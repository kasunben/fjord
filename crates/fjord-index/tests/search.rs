//! Keyword search tests: ranked hits across all three zones.

mod common;

use std::fs;

use common::Vault;
use fjord_core::{access::Sensitivity, zone::Zone};
use fjord_index::{CACHE_DIR, Hit, Index, SearchOptions};

/// The common vault plus pages about fjords in every zone.
fn fjord_vault() -> (Vault, Index) {
    let v = Vault::new();
    v.write(
        "wiki/concepts/fjords.md",
        "---\ntitle: Fjords of Norway\ntags: [geography]\n---\n# Fjords\nA fjord is a long, narrow inlet carved by glaciers.\n",
    );
    v.write(
        "wiki/journal/trip.md",
        "# Bergen trip\nWe took a ferry and saw one fjord from the deck.\n",
    );
    v.write(
        "stdin/cli/clip.txt",
        "Clipped article: glaciers carved every fjord here.",
    );
    v.write(
        "stdin/cli/clip.txt.meta.json",
        "{\"id\":\"01JDX5Z0000000000000000000\",\"client\":\"cli\",\"device_id\":\"k7f3ab\",\"captured_at\":\"2026-11-30T19:00:00Z\",\"original_name\":\"Glacier Article.txt\",\"tags\":[\"clips\"]}",
    );
    v.write(
        "out/itinerary.json",
        "{\"title\":\"Fjord cruise\",\"days\":[{\"stop\":\"Geiranger fjord\"}]}",
    );
    v.write("out/brochure.pdf", "%PDF fjord fjord fjord");
    let mut index = v.index();
    v.sync(&mut index);
    (v, index)
}

fn paths(hits: &[Hit]) -> Vec<&str> {
    hits.iter().map(|h| h.path.as_str()).collect()
}

#[test]
fn ranked_hits_across_all_three_zones() {
    let (_v, index) = fjord_vault();
    let hits = index.search("fjord", &SearchOptions::default()).unwrap();
    let zones: Vec<Zone> = hits.iter().map(|h| h.zone).collect();
    for zone in Zone::ALL {
        assert!(zones.contains(&zone), "no {zone} hit in {:?}", paths(&hits));
    }
    // Every hit with the word in its title outranks every body-only hit.
    let in_title: Vec<bool> = hits
        .iter()
        .map(|h| h.title.to_lowercase().contains("fjord"))
        .collect();
    assert!(in_title[0], "{hits:#?}");
    assert!(
        in_title.windows(2).all(|w| w[0] || !w[1]),
        "a body-only hit outranks a title hit: {hits:#?}"
    );
    assert!(hits.iter().any(|h| h.title == "Fjords of Norway"));
    for pair in hits.windows(2) {
        assert!(pair[0].score >= pair[1].score, "not ranked: {hits:#?}");
    }
    // PDFs are not readable yet, so they are not search results.
    assert!(!paths(&hits).contains(&"out/brochure.pdf"));
}

#[test]
fn snippets_mark_matches() {
    let (_v, index) = fjord_vault();
    let hits = index.search("ferry", &SearchOptions::default()).unwrap();
    assert_eq!(paths(&hits), ["wiki/journal/trip.md"]);
    assert!(hits[0].snippet.contains("[ferry]"), "{}", hits[0].snippet);
}

#[test]
fn every_word_must_match_and_the_last_is_a_prefix() {
    let (_v, index) = fjord_vault();
    let hits = index
        .search("glaciers carv", &SearchOptions::default())
        .unwrap();
    assert_eq!(
        paths(&hits).len(),
        2,
        "fjords.md and clip.txt mention both: {:?}",
        paths(&hits)
    );
    assert!(
        index
            .search("glaciers ferry", &SearchOptions::default())
            .unwrap()
            .is_empty()
    );
    // Accents are folded.
    assert!(
        !index
            .search("fjörd", &SearchOptions::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn sidecar_title_and_tags_are_searchable() {
    let (_v, index) = fjord_vault();
    let hits = index.search("clips", &SearchOptions::default()).unwrap();
    assert_eq!(paths(&hits), ["stdin/cli/clip.txt"]);
    assert_eq!(hits[0].title, "Glacier Article");
}

#[test]
fn json_keys_and_values_are_searchable() {
    let (_v, index) = fjord_vault();
    let hits = index
        .search("geiranger", &SearchOptions::default())
        .unwrap();
    assert_eq!(paths(&hits), ["out/itinerary.json"]);
}

#[test]
fn zone_filter_and_limit() {
    let (_v, index) = fjord_vault();
    let wiki_only = SearchOptions {
        zones: vec![Zone::Wiki],
        ..SearchOptions::default()
    };
    let hits = index.search("fjord", &wiki_only).unwrap();
    assert!(
        hits.iter().all(|h| h.zone == Zone::Wiki),
        "{:?}",
        paths(&hits)
    );
    assert_eq!(hits.len(), 2);
    let one = SearchOptions {
        limit: 1,
        ..SearchOptions::default()
    };
    assert_eq!(index.search("fjord", &one).unwrap().len(), 1);
}

#[test]
fn hostile_query_syntax_is_just_text() {
    let (_v, index) = fjord_vault();
    for q in [
        "\"",
        "fjord OR",
        "NEAR(fjord glacier)",
        "title:fjord",
        "*",
        "fjord -ferry",
        "^fjord",
    ] {
        index
            .search(q, &SearchOptions::default())
            .unwrap_or_else(|e| panic!("{q:?} broke the query: {e}"));
    }
    assert!(
        index
            .search("   ", &SearchOptions::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn secret_notes_are_never_indexed() {
    let (v, mut index) = fjord_vault();
    let secret = "---\nsensitivity: secret\n---\n# Bank\nfjord account number 1234\n";
    v.write("wiki/bank.md", secret);
    v.sync(&mut index);

    assert!(
        !paths(&index.search("bank", &SearchOptions::default()).unwrap()).contains(&"wiki/bank.md")
    );
    assert!(
        !paths(&index.search("fjord", &SearchOptions::default()).unwrap())
            .contains(&"wiki/bank.md")
    );
    let doc = index.document("wiki/bank.md").unwrap().unwrap();
    assert_eq!(doc.sensitivity, Sensitivity::Secret);
    assert!(!doc.searchable);
    assert_eq!(doc.title, None, "no text from a secret note is stored");
    let cached = fs::read_dir(v.root().join(CACHE_DIR)).unwrap();
    for entry in cached {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(
            !text.contains("account number"),
            "secret text reached the cache"
        );
    }
}

#[test]
fn changing_a_sidecar_reindexes_its_raw_file() {
    let (v, mut index) = fjord_vault();
    v.write(
        "stdin/cli/clip.txt.meta.json",
        "{\"id\":\"01JDX5Z0000000000000000000\",\"client\":\"cli\",\"device_id\":\"k7f3ab\",\"captured_at\":\"2026-11-30T19:00:00Z\",\"tags\":[\"research\"]}",
    );
    let report = v.sync(&mut index);
    assert_eq!(report.updated, ["stdin/cli/clip.txt"]);
    assert_eq!(
        paths(&index.search("research", &SearchOptions::default()).unwrap()),
        ["stdin/cli/clip.txt"]
    );
    assert!(
        index
            .search("clips", &SearchOptions::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn edits_and_deletes_update_search_and_cache() {
    let (v, mut index) = fjord_vault();
    v.write(
        "wiki/journal/trip.md",
        "# Bergen trip\nWe took a train instead.\n",
    );
    fs::remove_file(v.root().join("out/itinerary.json")).unwrap();
    v.sync(&mut index);
    assert!(
        index
            .search("ferry", &SearchOptions::default())
            .unwrap()
            .is_empty()
    );
    assert!(
        !index
            .search("train", &SearchOptions::default())
            .unwrap()
            .is_empty()
    );
    assert!(
        index
            .search("geiranger", &SearchOptions::default())
            .unwrap()
            .is_empty()
    );

    // One cache file per searchable document; stale ones are pruned.
    let searchable = index
        .documents()
        .unwrap()
        .iter()
        .filter(|d| d.searchable)
        .count();
    let cached = fs::read_dir(v.root().join(CACHE_DIR)).unwrap().count();
    assert_eq!(cached, searchable);
}
