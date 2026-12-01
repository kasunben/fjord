//! Incremental sync tests: only files whose blob OID changed are re-read.

mod common;

use std::fs;

use common::Vault;
use fjord_core::zone::Zone;

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|i| i.to_string()).collect()
}

#[test]
fn first_sync_indexes_zone_files_only() {
    let v = Vault::new();
    let mut index = v.index();
    let report = v.sync(&mut index);
    assert_eq!(
        report.added,
        s(&[
            "out/report.pdf",
            "stdin/cli/a.md",
            "wiki/c.md",
            "wiki/concepts/b.md"
        ])
    );
    assert!(report.updated.is_empty() && report.removed.is_empty());

    let doc = index.document("stdin/cli/a.md").unwrap().unwrap();
    assert_eq!(doc.zone, Zone::Raw);
    assert_eq!(doc.size, 5);
    assert_eq!(
        doc.sha256,
        "8ed3f6ad685b959ead7022518e1af76cd816f8e8ec7ccdda1ed4018e8f2223f8"
    );
    let oid = v.git.run("hash-object", ["stdin/cli/a.md"]).unwrap();
    assert_eq!(doc.blob_oid, oid.trim());
    assert_eq!(index.document("wiki/.gitkeep").unwrap(), None);
    assert_eq!(index.document("stdin/cli/a.md.meta.json").unwrap(), None);
}

#[test]
fn second_sync_reads_nothing() {
    let v = Vault::new();
    let mut index = v.index();
    v.sync(&mut index);
    let report = v.sync(&mut index);
    assert!(report.is_empty(), "{report:?}");
    assert_eq!(report.unchanged, 4);
}

#[test]
fn modifying_one_file_reindexes_only_that_file() {
    let v = Vault::new();
    let mut index = v.index();
    v.sync(&mut index);
    let before = index.documents().unwrap();

    v.write("wiki/c.md", "gamma, edited");
    let report = v.sync(&mut index);
    assert_eq!(report.updated, s(&["wiki/c.md"]));
    assert!(report.added.is_empty() && report.removed.is_empty());
    assert_eq!(report.unchanged, 3);

    let after = index.documents().unwrap();
    for (old, new) in before.iter().zip(&after) {
        if new.path == "wiki/c.md" {
            assert_ne!(old.blob_oid, new.blob_oid);
            assert_ne!(old.sha256, new.sha256);
        } else {
            assert_eq!(old, new, "{} must be untouched", new.path);
        }
    }
}

#[test]
fn adds_removes_and_renames() {
    let v = Vault::new();
    let mut index = v.index();
    v.sync(&mut index);

    v.write("wiki/new page.md", "new");
    fs::remove_file(v.root().join("out/report.pdf")).unwrap();
    fs::rename(
        v.root().join("wiki/concepts/b.md"),
        v.root().join("wiki/concepts/beta.md"),
    )
    .unwrap();
    let report = v.sync(&mut index);
    assert_eq!(
        report.added,
        s(&["wiki/concepts/beta.md", "wiki/new page.md"])
    );
    assert_eq!(report.removed, s(&["out/report.pdf", "wiki/concepts/b.md"]));
    assert!(report.updated.is_empty());
    assert_eq!(report.unchanged, 2);
}

#[test]
fn committing_a_change_needs_no_reindex() {
    let v = Vault::new();
    let mut index = v.index();
    v.write("wiki/c.md", "edited");
    v.sync(&mut index);
    v.git
        .commit_paths(&["wiki/c.md"], "edit", fjord_git::DEFAULT_WAIT)
        .unwrap();
    // Same content, now from Git's index instead of a fresh hash: same OID.
    assert!(v.sync(&mut index).is_empty());
}

#[test]
fn skips_dotfiles_and_ignored_files() {
    let v = Vault::new();
    v.write("wiki/.obsidian/workspace.json", "{}");
    v.write("wiki/draft.tmp", "x");
    v.write("raw/not-a-zone.md", "x");
    v.write("notes.md", "outside any zone");
    let mut index = v.index();
    let report = v.sync(&mut index);
    assert_eq!(report.added.len(), 4, "{:?}", report.added);
}

#[test]
fn duplicates_are_found_by_plaintext_hash() {
    let v = Vault::new();
    v.write("out/copy.md", "gamma");
    let mut index = v.index();
    v.sync(&mut index);
    assert_eq!(
        index.duplicates_of("wiki/c.md").unwrap(),
        s(&["out/copy.md"])
    );
    assert!(index.duplicates_of("stdin/cli/a.md").unwrap().is_empty());
}

#[test]
fn index_survives_reopen_and_rebuilds_on_schema_change() {
    let v = Vault::new();
    {
        let mut index = v.index();
        v.sync(&mut index);
    }
    let mut index = v.index();
    assert!(
        v.sync(&mut index).is_empty(),
        "reopened index is still current"
    );
    drop(index);

    let conn = rusqlite::Connection::open(v.root().join(fjord_index::INDEX_FILE)).unwrap();
    conn.execute(
        "UPDATE meta SET value = '0' WHERE key = 'schema_version'",
        [],
    )
    .unwrap();
    drop(conn);
    let mut index = v.index();
    assert_eq!(v.sync(&mut index).added.len(), 4, "old schema is rebuilt");
}

/// Fail if `word` is anywhere in the index database or its cache.
fn assert_not_on_disk(v: &Vault, word: &str) {
    for dir in [".fjord", fjord_index::CACHE_DIR] {
        for entry in fs::read_dir(v.root().join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let bytes = fs::read(&path).unwrap();
                assert!(
                    !bytes.windows(word.len()).any(|w| w == word.as_bytes()),
                    "{word} is still in {}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn a_page_turned_secret_leaves_nothing_in_the_index() {
    let v = Vault::new();
    // Other pages share the search index, so it is not simply emptied.
    v.write("wiki/c.md", &"quokka zyzzyva ".repeat(200));
    let mut index = v.index();
    v.sync(&mut index);
    v.write(
        "wiki/c.md",
        &format!("---\nsensitivity: secret\n---\n{}", "quokka ".repeat(200)),
    );
    v.sync(&mut index);
    assert_not_on_disk(&v, "zyzzyva");
}

#[test]
fn rebuilding_leaves_nothing_of_the_old_index_behind() {
    let v = Vault::new();
    // Enough text to fill pages that a rebuild does not need again.
    v.write("wiki/c.md", &"zyzzyva ".repeat(20_000));
    let mut index = v.index();
    v.sync(&mut index);
    drop(index);

    // An older version indexed text that must not be kept any more.
    v.write("wiki/c.md", "---\nsensitivity: secret\n---\n");
    let db = v.root().join(fjord_index::INDEX_FILE);
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE meta SET value = '3' WHERE key = 'schema_version'",
        [],
    )
    .unwrap();
    drop(conn);
    let mut index = v.index();
    v.sync(&mut index);
    assert_not_on_disk(&v, "zyzzyva");
}
