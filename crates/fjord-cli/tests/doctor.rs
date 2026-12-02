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
        "labels",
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
        !names.contains(&"repository") && !names.contains(&"labels"),
        "Git-based checks are skipped: {names:?}"
    );
}

fn write(vault: &Path, path: &str, bytes: &[u8]) {
    let full = vault.join(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, bytes).unwrap();
}

/// The message of the named check.
fn message<'a>(report: &'a Value, name: &str) -> &'a str {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == name)
        .unwrap_or_else(|| panic!("no {name} check in {report:#}"))["message"]
        .as_str()
        .unwrap()
}

#[test]
fn files_hidden_by_unreadable_labels_are_named() {
    let (_tmp, vault) = vault();
    let sidecar = |level: &str| {
        format!(
            "{{\"id\":\"01JDX5Z0000000000000000000\",\"client\":\"cli\",\"device_id\":\"k7f3ab\",\"captured_at\":\"2026-11-30T19:00:00Z\",\"sensitivity\":\"{level}\"}}"
        )
    };
    let files: [(&str, &[u8]); 8] = [
        ("raw/cli/scan.pdf", b"zyzzyva"),
        (
            "wiki/dated.md",
            b"---\ncreated: 2024-01-01\nsensitivity: secret\n---\nzyzzyva\n",
        ),
        ("wiki/key.md", b"---\nSensitivity: secret\n---\nzyzzyva\n"),
        ("wiki/wide.md", b"\xff\xfez\0"),
        // Secret on purpose, harmlessly broken, or ignored: not named.
        ("wiki/meant.md", b"---\nsensitivity: secret\n---\nzyzzyva\n"),
        (
            "wiki/harmless.md",
            b"---\ncreated: 2024-01-01\n---\nzyzzyva\n",
        ),
        (
            "raw/cli/meant.md",
            b"---\ntags: one\nsensitivity: secret\n---\n",
        ),
        ("wiki/.draft.md", b"---\nSensitivity: secret\n---\n"),
    ];
    for (path, bytes) in files {
        write(&vault, path, bytes);
    }
    write(&vault, "raw/cli/scan.pdf.meta.json", b"{ \"zyzzyva\"");
    write(
        &vault,
        "raw/cli/meant.md.meta.json",
        sidecar("secret").as_bytes(),
    );

    let (out, report) = doctor(&vault);
    assert_eq!(out.status.code(), Some(0), "a hidden file is a warning");
    assert_eq!(report["ok"], true);
    let lines: Vec<&str> = message(&report, "labels").lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "raw/cli/scan.pdf (its sidecar cannot be read)",
            "wiki/dated.md (frontmatter cannot be read at line 2)",
            "wiki/key.md (the sensitivity key is spelled differently)",
            "wiki/wide.md (saved as UTF-16)",
        ]
    );
    assert!(message(&report, "labels").starts_with("4 file(s)"));
    for fix in ["git log -p", "`sensitivity:`", "as UTF-8"] {
        assert_problem(&report, "labels", "warn", fix);
    }
    let (_, fix) = check(&report, "labels");
    assert!(
        !fix.unwrap().contains("capture a corrected copy"),
        "{fix:?}"
    );
    // Nothing from inside a file is printed, and nothing is indexed.
    let printed = String::from_utf8(out.stdout).unwrap();
    assert!(!printed.contains("zyzzyva"), "{printed}");
    assert!(!vault.join(".fjord/index.db").exists());

    let text = fjord_cmd(&["--vault", vault.to_str().unwrap(), "doctor"])
        .output()
        .unwrap();
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("! labels       4 file(s)"), "{text}");
    assert!(
        text.contains("\n               wiki/key.md (the sensitivity key"),
        "{text}"
    );
}

#[test]
fn a_long_list_of_hidden_files_is_cut_unless_verbose() {
    let (_tmp, vault) = vault();
    for n in 0..13 {
        write(
            &vault,
            &format!("raw/cli/{n:02}.md"),
            b"---\nSensitivity: secret\n---\n",
        );
    }
    let (_, report) = doctor(&vault);
    let text = message(&report, "labels");
    assert!(text.starts_with("13 file(s)"), "{text}");
    assert!(text.contains("raw/cli/09.md") && !text.contains("raw/cli/10.md"));
    assert!(text.ends_with("and 3 more; run fjord doctor --verbose to name them all"));
    // Raw files are write-once, so the fix is another capture.
    assert_problem(&report, "labels", "warn", "capture a corrected copy");

    let out = fjord_cmd(&["--vault", vault.to_str().unwrap(), "-v", "doctor"])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("raw/cli/12.md"), "{text}");
    assert!(!text.contains("more; run"), "{text}");
}

#[test]
fn doctor_leaves_gits_index_alone() {
    let (_tmp, vault) = vault();
    // A tracked file with a new time makes `git status` want to rewrite the
    // index, taking the lock a running capture needs.
    fs::File::options()
        .write(true)
        .open(vault.join("fjord.json"))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .unwrap();
    let index = vault.join(".git/index");
    let before = fs::read(&index).unwrap();
    let (_, report) = doctor(&vault);
    assert_eq!(check(&report, "labels").0, "ok");
    assert!(
        fs::read(&index).unwrap() == before,
        "the index was rewritten"
    );
}

#[test]
fn a_raw_file_is_no_longer_named_once_its_sidecar_says_secret() {
    let (_tmp, vault) = vault();
    let sidecar = |level: &str| {
        format!(
            "{{\"id\":\"01JDX5Z0000000000000000000\",\"client\":\"cli\",\"device_id\":\"k7f3ab\",\"captured_at\":\"2026-11-30T19:00:00Z\",\"sensitivity\":\"{level}\"}}"
        )
    };
    write(&vault, "raw/cli/a.md", b"---\nSensitivity: secret\n---\n");
    write(
        &vault,
        "raw/cli/a.md.meta.json",
        sidecar("private").as_bytes(),
    );
    let (_, report) = doctor(&vault);
    assert_problem(&report, "labels", "warn", "set `sensitivity` to `secret`");

    write(
        &vault,
        "raw/cli/a.md.meta.json",
        sidecar("secret").as_bytes(),
    );
    let (_, report) = doctor(&vault);
    assert_eq!(check(&report, "labels").0, "ok", "{report:#}");
}
