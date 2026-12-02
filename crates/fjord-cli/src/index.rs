//! `fjord index` (`docs/CLI.md` §4, `SPEC.md` §9).

use anyhow::Result;
use clap::{Args, Subcommand};
use fjord_git::{Git, Vault, VaultLock};
use serde_json::json;

use crate::Globals;

/// Arguments for `fjord index`.
#[derive(Debug, Args)]
pub struct IndexArgs {
    #[command(subcommand)]
    command: IndexCommand,
}

#[derive(Debug, Subcommand)]
enum IndexCommand {
    /// Build the search index again from the vault's files.
    Rebuild,
}

/// Run `fjord index`.
pub fn run(args: IndexArgs, globals: Globals) -> Result<()> {
    match args.command {
        IndexCommand::Rebuild => rebuild(globals),
    }
}

fn rebuild(globals: Globals) -> Result<()> {
    let found = Vault::open(globals.vault.as_deref())?;
    // Other writers wait, and so do searches, which bring the index up to
    // date first. No half-written capture is read either.
    let _lock = VaultLock::acquire(&found.root, fjord_git::wait_from_env())?;
    // Read the settings under the lock, in case they just changed.
    let vault = Vault::open_root(found.root)?;
    let rules = vault.ignore_rules()?;
    let built = fjord_index::rebuild(&vault.root, Git::at(&vault.root), &vault.manifest, &rules)?;
    if globals.json {
        let report = json!({ "files": built.files, "searchable": built.searchable });
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else if !globals.quiet {
        println!(
            "Rebuilt the search index: {} listed, {} of them searchable.",
            if built.files == 1 {
                "1 file".to_string()
            } else {
                format!("{} files", built.files)
            },
            built.searchable
        );
    }
    Ok(())
}
