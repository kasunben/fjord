//! Integration tests for `fjord init`, run against the built binary with Git
//! isolated from the user's global and system config.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use fjord_core::{manifest::Manifest, zone::Zone};

fn fjord(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fjord"))
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("run fjord")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn manifest(dir: &Path) -> Manifest {
    Manifest::from_json(&fs::read_to_string(dir.join("fjord.json")).unwrap()).unwrap()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn creates_default_vault_with_one_clean_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let out = fjord(&["init", vault.to_str().unwrap(), "--yes"]);
    assert!(out.status.success(), "{}", stderr(&out));

    let m = manifest(&vault);
    for zone in Zone::ALL {
        assert_eq!(m.paths.dir(zone), zone.as_str());
        assert!(vault.join(zone.as_str()).is_dir());
    }
    assert_eq!(m.devices.len(), 1);

    let device = fs::read_to_string(vault.join(".fjord/device.json")).unwrap();
    assert!(device.contains(&m.devices[0].device_id));

    assert_eq!(git(&vault, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(git(&vault, &["branch", "--show-current"]).trim(), "main");
    assert_eq!(git(&vault, &["status", "--porcelain"]), "");
    let tracked = git(&vault, &["ls-files"]);
    assert!(!tracked.contains(".fjord/"), "local state was committed");
    assert!(tracked.contains("fjord.json"));
}

#[test]
fn custom_zone_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let out = fjord(&[
        "init",
        vault.to_str().unwrap(),
        "--raw-dir",
        "stdin",
        "--out-dir",
        "stdout",
    ]);
    assert!(out.status.success(), "{}", stderr(&out));

    let m = manifest(&vault);
    assert_eq!(m.paths.dir(Zone::Raw), "stdin");
    assert_eq!(m.paths.dir(Zone::Wiki), "wiki");
    assert_eq!(m.paths.dir(Zone::Out), "stdout");
    assert!(vault.join("stdin").is_dir());
    assert!(vault.join("stdout").is_dir());
    assert!(!vault.join("raw").exists());
}

#[test]
fn records_remote_without_pushing() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let url = "git@example.com:me/notes.git";
    let out = fjord(&["init", vault.to_str().unwrap(), "--remote", url]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(git(&vault, &["remote", "get-url", "origin"]).trim(), url);
}

#[test]
fn refuses_non_empty_folder_and_leaves_it_alone() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("notes.txt"), "mine").unwrap();
    let out = fjord(&["init", tmp.path().to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("not empty"));
    let entries: Vec<_> = fs::read_dir(tmp.path()).unwrap().collect();
    assert_eq!(entries.len(), 1);
}

#[test]
fn refuses_existing_vault() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    assert!(fjord(&["init", vault.to_str().unwrap()]).status.success());
    let out = fjord(&["init", vault.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("already a Fjord vault"));
}

#[test]
fn tolerates_ds_store() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join(".DS_Store"), "").unwrap();
    let out = fjord(&["init", tmp.path().to_str().unwrap()]);
    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn invalid_folder_name_is_a_usage_error_and_creates_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let out = fjord(&["init", vault.to_str().unwrap(), "--raw-dir", "keys"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("paths.raw"));
    assert!(!vault.exists());
}

#[test]
fn same_folder_for_two_zones_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let out = fjord(&["init", vault.to_str().unwrap(), "--out-dir", "Wiki"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(!vault.exists());
}

#[test]
fn encrypt_is_not_available_yet() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let out = fjord(&["init", vault.to_str().unwrap(), "--encrypt"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("M2"));
    assert!(!vault.exists());
}

#[test]
fn unknown_flag_is_a_usage_error() {
    let out = fjord(&["init", "--bogus"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn vault_ids_are_unique() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    assert!(fjord(&["init", a.to_str().unwrap()]).status.success());
    assert!(fjord(&["init", b.to_str().unwrap()]).status.success());
    assert_ne!(manifest(&a).vault_id, manifest(&b).vault_id);
    assert_ne!(
        manifest(&a).devices[0].device_id,
        manifest(&b).devices[0].device_id
    );
}
