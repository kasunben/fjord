//! `fjord status` (`docs/CLI.md` §3, `SPEC.md` §10.3).

use std::{fs, path::Path};

use anyhow::{Context, Result};
use clap::Args;
use fjord_core::{ignore::IgnoreRules, sidecar::is_sidecar, zone::Zone};
use fjord_git::Git;
use serde::Serialize;

use crate::{Globals, vault::Vault};

/// Arguments for `fjord status`.
#[derive(Debug, Args)]
pub struct StatusArgs {}

/// The status report; also the `--json` shape.
#[derive(Debug, Serialize)]
pub struct Status {
    vault: String,
    vault_id: String,
    branch: Option<String>,
    device: Device,
    zones: Zones,
    uncommitted: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    uncommitted_paths: Option<Vec<String>>,
    remote: Option<Remote>,
    unpushed: Option<u64>,
}

#[derive(Debug, Serialize)]
struct Device {
    device_id: String,
    name: Option<String>,
}

#[derive(Debug, Serialize)]
struct Zones {
    raw: ZoneCount,
    wiki: ZoneCount,
    out: ZoneCount,
}

#[derive(Debug, Serialize)]
struct ZoneCount {
    folder: String,
    files: usize,
}

#[derive(Debug, Serialize)]
struct Remote {
    name: String,
    url: String,
    upstream: Option<String>,
}

/// Run `fjord status`.
pub fn run(_args: StatusArgs, globals: Globals) -> Result<()> {
    let vault = Vault::open(globals.vault.as_deref())?;
    let status = collect(&vault, globals.verbose || globals.json)?;
    if globals.json {
        println!("{}", serde_json::to_string_pretty(&status)?);
    } else {
        print_text(&status, globals.verbose);
    }
    Ok(())
}

fn collect(vault: &Vault, with_paths: bool) -> Result<Status> {
    let git = Git::at(&vault.root);
    let rules = vault.ignore_rules()?;
    let device_id = vault.device_id()?;
    let name = vault
        .manifest
        .devices
        .iter()
        .find(|d| d.device_id == device_id)
        .map(|d| d.name.clone());

    let count = |zone: Zone| -> Result<ZoneCount> {
        let folder = vault.zone_dir(zone).to_string();
        let files = count_files(&vault.root, &folder, zone, &rules)?;
        Ok(ZoneCount { folder, files })
    };

    let entries = git.status_entries()?;
    let remote_name = &vault.manifest.git.remote;
    let remote = git.remote_url(remote_name).map(|url| Remote {
        name: remote_name.clone(),
        url,
        upstream: git.upstream(),
    });

    Ok(Status {
        vault: vault.root.display().to_string(),
        vault_id: vault.manifest.vault_id.clone(),
        branch: git.branch()?,
        device: Device { device_id, name },
        zones: Zones {
            raw: count(Zone::Raw)?,
            wiki: count(Zone::Wiki)?,
            out: count(Zone::Out)?,
        },
        uncommitted: entries.len(),
        uncommitted_paths: with_paths.then(|| entries.iter().map(|e| e.path.clone()).collect()),
        remote,
        unpushed: git.ahead_of_upstream()?,
    })
}

/// Count files in a zone folder on disk, skipping dotfiles, raw sidecars
/// and `.fjordignore` matches.
fn count_files(root: &Path, folder: &str, zone: Zone, rules: &IgnoreRules) -> Result<usize> {
    let mut count = 0;
    let mut stack = vec![folder.to_string()];
    while let Some(rel) = stack.pop() {
        let dir = root.join(&rel);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("cannot read {rel}/")),
        };
        for entry in entries {
            let entry = entry.with_context(|| format!("cannot read {rel}/"))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = format!("{rel}/{name}");
            let is_dir = entry.file_type()?.is_dir();
            if rules.is_ignored(&path, is_dir) {
                continue;
            }
            if is_dir {
                stack.push(path);
            } else if !(zone == Zone::Raw && is_sidecar(&name)) {
                count += 1;
            }
        }
    }
    Ok(count)
}

fn plural(n: impl Into<u64>, one: &str, many: &str) -> String {
    let n = n.into();
    format!("{n} {}", if n == 1 { one } else { many })
}

fn print_text(s: &Status, verbose: bool) {
    let branch = s.branch.as_deref().unwrap_or("detached");
    println!("Vault    {} ({branch})", s.vault);
    match &s.device.name {
        Some(name) => println!("Device   {name} ({})", s.device.device_id),
        None => println!("Device   {} (not listed in fjord.json)", s.device.device_id),
    }
    let zone = |label: &str, z: &ZoneCount| {
        let folder = if z.folder == label {
            String::new()
        } else {
            format!(" in {}/", z.folder)
        };
        format!(
            "{label} {}{folder}",
            plural(z.files as u64, "file", "files")
        )
    };
    println!(
        "Zones    {} · {} · {}",
        zone("raw", &s.zones.raw),
        zone("wiki", &s.zones.wiki),
        zone("out", &s.zones.out)
    );
    if s.uncommitted == 0 {
        println!("Changes  nothing uncommitted");
    } else {
        println!(
            "Changes  {} not committed",
            plural(s.uncommitted as u64, "change", "changes")
        );
        if verbose {
            for path in s.uncommitted_paths.iter().flatten() {
                println!("         {path}");
            }
        }
    }
    match (&s.remote, s.unpushed) {
        (None, _) => println!("Remote   none"),
        (Some(r), None) => println!("Remote   {} ({}) · not pushed yet", r.name, r.url),
        (Some(r), Some(0)) => println!("Remote   {} ({}) · up to date", r.name, r.url),
        (Some(r), Some(n)) => println!(
            "Remote   {} ({}) · {} not pushed",
            r.name,
            r.url,
            plural(n, "commit", "commits")
        ),
    }
}
