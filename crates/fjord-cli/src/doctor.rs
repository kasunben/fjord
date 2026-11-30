//! `fjord doctor` (`docs/CLI.md` §3): check a vault and say in plain words
//! what to fix.

use std::{fs, path::Path, time::Duration};

use anyhow::Result;
use clap::Args;
use fjord_core::{
    manifest::{MANIFEST_FILE, Manifest},
    vault::{DEVICE_FILE, DeviceFile, LOCAL_DIR},
    zone::Zone,
};
use fjord_git::{Git, LockError, VaultLock};
use serde::Serialize;

use fjord_git::vault;

use crate::Globals;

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
        println!("{mark} {:<12} {}", c.check, c.message);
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
