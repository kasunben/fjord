//! Integration tests for `fjord capture`, run against the built binary with
//! Git isolated from the user's config.

use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use fjord_core::{access::Sensitivity, sidecar::RawSidecar};

fn fjord_cmd(args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fjord"));
    cmd.args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("FJORD_VAULT");
    cmd
}

fn fjord(args: &[&str]) -> Output {
    fjord_cmd(args).output().expect("run fjord")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// A new vault in a temp folder; returns (tempdir guard, vault path).
fn vault() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let out = fjord(&["-q", "init", vault.to_str().unwrap()]);
    assert!(out.status.success(), "{}", stderr(&out));
    (tmp, vault)
}

/// Raw files (not sidecars, not .gitkeep) under `<vault>/raw/<client>`.
fn raw_files(vault: &Path, client: &str) -> Vec<PathBuf> {
    let dir = vault.join("raw").join(client);
    let mut files: Vec<PathBuf> = match fs::read_dir(&dir) {
        Ok(entries) => entries
            .map(|e| e.unwrap().path())
            .filter(|p| !p.to_string_lossy().ends_with(".meta.json"))
            .collect(),
        Err(_) => Vec::new(),
    };
    files.sort();
    files
}

fn sidecar_for(raw: &Path) -> RawSidecar {
    let text = fs::read_to_string(format!("{}.meta.json", raw.display())).unwrap();
    RawSidecar::from_json(&text).unwrap()
}

fn v(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn captures_a_file_with_sidecar() {
    let (tmp, vault) = vault();
    let src = tmp.path().join("Scan 12.PDF");
    fs::write(&src, b"%PDF-1.4 fake").unwrap();

    let out = fjord(&[
        "--vault",
        v(&vault),
        "capture",
        v(&src),
        "--tag",
        "receipts",
        "--sensitivity",
        "internal",
    ]);
    assert!(out.status.success(), "{}", stderr(&out));

    let files = raw_files(&vault, "cli");
    assert_eq!(files.len(), 1);
    let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.ends_with("-scan-12.pdf"), "{name}");
    assert_eq!(fs::read(&files[0]).unwrap(), b"%PDF-1.4 fake");

    let sidecar = sidecar_for(&files[0]);
    assert_eq!(sidecar.client, "cli");
    assert_eq!(sidecar.original_name.as_deref(), Some("Scan 12.PDF"));
    assert_eq!(sidecar.sensitivity, Some(Sensitivity::Internal));
    assert_eq!(sidecar.tags, ["receipts"]);
    assert!(name.contains(&sidecar.device_id));
}

#[test]
fn a_blank_file_name_still_gives_a_readable_sidecar() {
    let (tmp, vault) = vault();
    let src = tmp.path().join("   ");
    fs::write(&src, "hello").unwrap();
    let out = fjord(&[
        "--vault",
        v(&vault),
        "capture",
        v(&src),
        "--sensitivity",
        "internal",
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    let sidecar = sidecar_for(&raw_files(&vault, "cli")[0]);
    assert_eq!(sidecar.original_name, None);
    assert_eq!(sidecar.sensitivity, Some(Sensitivity::Internal));
}

#[test]
fn finds_vault_from_a_subfolder() {
    let (_tmp, vault) = vault();
    let out = fjord_cmd(&["capture", "--text", "hello"])
        .current_dir(vault.join("wiki"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let files = raw_files(&vault, "cli");
    assert_eq!(files.len(), 1);
    assert!(files[0].to_string_lossy().ends_with(".md"));
    assert_eq!(fs::read_to_string(&files[0]).unwrap(), "hello");
    assert_eq!(
        sidecar_for(&files[0]).sensitivity,
        Some(Sensitivity::Private)
    );
}

#[test]
fn stdin_text_and_binary() {
    let (_tmp, vault) = vault();
    for (bytes, ext) in [
        (&b"plain text\n"[..], ".txt"),
        (&[0xff, 0xfe, 0x00][..], ".bin"),
    ] {
        let mut child = fjord_cmd(&["--vault", v(&vault), "capture", "-", "--client", "phone"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(bytes).unwrap();
        assert!(child.wait().unwrap().success());
        let files = raw_files(&vault, "phone");
        let found = files
            .iter()
            .find(|p| p.to_string_lossy().ends_with(ext))
            .unwrap_or_else(|| panic!("no {ext} in {files:?}"));
        assert_eq!(fs::read(found).unwrap(), bytes);
        assert_eq!(sidecar_for(found).original_name, None);
    }
}

#[test]
fn concurrent_captures_never_collide_or_overwrite() {
    let (_tmp, vault) = vault();
    let children: Vec<_> = (0..8)
        .map(|i| {
            fjord_cmd(&[
                "--vault",
                v(&vault),
                "capture",
                "--text",
                &format!("note {i}"),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
        })
        .collect();
    for child in children {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
    }

    let files = raw_files(&vault, "cli");
    assert_eq!(files.len(), 8, "{files:?}");
    let contents: HashSet<String> = files
        .iter()
        .map(|f| fs::read_to_string(f).unwrap())
        .collect();
    let expected: HashSet<String> = (0..8).map(|i| format!("note {i}")).collect();
    assert_eq!(contents, expected);
    let ids: HashSet<String> = files.iter().map(|f| sidecar_for(f).id).collect();
    assert_eq!(ids.len(), 8);
}

#[test]
fn several_files_in_one_run_get_unique_names() {
    let (tmp, vault) = vault();
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(a.join("same.md"), "first").unwrap();
    fs::write(b.join("same.md"), "second").unwrap();

    let out = fjord(&[
        "--vault",
        v(&vault),
        "capture",
        v(&a.join("same.md")),
        v(&b.join("same.md")),
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    let files = raw_files(&vault, "cli");
    assert_eq!(files.len(), 2);
    let contents: HashSet<String> = files
        .iter()
        .map(|f| fs::read_to_string(f).unwrap())
        .collect();
    assert_eq!(contents, HashSet::from(["first".into(), "second".into()]));
}

#[test]
fn ignored_files_are_skipped() {
    let (tmp, vault) = vault();
    let junk = tmp.path().join("scratch.tmp");
    let keep = tmp.path().join("keep.md");
    fs::write(&junk, "x").unwrap();
    fs::write(&keep, "y").unwrap();
    let out = fjord(&["--vault", v(&vault), "capture", v(&junk), v(&keep)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("Skipped"));
    let files = raw_files(&vault, "cli");
    assert_eq!(files.len(), 1);
    assert!(files[0].to_string_lossy().ends_with("-keep.md"));
}

#[test]
fn excluded_client_folder_is_refused() {
    let (_tmp, vault) = vault();
    fs::write(vault.join(".fjordignore"), "raw/private/\n").unwrap();
    let out = fjord(&[
        "--vault",
        v(&vault),
        "capture",
        "--text",
        "x",
        "--client",
        "private",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains(".fjordignore"));
}

#[test]
fn size_limit_is_enforced_before_writing() {
    let (tmp, vault) = vault();
    let manifest = fs::read_to_string(vault.join("fjord.json"))
        .unwrap()
        .replace("\"max_file_mb\": 25", "\"max_file_mb\": 1");
    fs::write(vault.join("fjord.json"), manifest).unwrap();

    let small = tmp.path().join("small.txt");
    let big = tmp.path().join("big.bin");
    fs::write(&small, "ok").unwrap();
    fs::write(&big, vec![0u8; 1024 * 1024 + 1]).unwrap();

    let out = fjord(&["--vault", v(&vault), "capture", v(&small), v(&big)]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("1 MB limit"), "{}", stderr(&out));
    assert!(raw_files(&vault, "cli").is_empty(), "nothing is written");
}

#[test]
fn folders_and_missing_files_are_refused() {
    let (tmp, vault) = vault();
    let out = fjord(&["--vault", v(&vault), "capture", v(tmp.path())]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("is a folder"));

    let out = fjord(&[
        "--vault",
        v(&vault),
        "capture",
        v(&tmp.path().join("nope.md")),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(raw_files(&vault, "cli").is_empty());
}

#[test]
fn bad_flags_are_usage_errors() {
    let (_tmp, vault) = vault();
    for args in [
        vec!["capture"],
        vec!["capture", "--text", "x", "--client", "Phone"],
        vec!["capture", "--text", "x", "--sensitivity", "high"],
        vec!["capture", "--text", "x", "--tag", "two words"],
        vec!["capture", "-", "-"],
    ] {
        let mut full = vec!["--vault", v(&vault)];
        full.extend(args.iter().copied());
        let out = fjord(&full);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
    }
    assert!(raw_files(&vault, "cli").is_empty());
}

#[test]
fn outside_a_vault_is_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let out = fjord_cmd(&["capture", "--text", "x"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("not inside a Fjord vault"));
}

#[test]
fn fjord_vault_env_is_used() {
    let (_tmp, vault) = vault();
    let out = fjord_cmd(&["capture", "--text", "via env"])
        .env("FJORD_VAULT", &vault)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(raw_files(&vault, "cli").len(), 1);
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

#[test]
fn each_capture_is_one_commit_and_leaves_a_clean_tree() {
    let (_tmp, vault) = vault();
    let out = fjord(&["--vault", v(&vault), "capture", "--text", "hello"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(git(&vault, &["rev-list", "--count", "HEAD"]).trim(), "2");
    assert_eq!(
        git(&vault, &["log", "-1", "--format=%s"]).trim(),
        "fjord: capture 1 item"
    );
    let files = git(&vault, &["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(files.lines().count(), 2, "raw file and sidecar: {files}");
    assert_eq!(git(&vault, &["status", "--porcelain"]), "");
}

#[test]
fn concurrent_captures_each_commit() {
    let (_tmp, vault) = vault();
    let children: Vec<_> = (0..8)
        .map(|i| {
            fjord_cmd(&["--vault", v(&vault), "capture", "--text", &format!("c{i}")])
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
    }
    assert_eq!(git(&vault, &["rev-list", "--count", "HEAD"]).trim(), "9");
    assert_eq!(git(&vault, &["status", "--porcelain"]), "");
}

#[test]
fn held_lock_fails_with_exit_code_4_and_writes_nothing() {
    let (_tmp, vault) = vault();
    let _held = fjord_git::VaultLock::acquire(&vault, std::time::Duration::ZERO).unwrap();
    let out = fjord_cmd(&["--vault", v(&vault), "capture", "--text", "x"])
        .env("FJORD_LOCK_WAIT_MS", "200")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4), "{}", stderr(&out));
    assert!(stderr(&out).contains("busy"));
    assert!(raw_files(&vault, "cli").is_empty());
}

#[test]
fn waiting_capture_proceeds_when_the_lock_is_released() {
    let (_tmp, vault) = vault();
    let held = fjord_git::VaultLock::acquire(&vault, std::time::Duration::ZERO).unwrap();
    let child = fjord_cmd(&["--vault", v(&vault), "capture", "--text", "later"])
        .env("FJORD_LOCK_WAIT_MS", "5000")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        raw_files(&vault, "cli").is_empty(),
        "must wait for the lock"
    );
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(raw_files(&vault, "cli").len(), 1);
}

/// A pre-commit hook running `script`, which then refuses the commit.
#[cfg(unix)]
fn refuse_commits(vault: &Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let hook = vault.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, format!("#!/bin/sh\n{script}\nexit 1\n")).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn git_failure_rolls_everything_back() {
    let (_tmp, vault) = vault();
    refuse_commits(&vault, "");
    let out = fjord(&["--vault", v(&vault), "capture", "--text", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("nothing was kept"),
        "{}",
        stderr(&out)
    );
    assert!(raw_files(&vault, "cli").is_empty());
    assert_eq!(git(&vault, &["status", "--porcelain"]), "");
}

#[cfg(unix)]
#[test]
fn a_refusing_hook_is_not_tried_again() {
    let (tmp, vault) = vault();
    let runs = tmp.path().join("runs");
    // Even one that talks about the index lock.
    refuse_commits(
        &vault,
        &format!(
            "echo run >> '{}'\necho 'fatal: .git/index.lock' >&2",
            runs.display()
        ),
    );
    let out = fjord_cmd(&["--vault", v(&vault), "capture", "--text", "x"])
        .env("FJORD_LOCK_WAIT_MS", "5000")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert_eq!(fs::read_to_string(runs).unwrap(), "run\n");
}

#[test]
fn capture_waits_for_another_program_to_release_git() {
    let (_tmp, vault) = vault();
    let index_lock = vault.join(".git/index.lock");
    fs::write(&index_lock, "").unwrap();
    let mut child = fjord_cmd(&["--vault", v(&vault), "capture", "--text", "x"])
        .env("FJORD_LOCK_WAIT_MS", "20000")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(child.try_wait().unwrap().is_none(), "must wait for Git");
    fs::remove_file(&index_lock).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(raw_files(&vault, "cli").len(), 1);
    assert_eq!(git(&vault, &["status", "--porcelain"]), "");
}

#[test]
fn capture_gives_up_when_git_stays_locked() {
    let (_tmp, vault) = vault();
    let index_lock = vault.join(".git/index.lock");
    fs::write(&index_lock, "").unwrap();
    let out = fjord_cmd(&["--vault", v(&vault), "capture", "--text", "x"])
        .env("FJORD_LOCK_WAIT_MS", "200")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4), "{}", stderr(&out));
    for part in ["nothing was kept", "another Git program", "index.lock"] {
        assert!(stderr(&out).contains(part), "{}", stderr(&out));
    }
    assert!(index_lock.exists());
    assert!(raw_files(&vault, "cli").is_empty());
    assert_eq!(git(&vault, &["status", "--porcelain"]), "");
}

#[test]
fn a_persons_staged_changes_are_not_swept_into_the_commit() {
    let (_tmp, vault) = vault();
    fs::write(vault.join("wiki/draft.md"), "my draft").unwrap();
    git(&vault, &["add", "wiki/draft.md"]);
    let out = fjord(&["--vault", v(&vault), "capture", "--text", "x"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let committed = git(&vault, &["show", "--name-only", "--format=", "HEAD"]);
    assert!(!committed.contains("draft.md"), "{committed}");
    assert_eq!(
        git(&vault, &["diff", "--cached", "--name-only"]).trim(),
        "wiki/draft.md"
    );
}
