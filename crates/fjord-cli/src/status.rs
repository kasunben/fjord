//! `fjord status` (`docs/CLI.md` §3, `SPEC.md` §10.3).

use anyhow::Result;
use clap::Args;
use fjord_git::{
    Vault,
    status::{Status, ZoneCount, collect},
};

use crate::Globals;

/// Arguments for `fjord status`.
#[derive(Debug, Args)]
pub struct StatusArgs {}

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
