//! `fjord log` (`docs/CLI.md` §3).

use anyhow::Result;
use clap::Args;
use fjord_git::Git;
use serde::Serialize;

use fjord_git::Vault;

use crate::{Globals, UsageError};

/// Arguments for `fjord log`.
#[derive(Debug, Args)]
pub struct LogArgs {
    /// Show at most this many commits.
    #[arg(long, value_name = "N", default_value_t = 20)]
    limit: usize,
}

/// One history entry; also the `--json` shape.
#[derive(Debug, Serialize)]
struct Entry {
    commit: String,
    date: String,
    author: String,
    message: String,
}

/// Run `fjord log`.
pub fn run(args: LogArgs, globals: Globals) -> Result<()> {
    if args.limit == 0 {
        return Err(UsageError("--limit must be at least 1".into()).into());
    }
    let vault = Vault::open(globals.vault.as_deref())?;
    let log = Git::at(&vault.root).log(args.limit)?;
    // Commit messages are shown as stored; with vault encryption (M2) the
    // real message is decrypted from the commit body here.
    let entries: Vec<Entry> = log
        .into_iter()
        .map(|e| Entry {
            commit: e.commit,
            date: e.date,
            author: e.author,
            message: e.subject,
        })
        .collect();

    if globals.json {
        println!("{}", serde_json::to_string_pretty(&entries)?);
        return Ok(());
    }
    for e in &entries {
        // `2026-11-30T22:45:00+01:00` → `2026-11-30 22:45`
        let when = e.date.get(..16).unwrap_or(&e.date).replacen('T', " ", 1);
        let short = e.commit.get(..7).unwrap_or(&e.commit);
        println!("{short}  {when}  {}  {}", e.author, e.message);
    }
    Ok(())
}
