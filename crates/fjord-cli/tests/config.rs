//! Integration tests for `fjord config get|set`.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

fn fjord_cmd(args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fjord"));
    cmd.args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("FJORD_VAULT");
    cmd
}

fn fjord(vault: &Path, args: &[&str]) -> Output {
    let mut full = vec!["--vault", vault.to_str().unwrap()];
    full.extend_from_slice(args);
    fjord_cmd(&full).output().unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn vault() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("v");
    let out = fjord_cmd(&["-q", "init", vault.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    (tmp, vault)
}

fn commits(vault: &Path) -> String {
    let out = Command::new("git")
        .args(["rev-list", "--count", "HEAD"])
        .current_dir(vault)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn manifest_text(vault: &Path) -> String {
    fs::read_to_string(vault.join("fjord.json")).unwrap()
}

#[test]
fn get_shows_values_and_defaults() {
    let (_tmp, vault) = vault();
    assert_eq!(
        stdout(&fjord(&vault, &["config", "get", "raw.max_file_mb"])),
        "25\n"
    );
    assert_eq!(
        stdout(&fjord(&vault, &["config", "get", "git.branch"])),
        "main\n"
    );
    assert_eq!(
        stdout(&fjord(&vault, &["--json", "config", "get", "git.branch"])),
        "\"main\"\n"
    );
    let git: serde_json::Value =
        serde_json::from_str(&stdout(&fjord(&vault, &["config", "get", "git"]))).unwrap();
    assert_eq!(git["push_idle_seconds"], 60);
}

#[test]
fn get_missing_key_is_not_found() {
    let (_tmp, vault) = vault();
    for key in ["curator", "git.nope"] {
        let out = fjord(&vault, &["config", "get", key]);
        assert_eq!(out.status.code(), Some(5), "{key}: {}", stderr(&out));
        assert!(stderr(&out).contains("not set"));
    }
}

#[test]
fn set_changes_one_value_in_one_commit() {
    let (_tmp, vault) = vault();
    let out = fjord(&vault, &["config", "set", "git.push_idle_seconds", "120"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "Set git.push_idle_seconds = 120\n");
    assert_eq!(commits(&vault), "2");
    assert_eq!(
        stdout(&fjord(&vault, &["config", "get", "git.push_idle_seconds"])),
        "120\n"
    );
    let log = stdout(&fjord(&vault, &["log", "--limit", "1"]));
    assert!(log.contains("fjord: set git.push_idle_seconds"), "{log}");
    let status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&vault)
        .output()
        .unwrap();
    assert!(status.stdout.is_empty());
}

#[test]
fn unchanged_value_makes_no_commit() {
    let (_tmp, vault) = vault();
    let out = fjord(&vault, &["config", "set", "git.branch", "main"]);
    assert!(out.status.success());
    assert!(stdout(&out).contains("nothing changed"));
    assert_eq!(commits(&vault), "1");
}

#[test]
fn rejected_values_exit_2_and_leave_the_file_unchanged() {
    let (_tmp, vault) = vault();
    let before = manifest_text(&vault);
    for args in [
        ["raw.max_file_mb", "500"],
        ["raw.max_file_mb", "lots"],
        ["git.push_idle_seconds", "-1"],
        ["encryption.capture_default_sensitivity", "high"],
        ["git.typo", "1"],
        ["privacy.ner", "\"yes\""],
        ["paths.raw", "notes"],
        ["vault_id", "01JDX5W6Q8T2Z3N4M5P6R7S8T9"],
        ["devices.0.name", "Other"],
        ["encryption.enabled", "true"],
        ["raw..max_file_mb", "1"],
        ["raw.max_file_mb.x", "1"],
    ] {
        let out = fjord(&vault, &["config", "set", args[0], args[1]]);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
        assert_eq!(manifest_text(&vault), before, "{args:?} changed fjord.json");
    }
    assert_eq!(commits(&vault), "1");
}

#[test]
fn held_lock_exits_4_without_changing_anything() {
    let (_tmp, vault) = vault();
    let before = manifest_text(&vault);
    let _held = fjord_git::VaultLock::acquire(&vault, Duration::ZERO).unwrap();
    let out = fjord_cmd(&[
        "--vault",
        vault.to_str().unwrap(),
        "config",
        "set",
        "raw.max_file_mb",
        "50",
    ])
    .env("FJORD_LOCK_WAIT_MS", "100")
    .output()
    .unwrap();
    assert_eq!(out.status.code(), Some(4));
    assert_eq!(manifest_text(&vault), before);
}

#[cfg(unix)]
#[test]
fn git_failure_restores_the_file() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, vault) = vault();
    let before = manifest_text(&vault);
    let hook = vault.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let out = fjord(&vault, &["config", "set", "raw.max_file_mb", "50"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("restored"), "{}", stderr(&out));
    assert_eq!(manifest_text(&vault), before);
}

#[test]
fn a_stuck_git_lock_restores_the_file_and_exits_4() {
    let (_tmp, vault) = vault();
    let before = manifest_text(&vault);
    let index_lock = vault.join(".git/index.lock");
    fs::write(&index_lock, "").unwrap();
    let out = fjord_cmd(&[
        "--vault",
        vault.to_str().unwrap(),
        "config",
        "set",
        "raw.max_file_mb",
        "50",
    ])
    .env("FJORD_LOCK_WAIT_MS", "200")
    .output()
    .unwrap();
    assert_eq!(out.status.code(), Some(4), "{}", stderr(&out));
    assert!(stderr(&out).contains("restored"), "{}", stderr(&out));
    assert!(stderr(&out).contains("index.lock"), "{}", stderr(&out));
    assert_eq!(manifest_text(&vault), before);
}
