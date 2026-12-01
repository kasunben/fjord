//! `rebuild`: a new index from nothing, whatever state the old one is in.

mod common;

use std::fs;

use common::{Vault, assert_not_on_disk};
use fjord_core::ignore::IgnoreRules;
use fjord_index::{CACHE_DIR, INDEX_FILE, Index, IndexError, Rebuilt, SearchOptions, rebuild};

/// A way to damage the database file.
type Spoil = fn(Vec<u8>) -> Vec<u8>;

fn rebuilt(v: &Vault) -> Result<Rebuilt, IndexError> {
    let rules = IgnoreRules::parse(&fs::read_to_string(v.root().join(".fjordignore")).unwrap());
    rebuild(v.root(), v.git.clone(), &v.manifest, &rules)
}

fn paths(index: &Index) -> Vec<String> {
    let documents = index.documents().unwrap();
    documents.into_iter().map(|d| d.path).collect()
}

fn found(index: &Index, word: &str) -> Vec<String> {
    let hits = index.search(word, &SearchOptions::default()).unwrap();
    hits.into_iter().map(|h| h.path).collect()
}

const SEEDED: Rebuilt = Rebuilt {
    files: 4,
    searchable: 3,
};

#[test]
fn a_missing_index_is_built() {
    let v = Vault::new();
    assert_eq!(rebuilt(&v).unwrap(), SEEDED);
    assert_eq!(found(&v.index(), "gamma"), ["wiki/c.md"]);
}

#[test]
fn every_file_is_read_again() {
    let v = Vault::new();
    let mut index = v.index();
    v.sync(&mut index);
    let cached: Vec<_> = fs::read_dir(v.root().join(CACHE_DIR))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    for file in &cached {
        fs::write(file, "spoiled").unwrap();
    }
    assert_eq!(rebuilt(&v).unwrap(), SEEDED);
    for file in &cached {
        assert_ne!(fs::read_to_string(file).unwrap(), "spoiled");
    }
    // An index opened before the rebuild sees the new one.
    assert_eq!(found(&index, "gamma"), ["wiki/c.md"]);
}

#[test]
fn what_is_gone_is_dropped_and_what_is_new_is_found() {
    let v = Vault::new();
    v.sync(&mut v.index());
    fs::remove_file(v.root().join("wiki/c.md")).unwrap();
    v.write("wiki/d.md", "delta");
    assert_eq!(rebuilt(&v).unwrap(), SEEDED);
    let index = v.index();
    assert_eq!(found(&index, "gamma"), [""; 0]);
    assert_eq!(found(&index, "delta"), ["wiki/d.md"]);
}

#[test]
fn a_damaged_database_is_replaced() {
    let v = Vault::new();
    // Many different words, so that the database has pages to spoil.
    let words: String = (0..20_000).map(|n| format!("w{n} ")).collect();
    v.write("wiki/long.md", &format!("narwhal {words}"));
    let db = v.root().join(INDEX_FILE);
    let damage: [(&str, Spoil); 3] = [
        ("not a database", |_| b"not a database".repeat(500)),
        ("cut short", |bytes| bytes[..bytes.len() / 2].to_vec()),
        ("a spoiled page", |mut bytes| {
            bytes[4096..8192].fill(0x5a);
            bytes
        }),
    ];
    for (name, spoil) in damage {
        v.sync(&mut v.index());
        let bytes = fs::read(&db).unwrap();
        assert!(bytes.len() > 8192, "{name}: {} bytes", bytes.len());
        fs::write(&db, spoil(bytes)).unwrap();

        let report = rebuilt(&v).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(report.files, 5, "{name}");
        let mut index = v.index();
        assert_eq!(found(&index, "narwhal"), ["wiki/long.md"], "{name}");
        assert!(v.sync(&mut index).is_empty(), "{name}");
    }
}

#[cfg(unix)]
#[test]
fn a_rebuild_that_fails_leaves_the_old_index() {
    use std::os::unix::fs::PermissionsExt;

    let v = Vault::new();
    let mut index = v.index();
    v.sync(&mut index);
    let before = paths(&index);
    v.write("wiki/d.md", "delta");
    // Writing the cache fails part-way through the rebuild.
    let set = |mode| {
        for entry in fs::read_dir(v.root().join(CACHE_DIR)).unwrap() {
            let path = entry.unwrap().path();
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    set(0o400);
    assert!(matches!(rebuilt(&v), Err(IndexError::Io { .. })));
    set(0o600);
    assert_eq!(paths(&index), before);
    assert_eq!(found(&index, "gamma"), ["wiki/c.md"]);
}

#[test]
fn text_that_may_no_longer_be_kept_is_gone() {
    let v = Vault::new();
    v.write("wiki/c.md", &"zyzzyva ".repeat(20_000));
    v.sync(&mut v.index());
    v.write("wiki/c.md", "---\nsensitivity: secret\n---\nzyzzyva\n");
    assert_eq!(rebuilt(&v).unwrap().searchable, 2);
    assert_not_on_disk(&v, "zyzzyva");
}
