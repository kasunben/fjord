//! Fixture tests for `fjord status` and `fjord log`, in text and JSON.
//!
//! The fixture vault has custom raw/out folders, three captures, a local
//! bare remote with an upstream (one commit not pushed) and one
//! uncommitted wiki page. Values that change per run (paths, ids, the
//! device name and dates) are replaced with placeholders before comparing.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use fjord_core::manifest::Manifest;

fn fjord(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fjord"))
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("FJORD_VAULT")
        .output()
        .expect("run fjord")
}

fn ok(args: &[&str]) -> String {
    let out = fjord(args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
}

struct Fixture {
    _tmp: tempfile::TempDir,
    vault: PathBuf,
    remote: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("vault");
        let remote = tmp.path().join("remote.git");
        git(
            tmp.path(),
            &["init", "--quiet", "--bare", remote.to_str().unwrap()],
        );
        ok(&[
            "-q",
            "init",
            vault.to_str().unwrap(),
            "--raw-dir",
            "stdin",
            "--out-dir",
            "stdout",
            "--remote",
            remote.to_str().unwrap(),
        ]);
        let v = vault.to_str().unwrap();
        ok(&["-q", "--vault", v, "capture", "--text", "one"]);
        ok(&["-q", "--vault", v, "capture", "--text", "two"]);
        git(&vault, &["push", "--quiet", "-u", "origin", "main"]);
        ok(&["-q", "--vault", v, "capture", "--text", "three"]);
        fs::write(vault.join("wiki/page.md"), "# Draft\n").unwrap();
        fs::write(vault.join("wiki/.DS_Store"), "").unwrap();
        Self {
            _tmp: tmp,
            vault,
            remote,
        }
    }

    fn v(&self) -> &str {
        self.vault.to_str().unwrap()
    }

    /// Replace per-run values with placeholders.
    fn normalise(&self, text: &str) -> String {
        let m = Manifest::from_json(&fs::read_to_string(self.vault.join("fjord.json")).unwrap())
            .unwrap();
        text.replace(self.remote.to_str().unwrap(), "<REMOTE>")
            .replace(self.v(), "<VAULT>")
            .replace(&m.vault_id, "<VAULT_ID>")
            .replace(&m.devices[0].device_id, "<DEVICE_ID>")
            .replace(&m.devices[0].name, "<DEVICE>")
    }
}

#[test]
fn status_text() {
    let f = Fixture::new();
    let text = f.normalise(&ok(&["--vault", f.v(), "status"]));
    assert_eq!(
        text,
        "Vault    <VAULT> (main)\n\
         Device   <DEVICE> (<DEVICE_ID>)\n\
         Zones    raw 3 files in stdin/ · wiki 1 file · out 0 files in stdout/\n\
         Changes  1 change not committed\n\
         Remote   origin (<REMOTE>) · 1 commit not pushed\n"
    );
}

#[test]
fn status_verbose_lists_changes() {
    let f = Fixture::new();
    let text = ok(&["--vault", f.v(), "-v", "status"]);
    assert!(text.contains("\n         wiki/page.md\n"), "{text}");
}

#[test]
fn status_json() {
    let f = Fixture::new();
    let json = f.normalise(&ok(&["--vault", f.v(), "--json", "status"]));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let expected = serde_json::json!({
        "vault": "<VAULT>",
        "vault_id": "<VAULT_ID>",
        "branch": "main",
        "device": { "device_id": "<DEVICE_ID>", "name": "<DEVICE>" },
        "zones": {
            "raw": { "folder": "stdin", "files": 3 },
            "wiki": { "folder": "wiki", "files": 1 },
            "out": { "folder": "stdout", "files": 0 }
        },
        "uncommitted": 1,
        "uncommitted_paths": ["wiki/page.md"],
        "remote": { "name": "origin", "url": "<REMOTE>", "upstream": "origin/main" },
        "unpushed": 1
    });
    assert_eq!(value, expected);
    // Field order is stable for people reading the JSON.
    let keys: Vec<&str> = json
        .lines()
        .filter(|l| l.starts_with("  \""))
        .map(|l| l.trim().split('"').nth(1).unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "vault",
            "vault_id",
            "branch",
            "device",
            "zones",
            "uncommitted",
            "uncommitted_paths",
            "remote",
            "unpushed"
        ]
    );
}

#[test]
fn status_without_remote_or_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("v");
    ok(&["-q", "init", vault.to_str().unwrap()]);
    let text = ok(&["--vault", vault.to_str().unwrap(), "status"]);
    assert!(text.contains("Changes  nothing uncommitted\n"), "{text}");
    assert!(text.contains("Remote   none\n"), "{text}");
    assert!(
        text.contains("Zones    raw 0 files · wiki 0 files · out 0 files\n"),
        "{text}"
    );
    let json: serde_json::Value = serde_json::from_str(&ok(&[
        "--vault",
        vault.to_str().unwrap(),
        "--json",
        "status",
    ]))
    .unwrap();
    assert_eq!(json["remote"], serde_json::Value::Null);
    assert_eq!(json["unpushed"], serde_json::Value::Null);
    assert_eq!(json["uncommitted_paths"], serde_json::json!([]));
}

#[test]
fn log_text_and_json() {
    let f = Fixture::new();
    let text = ok(&["--vault", f.v(), "log"]);
    let subjects: Vec<&str> = text
        .lines()
        .map(|l| l.rsplit("  ").next().unwrap())
        .collect();
    assert_eq!(
        subjects,
        [
            "fjord: capture 1 item",
            "fjord: capture 1 item",
            "fjord: capture 1 item",
            "fjord: create vault"
        ]
    );
    let first = text.lines().next().unwrap();
    let parts: Vec<&str> = first.split("  ").collect();
    assert_eq!(parts[0].len(), 7, "short commit id: {first}");
    assert_eq!(parts[1].len(), 16, "YYYY-MM-DD HH:MM: {first}");
    assert_eq!(parts[2], "Fjord");

    let json: serde_json::Value =
        serde_json::from_str(&ok(&["--vault", f.v(), "--json", "log", "--limit", "2"])).unwrap();
    let entries = json.as_array().unwrap();
    assert_eq!(entries.len(), 2);
    for e in entries {
        let keys: Vec<&String> = e.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 4);
        assert_eq!(e["commit"].as_str().unwrap().len(), 40);
        assert_eq!(e["author"], "Fjord");
        assert_eq!(e["message"], "fjord: capture 1 item");
        assert!(fjord_core::time::Timestamp::parse(e["date"].as_str().unwrap()).is_ok());
    }
}

#[test]
fn log_limit_zero_is_a_usage_error() {
    let f = Fixture::new();
    assert_eq!(
        fjord(&["--vault", f.v(), "log", "--limit", "0"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn quiet_and_verbose_conflict() {
    assert_eq!(fjord(&["-q", "-v", "status"]).status.code(), Some(2));
}

#[test]
fn status_leaves_gits_index_alone() {
    let f = Fixture::new();
    // A tracked file with a new time makes `git status` want to rewrite the
    // index, taking the lock a commit needs.
    fs::File::options()
        .write(true)
        .open(f.vault.join("fjord.json"))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
        .unwrap();
    let index = f.vault.join(".git/index");
    let before = fs::read(&index).unwrap();
    ok(&["--vault", f.v(), "status"]);
    assert!(
        fs::read(&index).unwrap() == before,
        "the index was rewritten"
    );
}
