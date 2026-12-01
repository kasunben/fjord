//! `fjord doctor` (`docs/CLI.md` §3): check a vault and say in plain words
//! what to fix.

use std::{fs, path::Path, time::Duration};

use anyhow::Result;
use clap::Args;
use fjord_core::{
    extract::LabelProblem,
    manifest::{MANIFEST_FILE, Manifest},
    vault::{DEVICE_FILE, DeviceFile, LOCAL_DIR},
    zone::Zone,
};
use fjord_git::{Git, LockError, Vault, VaultLock};
use fjord_index::unreadable_labels;
use serde::Serialize;

use fjord_git::vault;

use crate::Globals;

/// Most files the `labels` check names without `--verbose`.
const MAX_NAMED_FILES: usize = 10;

/// Arguments for `fjord doctor`.
#[derive(Debug, Args)]
pub struct DoctorArgs {}

/// How a check went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Ok,
    Warn,
    Fail,
}

/// One check's result; also the `--json` shape.
#[derive(Debug, Serialize)]
struct Check {
    check: &'static str,
    status: Status,
    message: String,
    fix: Option<String>,
}

#[derive(Debug, Serialize)]
struct Report {
    ok: bool,
    checks: Vec<Check>,
}

/// The report failed; exits 1 after printing it.
#[derive(Debug)]
pub struct Unhealthy;

impl std::fmt::Display for Unhealthy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("fjord doctor found problems; see the fixes above")
    }
}

impl std::error::Error for Unhealthy {}

fn ok(check: &'static str, message: impl Into<String>) -> Check {
    Check {
        check,
        status: Status::Ok,
        message: message.into(),
        fix: None,
    }
}

fn problem(
    check: &'static str,
    status: Status,
    message: impl Into<String>,
    fix: impl Into<String>,
) -> Check {
    Check {
        check,
        status,
        message: message.into(),
        fix: Some(fix.into()),
    }
}

/// Run `fjord doctor`.
pub fn run(_args: DoctorArgs, globals: Globals) -> Result<()> {
    let checks = collect(&globals);
    let report = Report {
        ok: checks.iter().all(|c| c.status != Status::Fail),
        checks,
    };
    if globals.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_text(&report, globals.quiet);
    }
    if report.ok {
        Ok(())
    } else {
        Err(Unhealthy.into())
    }
}

fn collect(globals: &Globals) -> Vec<Check> {
    let mut checks = Vec::new();

    match Git::version() {
        Ok(version) => checks.push(ok("git", version.trim())),
        Err(_) => checks.push(problem(
            "git",
            Status::Fail,
            "Git is not installed or not on PATH",
            "Install Git (https://git-scm.com/downloads), then run fjord doctor again",
        )),
    }
    let git_ok = checks[0].status == Status::Ok;

    let root = match vault::locate(globals.vault.as_deref()) {
        Ok(root) => {
            checks.push(ok("vault", root.display().to_string()));
            root
        }
        Err(err) => {
            checks.push(problem(
                "vault",
                Status::Fail,
                format!("{err:#}"),
                "Run fjord doctor inside a vault, point to one with --vault <path>, or create one with fjord init",
            ));
            return checks;
        }
    };

    let manifest = check_manifest(&root, &mut checks);
    if git_ok {
        check_repository(&root, &mut checks);
    }
    let local_ok = check_local_state(&root, &mut checks);
    if let Some(manifest) = &manifest {
        check_zones(&root, manifest, &mut checks);
    }
    if local_ok {
        check_device(&root, manifest.as_ref(), &mut checks);
        check_lock(&root, &mut checks);
    }
    if git_ok && root.join(".git").exists() {
        check_identity(&root, &mut checks);
    }
    let repository_ok = checks
        .iter()
        .any(|c| c.check == "repository" && c.status == Status::Ok);
    if let (true, Some(manifest)) = (repository_ok, manifest) {
        check_labels(&Vault { root, manifest }, globals.verbose, &mut checks);
    }
    checks
}

fn check_manifest(root: &Path, checks: &mut Vec<Check>) -> Option<Manifest> {
    let text = match fs::read_to_string(root.join(MANIFEST_FILE)) {
        Ok(text) => text,
        Err(e) => {
            checks.push(problem(
                "manifest",
                Status::Fail,
                format!("fjord.json cannot be read: {e}"),
                "Check the file's permissions, or restore it with: git checkout -- fjord.json",
            ));
            return None;
        }
    };
    match Manifest::from_json(&text) {
        Ok(manifest) => {
            checks.push(ok("manifest", "fjord.json is valid"));
            Some(manifest)
        }
        Err(err) => {
            checks.push(problem(
                "manifest",
                Status::Fail,
                err.to_string(),
                "Correct the listed settings (fjord config set <key> <value> once it reads again), or restore the last good version with: git checkout -- fjord.json",
            ));
            None
        }
    }
}

fn check_repository(root: &Path, checks: &mut Vec<Check>) {
    let inside = Git::at(root)
        .run("rev-parse", ["--is-inside-work-tree"])
        .is_ok_and(|out| out.trim() == "true");
    if inside && root.join(".git").exists() {
        checks.push(ok("repository", "the vault is a Git repository"));
    } else {
        checks.push(problem(
            "repository",
            Status::Fail,
            "the vault folder is not a Git repository, so changes cannot be saved",
            "Restore the .git folder from a backup or clone, or run `git init` in the vault and commit its files",
        ));
    }
}

fn check_local_state(root: &Path, checks: &mut Vec<Check>) -> bool {
    let local = root.join(LOCAL_DIR);
    if !local.is_dir() {
        checks.push(problem(
            "local-state",
            Status::Fail,
            ".fjord/ (this device's local state) is missing",
            "Create it with `mkdir .fjord` in the vault, then restore .fjord/device.json",
        ));
        return false;
    }
    let ignored = fs::read_to_string(root.join(".gitignore")).is_ok_and(|text| {
        text.lines()
            .map(str::trim)
            .any(|l| matches!(l, ".fjord/" | ".fjord" | "/.fjord/" | "/.fjord"))
    });
    if ignored {
        checks.push(ok("local-state", ".fjord/ exists and is kept out of Git"));
    } else {
        checks.push(problem(
            "local-state",
            Status::Fail,
            ".gitignore does not exclude .fjord/, so local state could be committed",
            "Add a line `.fjord/` to .gitignore in the vault and commit it",
        ));
    }
    true
}

fn check_zones(root: &Path, manifest: &Manifest, checks: &mut Vec<Check>) {
    let missing: Vec<&str> = Zone::ALL
        .iter()
        .map(|z| manifest.paths.dir(*z))
        .filter(|dir| !root.join(dir).is_dir())
        .collect();
    if missing.is_empty() {
        let dirs: Vec<String> = Zone::ALL
            .iter()
            .map(|z| format!("{}/", manifest.paths.dir(*z)))
            .collect();
        checks.push(ok("zones", dirs.join(", ")));
    } else {
        let list: Vec<String> = missing.iter().map(|d| format!("{d}/")).collect();
        checks.push(problem(
            "zones",
            Status::Warn,
            format!("missing zone folder(s): {}", list.join(", ")),
            format!("Create them in the vault with: mkdir {}", missing.join(" ")),
        ));
    }
}

fn check_device(root: &Path, manifest: Option<&Manifest>, checks: &mut Vec<Check>) {
    let device = match fs::read_to_string(root.join(DEVICE_FILE))
        .map_err(|e| e.to_string())
        .and_then(|text| DeviceFile::from_json(&text).map_err(|e| e.to_string()))
    {
        Ok(device) => device,
        Err(err) => {
            checks.push(problem(
                "device",
                Status::Fail,
                format!("this device has no valid ID for the vault ({DEVICE_FILE}: {err})"),
                "Restore .fjord/device.json from the computer that created this vault; setting up new devices arrives with `fjord join` (M2)",
            ));
            return;
        }
    };
    let listed = manifest.map(|m| {
        m.devices
            .iter()
            .find(|d| d.device_id == device.device_id)
            .map(|d| d.name.clone())
    });
    match listed {
        Some(Some(name)) => checks.push(ok("device", format!("{name} ({})", device.device_id))),
        Some(None) => checks.push(problem(
            "device",
            Status::Warn,
            format!("this device ({}) is not listed in fjord.json", device.device_id),
            "If this is the right vault, restore its entry under devices in fjord.json from Git history (git log -p -- fjord.json)",
        )),
        // fjord.json is unreadable: already reported.
        None => checks.push(ok("device", device.device_id)),
    }
}

fn check_lock(root: &Path, checks: &mut Vec<Check>) {
    match VaultLock::acquire(root, Duration::ZERO) {
        Ok(lock) => {
            drop(lock);
            checks.push(ok("lock", "no other Fjord process is writing"));
        }
        Err(LockError::Held { holder, .. }) => checks.push(problem(
            "lock",
            Status::Warn,
            match holder {
                Some(h) => format!("another Fjord process is writing to the vault ({h})"),
                None => "another Fjord process is writing to the vault".into(),
            },
            "Wait for it to finish, then try again; if it is stuck, stop that process",
        )),
        Err(LockError::Io(e)) => checks.push(problem(
            "lock",
            Status::Fail,
            format!("the vault lock cannot be used: {e}"),
            "Check that .fjord/ in the vault is writable",
        )),
    }
}

fn check_identity(root: &Path, checks: &mut Vec<Check>) {
    if Git::at(root).has_identity() {
        checks.push(ok("identity", "Git knows your name and email"));
    } else {
        checks.push(problem(
            "identity",
            Status::Warn,
            "Git has no name and email, so commits are authored as Fjord <fjord@localhost>",
            "Set them with: git config --global user.name \"Your Name\" and git config --global user.email you@example.com",
        ));
    }
}

/// Name the files search skips because their label cannot be read. Only
/// paths are printed, never anything read from a file.
fn check_labels(vault: &Vault, verbose: bool, checks: &mut Vec<Check>) {
    let found = vault
        .ignore_rules()
        .map_err(anyhow::Error::new)
        .and_then(|rules| {
            // Doctor only looks: `git status` must not rewrite the index, which
            // takes the lock a running capture or wiki write needs.
            let git = Git::at(&vault.root).env("GIT_OPTIONAL_LOCKS", "0");
            Ok(unreadable_labels(&git, &vault.manifest, &rules)?)
        });
    let found = match found {
        Ok(found) => found,
        Err(err) => {
            checks.push(problem(
                "labels",
                Status::Warn,
                format!("sensitivity labels could not be checked: {err}"),
                "Fix the problem named, then run fjord doctor again",
            ));
            return;
        }
    };
    if found.is_empty() {
        checks.push(ok("labels", "no file is hidden by an unreadable label"));
        return;
    }

    let mut message = format!(
        "{} file(s) treated as secret, so not searched, because a label cannot be read:",
        found.len()
    );
    let named = if verbose {
        found.len()
    } else {
        found.len().min(MAX_NAMED_FILES)
    };
    for (path, reason) in &found[..named] {
        message.push_str(&format!("\n{path} ({})", describe(*reason)));
    }
    if named < found.len() {
        message.push_str(&format!(
            "\nand {} more; run fjord doctor --verbose to name them all",
            found.len() - named
        ));
    }
    let raw_prefix = format!("{}/", vault.zone_dir(Zone::Raw));
    checks.push(problem(
        "labels",
        Status::Warn,
        message,
        label_fix(&found, &raw_prefix),
    ));
}

fn describe(problem: LabelProblem) -> String {
    match problem {
        LabelProblem::Sidecar => "its sidecar cannot be read".into(),
        LabelProblem::Frontmatter { line } => {
            format!("frontmatter cannot be read at line {line}")
        }
        LabelProblem::Key => "the sensitivity key is spelled differently".into(),
        LabelProblem::Utf16 => "saved as UTF-16".into(),
    }
}

/// How to fix the kinds of problem found. Nothing here removes a label or
/// restores an old one unseen, which could expose a file meant to be secret.
fn label_fix(found: &[(String, LabelProblem)], raw_prefix: &str) -> String {
    let mut sidecar = false;
    let (mut page, mut utf16, mut raw_content) = (false, false, false);
    for (path, problem) in found {
        match problem {
            LabelProblem::Sidecar => sidecar = true,
            _ if path.starts_with(raw_prefix) => raw_content = true,
            LabelProblem::Utf16 => utf16 = true,
            LabelProblem::Frontmatter { .. } | LabelProblem::Key => page = true,
        }
    }
    let steps = [
        (
            sidecar,
            "Make each <file>.meta.json a valid sidecar file with the sensitivity you want (`git log -p -- <file>.meta.json` shows earlier versions); if a newer Fjord wrote it, update Fjord.",
        ),
        (
            page,
            "Make each page's frontmatter valid, with `sensitivity:` set to public, internal, private or secret.",
        ),
        (utf16, "Save each UTF-16 page as UTF-8."),
        (
            raw_content,
            "Raw files are never edited: to keep one secret, set `sensitivity` to `secret` in its .meta.json; to make it searchable, capture a corrected copy (the original stays hidden).",
        ),
    ];
    let wanted: Vec<&str> = steps
        .iter()
        .filter(|(needed, _)| *needed)
        .map(|(_, step)| *step)
        .collect();
    wanted.join(" ")
}

fn print_text(report: &Report, quiet: bool) {
    for c in &report.checks {
        if quiet && c.status == Status::Ok {
            continue;
        }
        let mark = match c.status {
            Status::Ok => "✓",
            Status::Warn => "!",
            Status::Fail => "✗",
        };
        let message = c.message.replace('\n', &format!("\n  {:<12} ", ""));
        println!("{mark} {:<12} {message}", c.check);
        if let Some(fix) = &c.fix {
            println!("  {:<12} Fix: {fix}", "");
        }
    }
    if !quiet {
        let warnings = report
            .checks
            .iter()
            .filter(|c| c.status == Status::Warn)
            .count();
        if report.ok && warnings == 0 {
            println!("Everything looks good.");
        } else if report.ok {
            println!("No problems, {warnings} warning(s).");
        } else {
            let failures = report
                .checks
                .iter()
                .filter(|c| c.status == Status::Fail)
                .count();
            println!("{failures} problem(s) to fix, {warnings} warning(s).");
        }
    }
}
