//! `fjord index rebuild`.

mod common;

use std::{fs, time::Duration};

use common::{command, fjord, stdout, vault};
use fjord_git::VaultLock;
use serde_json::{Value, json};

#[test]
fn rebuild_reports_what_the_index_holds() {
    let (_tmp, vault) = vault();
    fs::write(vault.join("wiki/a.md"), "narwhal").unwrap();
    fs::write(vault.join("out/b.pdf"), "%PDF").unwrap();
    let text = stdout(fjord(&vault, &["index", "rebuild"]));
    assert_eq!(
        text,
        "Rebuilt the search index: 2 files listed, 1 of them searchable.\n"
    );
    let report = stdout(fjord(&vault, &["index", "rebuild", "--json"]));
    let report: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report, json!({ "files": 2, "searchable": 1 }));
    assert_eq!(stdout(fjord(&vault, &["index", "rebuild", "-q"])), "");
}

#[test]
fn search_works_again_after_a_damaged_index_is_rebuilt() {
    let (_tmp, vault) = vault();
    fs::write(vault.join("wiki/a.md"), "narwhal").unwrap();
    stdout(fjord(&vault, &["search", "narwhal"]));
    fs::write(vault.join(".fjord/index.db"), "not a database".repeat(500)).unwrap();

    let broken = fjord(&vault, &["search", "narwhal"]);
    assert_eq!(broken.status.code(), Some(1), "{broken:?}");

    stdout(fjord(&vault, &["index", "rebuild"]));
    let found = stdout(fjord(&vault, &["search", "narwhal"]));
    assert!(found.starts_with("wiki/a.md  "), "{found}");
}

#[test]
fn rebuild_waits_for_other_writers_then_reports_busy() {
    let (_tmp, vault) = vault();
    let _held = VaultLock::acquire(&vault, Duration::from_secs(5)).unwrap();
    let out = command(&vault, &["index", "rebuild"])
        .env("FJORD_LOCK_WAIT_MS", "50")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4), "{out:?}");
    assert!(!vault.join(".fjord/index.db").exists(), "nothing built");
}

#[test]
fn index_needs_a_subcommand_and_a_vault() {
    let (tmp, vault) = vault();
    assert_eq!(fjord(&vault, &["index"]).status.code(), Some(2));
    let outside = fjord(tmp.path(), &["index", "rebuild"]);
    assert_eq!(outside.status.code(), Some(1), "{outside:?}");
}
