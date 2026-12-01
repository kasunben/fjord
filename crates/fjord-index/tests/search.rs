//! Keyword search tests: ranked hits across all three zones.

mod common;

use std::fs;

use common::Vault;
use fjord_core::{access::Sensitivity, time::Timestamp, zone::Zone};
use fjord_index::{CACHE_DIR, Filter, Hit, Index, SearchOptions};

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
        filter: Filter {
            zones: vec![Zone::Wiki],
            ..Filter::default()
        },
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
fn unreadable_secret_labels_keep_pages_out_of_the_index() {
    let (v, mut index) = fjord_vault();
    let pages = [
        ("wiki/marked.md", "\u{feff}---\nsensitivity: secret\n---\n"),
        ("wiki/typo.md", "---\nsensitivity: secrt\n---\n"),
        (
            "wiki/dated.md",
            "---\ncreated: 2024-01-01\nsensitivity: secret\n---\n",
        ),
        ("wiki/open.md", "---\nsensitivity: secret\n"),
        ("wiki/capital.md", "---\nSensitivity: secret\n---\n"),
    ];
    for (path, front) in pages {
        v.write(
            path,
            &format!("{front}# Bank\nfjord account number {path}\n"),
        );
    }
    v.sync(&mut index);

    let found = index.search("account", &SearchOptions::default()).unwrap();
    assert!(found.is_empty(), "{:?}", paths(&found));
    for (path, _) in pages {
        let doc = index.document(path).unwrap().unwrap();
        assert_eq!(doc.sensitivity, Sensitivity::Secret, "{path}");
        assert!(!doc.searchable, "{path}");
        assert_eq!(doc.title, None, "{path}");
    }
    for entry in fs::read_dir(v.root().join(CACHE_DIR)).unwrap() {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!text.contains("account number"), "{text}");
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

fn when(text: &str) -> i64 {
    Timestamp::parse(text).unwrap().unix_seconds()
}

fn filtered(index: &Index, filter: Filter) -> Vec<String> {
    let options = SearchOptions {
        filter,
        ..SearchOptions::default()
    };
    let mut found: Vec<String> = index
        .search("fjord", &options)
        .unwrap()
        .into_iter()
        .map(|h| h.path)
        .collect();
    found.sort();
    found
}

#[test]
fn filters_by_tag_type_folder_and_date() {
    let (v, mut index) = fjord_vault();
    v.write(
        "wiki/concepts/glacier.md",
        "---\ntype: concept\ntags: [geography, ice]\nupdated: 2027-03-01T12:00:00+02:00\n---\nEvery fjord had one.\n",
    );
    v.sync(&mut index);

    let tags = |tags: &[&str]| Filter {
        tags: tags.iter().map(|t| t.to_string()).collect(),
        ..Filter::default()
    };
    assert_eq!(
        filtered(&index, tags(&["geography"])),
        ["wiki/concepts/fjords.md", "wiki/concepts/glacier.md"]
    );
    assert_eq!(
        filtered(&index, tags(&["geography", "ice"])),
        ["wiki/concepts/glacier.md"]
    );
    // Sidecar tags count, and a tag matches whole, not as a prefix.
    assert_eq!(filtered(&index, tags(&["clips"])), ["stdin/cli/clip.txt"]);
    assert!(filtered(&index, tags(&["geo"])).is_empty());

    let concept = Filter {
        note_type: Some("concept".into()),
        ..Filter::default()
    };
    assert_eq!(filtered(&index, concept), ["wiki/concepts/glacier.md"]);

    let folder = Filter {
        folder: Some("wiki/concepts".into()),
        ..Filter::default()
    };
    assert_eq!(filtered(&index, folder).len(), 2);

    // The offset is applied: 12:00+02:00 is 10:00 UTC.
    let since = |text: &str| Filter {
        since: Some(when(text)),
        ..Filter::default()
    };
    assert_eq!(
        filtered(&index, since("2027-03-01T10:00:00Z")),
        ["wiki/concepts/glacier.md"]
    );
    assert!(filtered(&index, since("2027-03-01T10:00:01Z")).is_empty());
    // Undated documents never match a date condition.
    let until = Filter {
        until: Some(when("2026-12-31T00:00:00Z")),
        ..Filter::default()
    };
    assert_eq!(filtered(&index, until), ["stdin/cli/clip.txt"]);
}

#[test]
fn pages_through_hits_and_lists() {
    let (_v, index) = fjord_vault();
    let all = index.search("fjord", &SearchOptions::default()).unwrap();
    let second = SearchOptions {
        limit: 2,
        offset: 2,
        ..SearchOptions::default()
    };
    assert_eq!(index.search("fjord", &second).unwrap(), all[2..4]);

    let everything = index.list(&Filter::default(), 100, 0).unwrap();
    let paged = index.list(&Filter::default(), 3, 2).unwrap();
    assert_eq!(paged, everything[2..5]);
    let pdf = everything
        .iter()
        .find(|d| d.path == "out/brochure.pdf")
        .expect("unsearchable files are still listed");
    assert!(!pdf.searchable);
}

#[test]
fn documents_are_found_by_id() {
    let (_v, index) = fjord_vault();
    assert_eq!(
        index.paths_with_id("01JDX5Z0000000000000000000").unwrap(),
        ["stdin/cli/clip.txt"]
    );
    let doc = index.document("stdin/cli/clip.txt").unwrap().unwrap();
    assert_eq!(doc.tags, ["clips"]);
    assert_eq!(doc.date.as_deref(), Some("2026-11-30T19:00:00Z"));
}

#[test]
fn secret_rows_keep_no_text_metadata() {
    let (v, mut index) = fjord_vault();
    v.write(
        "wiki/bank.md",
        "---\nid: 01JDX6A1B2C3D4E5F6G7H8J9K0\ntype: account\nsensitivity: secret\ntags: [iban]\n---\nfjord\n",
    );
    v.sync(&mut index);
    let doc = index.document("wiki/bank.md").unwrap().unwrap();
    assert_eq!((doc.title, doc.note_type), (None, None));
    assert!(doc.tags.is_empty());
    assert_eq!(doc.id.as_deref(), Some("01JDX6A1B2C3D4E5F6G7H8J9K0"));
}

#[cfg(unix)]
#[test]
fn symlinks_are_never_followed() {
    use std::os::unix::fs::symlink;

    let (v, mut index) = fjord_vault();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("creds.md"), "hunter2 fjord").unwrap();
    // An untracked link, a tracked link and a linked folder.
    symlink(
        outside.path().join("creds.md"),
        v.root().join("wiki/untracked.md"),
    )
    .unwrap();
    symlink(
        outside.path().join("creds.md"),
        v.root().join("wiki/tracked.md"),
    )
    .unwrap();
    v.git
        .add(["wiki/tracked.md"], fjord_git::DEFAULT_WAIT)
        .unwrap();
    symlink(outside.path(), v.root().join("out/linked")).unwrap();
    v.sync(&mut index);

    assert!(
        index
            .search("hunter2", &SearchOptions::default())
            .unwrap()
            .is_empty()
    );
    for path in [
        "wiki/untracked.md",
        "wiki/tracked.md",
        "out/linked/creds.md",
        "out/linked",
    ] {
        assert!(index.document(path).unwrap().is_none(), "{path}");
    }
}

/// A readable sidecar saying `level`.
fn sidecar(level: &str) -> String {
    format!(
        "{{\"id\":\"01JDX5Z0000000000000000002\",\"client\":\"cli\",\"device_id\":\"k7f3ab\",\"captured_at\":\"2026-11-30T19:00:00Z\",\"sensitivity\":\"{level}\"}}"
    )
}

fn assert_hidden(index: &Index, path: &str) {
    let doc = index.document(path).unwrap().unwrap();
    assert_eq!(doc.sensitivity, Sensitivity::Secret, "{path}");
    assert!(!doc.searchable, "{path}");
    assert_eq!((doc.title, doc.id, doc.date), (None, None, None), "{path}");
    assert!(doc.tags.is_empty(), "{path}");
}

#[test]
fn raw_files_with_unreadable_sidecars_are_not_indexed() {
    let (v, mut index) = fjord_vault();
    let cut_short = sidecar("secret").replace('}', "");
    let new_field = sidecar("secret").replace('}', ",\"extra\":1}");
    let bad_level = sidecar("secrt");
    let bad_tag = sidecar("secret").replace('}', ",\"tags\":[\"two words\"]}");
    let merge = format!("<<<<<<< ours\n{}\n=======\n", sidecar("secret"));
    let sidecars: [(&str, &[u8]); 7] = [
        ("cut", cut_short.as_bytes()),
        ("field", new_field.as_bytes()),
        ("level", bad_level.as_bytes()),
        ("tag", bad_tag.as_bytes()),
        ("merge", merge.as_bytes()),
        ("bytes", b"\xff\xfe{"),
        ("empty", b""),
    ];
    // A text file claiming to be public, and a file Fjord cannot read.
    let content = |name: &str| format!("---\nsensitivity: public\n---\nzyzzyva {name}\n");
    let mut raw = Vec::new();
    for (name, bytes) in sidecars {
        for path in [
            format!("stdin/cli/{name}.md"),
            format!("stdin/cli/{name}.pdf"),
        ] {
            v.write(&path, &content(&path));
            fs::write(v.root().join(format!("{path}.meta.json")), bytes).unwrap();
            raw.push(path);
        }
    }
    v.write("stdin/cli/folder.md", &content("folder"));
    fs::create_dir(v.root().join("stdin/cli/folder.md.meta.json")).unwrap();
    raw.push("stdin/cli/folder.md".into());
    #[cfg(unix)]
    {
        v.write("stdin/cli/link.md", &content("link"));
        v.write("elsewhere.json", &sidecar("public"));
        std::os::unix::fs::symlink(
            v.root().join("elsewhere.json"),
            v.root().join("stdin/cli/link.md.meta.json"),
        )
        .unwrap();
        raw.push("stdin/cli/link.md".into());
    }
    v.sync(&mut index);

    let found = index.search("zyzzyva", &SearchOptions::default()).unwrap();
    assert!(found.is_empty(), "{:?}", paths(&found));
    for path in &raw {
        assert_hidden(&index, path);
    }
    for entry in fs::read_dir(v.root().join(CACHE_DIR)).unwrap() {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!text.contains("zyzzyva"), "{text}");
    }
}

#[test]
fn sidecar_changes_git_does_not_report_take_effect() {
    let (v, mut index) = fjord_vault();
    let level = |index: &Index, path: &str| index.document(path).unwrap().unwrap().sensitivity;
    v.write(".gitignore", ".fjord/\nstdin/cli/hidden.txt.meta.json\n");
    v.write("stdin/cli/hidden.txt", "zyzzyva");
    v.write("stdin/cli/hidden.txt.meta.json", &sidecar("secret"));
    v.write("stdin/cli/bare.txt", "quokka");
    v.sync(&mut index);
    // A sidecar Git ignores still labels its file.
    assert_eq!(level(&index, "stdin/cli/hidden.txt"), Sensitivity::Secret);
    // A file without a sidecar is unlabelled.
    assert_eq!(level(&index, "stdin/cli/bare.txt"), Sensitivity::Private);
    assert!(v.sync(&mut index).is_empty(), "nothing changed");

    v.write("stdin/cli/hidden.txt.meta.json", &sidecar("internal"));
    fs::create_dir(v.root().join("stdin/cli/bare.txt.meta.json")).unwrap();
    v.sync(&mut index);
    assert_eq!(level(&index, "stdin/cli/hidden.txt"), Sensitivity::Internal);
    assert_hidden(&index, "stdin/cli/bare.txt");

    fs::remove_dir(v.root().join("stdin/cli/bare.txt.meta.json")).unwrap();
    v.sync(&mut index);
    assert_eq!(level(&index, "stdin/cli/bare.txt"), Sensitivity::Private);
}

#[test]
fn a_name_too_long_to_have_a_sidecar_is_unlabelled() {
    let (v, mut index) = fjord_vault();
    let path = format!("stdin/cli/{}.txt", "n".repeat(246));
    v.write(&path, "zyzzyva");
    v.sync(&mut index);
    let found = index.search("zyzzyva", &SearchOptions::default()).unwrap();
    assert_eq!(paths(&found), [path.as_str()]);
}

/// A note of `words` filler words, with `inside` put after `before` of them.
fn padded(before: usize, inside: &str, after: usize) -> String {
    format!(
        "{}{inside} {}",
        "lorem ipsum ".repeat(before),
        "dolor sit ".repeat(after)
    )
}

fn sync_and_search(v: &Vault, query: &str) -> Vec<Hit> {
    let mut index = v.index();
    v.sync(&mut index);
    index.search(query, &SearchOptions::default()).unwrap()
}

/// The note's own first line is its title, which would be excerpted instead
/// of the body if it matched, so these notes start with one that does not.
const HEADING: &str = "# Notes\n\n";

#[test]
fn a_note_with_a_huge_number_of_matches_is_excerpted_quickly() {
    let v = Vault::new();
    // FTS5's own excerpt of the whole note takes minutes: its time grows with
    // the square of the matches. One-letter words are the densest text.
    v.write("wiki/pod.md", &format!("{HEADING}{}", "a ".repeat(200_000)));
    let mut index = v.index();
    v.sync(&mut index);
    let started = std::time::Instant::now();
    let hits = index.search("a", &SearchOptions::default()).unwrap();
    // About a tenth of a second in a debug build; pieces ten times larger
    // take about three.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    // The seeded note about "alpha" matches the prefix too, but ranks lower.
    assert_eq!(hits[0].path, "wiki/pod.md");
    assert!(
        hits[0].snippet.contains("[a] [a] [a]"),
        "{}",
        hits[0].snippet
    );
    // Searching leaves the index open for the next sync.
    v.sync(&mut index);
}

#[test]
fn a_dense_note_just_under_the_whole_note_limit_is_excerpted_quickly() {
    let v = Vault::new();
    v.write("wiki/dense.md", &format!("{HEADING}{}", "a ".repeat(2_000)));
    let mut index = v.index();
    v.sync(&mut index);
    let started = std::time::Instant::now();
    let hits = index.search("a", &SearchOptions::default()).unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    assert_eq!(hits[0].path, "wiki/dense.md");
    assert!(
        hits[0].snippet.contains("[a] [a] [a]"),
        "{}",
        hits[0].snippet
    );
}

#[test]
fn a_long_note_is_excerpted_around_its_first_match() {
    let v = Vault::new();
    // Past the first piece, so that the match is found in a later one.
    v.write("wiki/long.md", &padded(7_000, "the quokka sat down", 3_000));
    let hits = sync_and_search(&v, "quokka");
    assert_eq!(paths(&hits), ["wiki/long.md"]);
    let excerpt = &hits[0].snippet;
    assert!(excerpt.contains("[quokka] sat down"), "{excerpt}");
    assert!(excerpt.len() < 300, "{excerpt}");

    // Every word of the query, with accents folded, as in a short note.
    v.write("wiki/long.md", &padded(7_000, "the café quokka sat", 10));
    let hits = sync_and_search(&v, "cafe quok");
    assert!(
        hits[0].snippet.contains("[café] [quokka]"),
        "{}",
        hits[0].snippet
    );
}

#[test]
fn the_words_of_a_query_may_be_in_different_pieces_of_a_long_note() {
    let v = Vault::new();
    // No piece holds both words: the first piece with either is shown.
    let apart = format!(
        "{HEADING}glacier {}survey {}",
        "lorem ipsum ".repeat(5_000),
        "dolor sit ".repeat(100)
    );
    v.write("wiki/apart.md", &apart);
    let hits = sync_and_search(&v, "glacier survey");
    assert_eq!(paths(&hits), ["wiki/apart.md"]);
    assert!(hits[0].snippet.contains("[glacier]"), "{}", hits[0].snippet);

    // A piece with both is preferred, wherever it is.
    let together = format!(
        "{HEADING}glacier {}glacier survey {}",
        "lorem ipsum ".repeat(5_000),
        "dolor sit ".repeat(100)
    );
    v.write("wiki/apart.md", &together);
    let hits = sync_and_search(&v, "glacier survey");
    assert!(
        hits[0].snippet.contains("[glacier] [survey]"),
        "{}",
        hits[0].snippet
    );
}

#[test]
fn a_long_note_matching_in_its_title_is_excerpted_from_the_title() {
    let v = Vault::new();
    let body = padded(6_000, "end", 0);
    v.write(
        "wiki/handbook.md",
        &format!("---\ntitle: Narwhal handbook\n---\n{body}"),
    );
    let hits = sync_and_search(&v, "narwhal");
    assert_eq!(paths(&hits), ["wiki/handbook.md"]);
    assert!(
        hits[0].snippet.contains("[Narwhal] handbook"),
        "{}",
        hits[0].snippet
    );
}

#[test]
fn a_match_too_deep_in_a_long_note_shows_the_start_of_the_note() {
    let v = Vault::new();
    // More than the pieces tried, which together hold about a megabyte.
    v.write("wiki/deep.md", &padded(100_000, "quokka", 0));
    let hits = sync_and_search(&v, "quokka");
    assert_eq!(paths(&hits), ["wiki/deep.md"], "still a hit");
    let excerpt = &hits[0].snippet;
    assert!(excerpt.starts_with("lorem ipsum lorem"), "{excerpt}");
    assert!(
        excerpt.ends_with('…') && !excerpt.contains('['),
        "{excerpt}"
    );
}
