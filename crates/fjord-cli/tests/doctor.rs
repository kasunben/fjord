//! Tests for `fjord doctor`: a healthy vault passes, and each way of
//! breaking a fixture vault is reported by the right check with a fix.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

use serde_json::Value;

fn fjord_cmd(args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fjord"));
    cmd.args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("FJORD_VAULT");
    cmd
}

fn vault() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("v");
    let out = fjord_cmd(&["-q", "init", vault.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    (tmp, vault)
}

fn doctor(vault: &Path) -> (Output, Value) {
    let out = fjord_cmd(&["--vault", vault.to_str().unwrap(), "--json", "doctor"])
        .output()
        .unwrap();
    let json = serde_json::from_slice(&out.stdout).expect("doctor prints JSON");
    (out, json)
}

/// The named check's (status, fix).
fn check<'a>(report: &'a Value, name: &str) -> (&'a str, Option<&'a str>) {
    let c = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == name)
        .unwrap_or_else(|| panic!("no {name} check in {report:#}"));
    (c["status"].as_str().unwrap(), c["fix"].as_str())
}

fn assert_problem(report: &Value, name: &str, status: &str, fix_contains: &str) {
    let (got, fix) = check(report, name);
    assert_eq!(got, status, "{name}: {report:#}");
    let fix = fix.unwrap_or_else(|| panic!("{name} has no fix"));
    assert!(fix.contains(fix_contains), "{name} fix: {fix}");
}

#[test]
fn healthy_vault_passes() {
    let (_tmp, vault) = vault();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(report["ok"], true);
    for name in [
        "git",
        "vault",
        "manifest",
        "repository",
        "local-state",
        "zones",
        "device",
        "lock",
    ] {
        assert_eq!(check(&report, name).0, "ok", "{name}");
    }
    // Tests run without a Git identity, which is only a warning.
    assert_problem(&report, "identity", "warn", "git config --global user.name");
}

#[test]
fn text_report_shows_marks_and_fixes() {
    let (_tmp, vault) = vault();
    fs::remove_dir_all(vault.join("out")).unwrap();
    let out = fjord_cmd(&["--vault", vault.to_str().unwrap(), "doctor"])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("✓ git"), "{text}");
    assert!(
        text.contains("! zones        missing zone folder(s): out/"),
        "{text}"
    );
    assert!(
        text.contains("Fix: Create them in the vault with: mkdir out"),
        "{text}"
    );
    assert!(text.contains("No problems, 2 warning(s)."), "{text}");
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn invalid_manifest() {
    let (_tmp, vault) = vault();
    let text = fs::read_to_string(vault.join("fjord.json"))
        .unwrap()
        .replace("\"max_file_mb\": 25", "\"max_file_mb\": 500");
    fs::write(vault.join("fjord.json"), text).unwrap();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(report["ok"], false);
    assert_problem(&report, "manifest", "fail", "git checkout -- fjord.json");
}

#[test]
fn unreadable_manifest_json() {
    let (_tmp, vault) = vault();
    fs::write(vault.join("fjord.json"), "{ not json").unwrap();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(1));
    assert_problem(&report, "manifest", "fail", "git checkout -- fjord.json");
}

#[test]
fn not_a_git_repository() {
    let (_tmp, vault) = vault();
    fs::remove_dir_all(vault.join(".git")).unwrap();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(1));
    assert_problem(&report, "repository", "fail", "git init");
}

#[test]
fn local_state_not_ignored() {
    let (_tmp, vault) = vault();
    fs::write(vault.join(".gitignore"), ".DS_Store\n").unwrap();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(1));
    assert_problem(&report, "local-state", "fail", "`.fjord/` to .gitignore");
}

#[test]
fn local_state_missing() {
    let (_tmp, vault) = vault();
    fs::remove_dir_all(vault.join(".fjord")).unwrap();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(1));
    assert_problem(&report, "local-state", "fail", "mkdir .fjord");
}

#[test]
fn missing_zone_folder_with_custom_name() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("v");
    assert!(
        fjord_cmd(&["-q", "init", vault.to_str().unwrap(), "--raw-dir", "stdin"])
            .output()
            .unwrap()
            .status
            .success()
    );
    fs::remove_dir_all(vault.join("stdin")).unwrap();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(0), "a missing folder is a warning");
    assert_problem(&report, "zones", "warn", "mkdir stdin");
}

#[test]
fn missing_device_file() {
    let (_tmp, vault) = vault();
    fs::remove_file(vault.join(".fjord/device.json")).unwrap();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(1));
    assert_problem(&report, "device", "fail", "Restore .fjord/device.json");
}

#[test]
fn device_not_listed() {
    let (_tmp, vault) = vault();
    fs::write(
        vault.join(".fjord/device.json"),
        "{\n  \"device_id\": \"zzzz99\"\n}\n",
    )
    .unwrap();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(0));
    assert_problem(&report, "device", "warn", "git log -p -- fjord.json");
}

#[test]
fn lock_held_by_another_process() {
    let (_tmp, vault) = vault();
    let _held = fjord_git::VaultLock::acquire(&vault, Duration::ZERO).unwrap();
    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(0));
    assert_problem(&report, "lock", "warn", "Wait for it to finish");
    let message = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == "lock")
        .unwrap()["message"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        message.contains(&format!("pid {}", std::process::id())),
        "{message}"
    );
}

#[test]
fn outside_a_vault() {
    let tmp = tempfile::tempdir().unwrap();
    let out = fjord_cmd(&["--json", "doctor"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_problem(&report, "vault", "fail", "fjord init");
    assert_eq!(
        report["checks"].as_array().unwrap().len(),
        2,
        "stops after the vault check"
    );
}

#[test]
fn git_not_installed() {
    let (_tmp, vault) = vault();
    let out = fjord_cmd(&["--vault", vault.to_str().unwrap(), "--json", "doctor"])
        .env("PATH", "")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_problem(&report, "git", "fail", "Install Git");
    let names: Vec<&str> = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["check"].as_str().unwrap())
        .collect();
    assert!(
        !names.contains(&"repository"),
        "Git-based checks are skipped: {names:?}"
    );
}
