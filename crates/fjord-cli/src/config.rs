//! `fjord config get|set` (`docs/CLI.md` §3, `SPEC.md` §6.3).

use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use fjord_core::{
    config::{self, ConfigError},
    manifest::{MANIFEST_FILE, Manifest},
    vault::LOCAL_DIR,
};
use fjord_git::{Git, VaultLock};
use serde_json::Value;

use fjord_git::Vault;

use crate::{Globals, NotFound, UsageError};

/// Arguments for `fjord config`.
#[derive(Debug, Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Show a setting, e.g. `fjord config get git.push_idle_seconds`.
    Get {
        /// Dot path into fjord.json.
        key: String,
    },
    /// Change a setting, e.g. `fjord config set raw.max_file_mb 50`.
    Set {
        /// Dot path into fjord.json.
        key: String,
        /// New value: text, a number, true/false, null to clear, or JSON.
        value: String,
    },
}

/// Run `fjord config`.
pub fn run(args: ConfigArgs, globals: Globals) -> Result<()> {
    match args.action {
        Action::Get { key } => get(&key, &globals),
        Action::Set { key, value } => set(&key, &value, &globals),
    }
}

fn map_error(err: ConfigError) -> anyhow::Error {
    match err {
        ConfigError::NotSet(_) => NotFound(err.to_string()).into(),
        _ => UsageError(err.to_string()).into(),
    }
}

/// Plain text for scalars, pretty JSON for objects and lists.
fn render(value: &Value, json: bool) -> Result<String> {
    Ok(match value {
        Value::String(s) if !json => s.clone(),
        Value::Object(_) | Value::Array(_) => serde_json::to_string_pretty(value)?,
        other => serde_json::to_string(other)?,
    })
}

fn get(key: &str, globals: &Globals) -> Result<()> {
    let vault = Vault::open(globals.vault.as_deref())?;
    let value = config::get(&vault.manifest, key).map_err(map_error)?;
    println!("{}", render(&value, globals.json)?);
    Ok(())
}

fn set(key: &str, text: &str, globals: &Globals) -> Result<()> {
    let vault = Vault::open(globals.vault.as_deref())?;
    let wait = fjord_git::wait_from_env();
    let _lock = VaultLock::acquire(&vault.root, wait)?;

    // Re-read under the lock so a change made meanwhile is not lost.
    let path = vault.root.join(MANIFEST_FILE);
    let old_text = fs::read_to_string(&path).context("cannot read fjord.json")?;
    let old = Manifest::from_json(&old_text)?;
    let new = config::set(&old, key, text).map_err(map_error)?;
    let shown = config::get(&new, key).map_or_else(
        |_| "unset".to_string(),
        |v| render(&v, false).unwrap_or_default(),
    );

    if new == old {
        if !globals.quiet {
            println!("{key} is already {shown}; nothing changed");
        }
        return Ok(());
    }

    write_atomically(&vault.root, &new.to_json_pretty())?;
    let git = Git::at(&vault.root);
    if let Err(err) = git.commit_paths(&[MANIFEST_FILE], &format!("fjord: set {key}"), wait) {
        let _ = git.unstage(&[MANIFEST_FILE], wait);
        let _ = write_atomically(&vault.root, &old_text);
        return Err(anyhow::Error::new(err)
            .context("could not save the change to Git; fjord.json was restored"));
    }
    if !globals.quiet {
        println!("Set {key} = {shown}");
    }
    Ok(())
}

/// Write fjord.json through a temporary file and a rename, so a crash never
/// leaves it half-written.
fn write_atomically(root: &Path, contents: &str) -> Result<()> {
    let tmp = root.join(LOCAL_DIR).join("fjord.json.tmp");
    let mut file = File::create(&tmp).context("cannot write fjord.json")?;
    file.write_all(contents.as_bytes())
        .context("cannot write fjord.json")?;
    file.sync_all().context("cannot save fjord.json")?;
    fs::rename(&tmp, root.join(MANIFEST_FILE)).context("cannot replace fjord.json")?;
    Ok(())
}
