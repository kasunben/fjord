//! `fjord capture` (`docs/CLI.md` §4, `SPEC.md` §6.4).

use std::{
    fs,
    io::{self, Read},
    path::PathBuf,
};

use anyhow::{Context, Result, bail};
use clap::Args;
use fjord_core::{
    access::Sensitivity,
    capture::{BINARY_EXT, CLI_CLIENT, STDIN_TEXT_EXT, TEXT_NOTE_EXT},
    id::is_slug,
    note::is_tag,
};
use fjord_git::{
    Git, Vault,
    capture::{self, CaptureError, Item, Request, Source},
};

use crate::{Globals, UsageError};

/// Arguments for `fjord capture`.
#[derive(Debug, Args)]
pub struct CaptureArgs {
    /// Files to capture; `-` reads standard input.
    inputs: Vec<PathBuf>,

    /// Capture a short text note instead of (or as well as) files.
    #[arg(long, value_name = "NOTE")]
    text: Option<String>,

    /// Raw subfolder for this capture.
    #[arg(long, value_name = "NAME", default_value = CLI_CLIENT)]
    client: String,

    /// public, internal, private or secret (default from fjord.json).
    #[arg(long, value_name = "LEVEL")]
    sensitivity: Option<String>,

    /// Add a tag; repeatable.
    #[arg(long = "tag", value_name = "TAG")]
    tags: Vec<String>,
}

/// Run `fjord capture`.
pub fn run(args: CaptureArgs, globals: Globals) -> Result<()> {
    if args.inputs.is_empty() && args.text.is_none() {
        return Err(
            UsageError("give at least one file, `-` for standard input, or --text".into()).into(),
        );
    }
    if !is_slug(&args.client) {
        return Err(UsageError(format!(
            "--client `{}` must be 1 to 32 lowercase letters, digits, - or _",
            args.client
        ))
        .into());
    }
    let sensitivity = match &args.sensitivity {
        None => None,
        Some(name) => Some(Sensitivity::from_name(name).ok_or_else(|| {
            UsageError(format!(
                "--sensitivity `{name}` must be public, internal, private or secret"
            ))
        })?),
    };
    if let Some(bad) = args.tags.iter().find(|t| !is_tag(t)) {
        return Err(UsageError(format!(
            "--tag `{bad}` must be non-empty, without spaces or a leading #"
        ))
        .into());
    }
    if args.inputs.iter().filter(|p| p.as_os_str() == "-").count() > 1 {
        return Err(UsageError("`-` (standard input) can be given only once".into()).into());
    }

    let vault = Vault::open(globals.vault.as_deref())?;
    // Fail early when this device is not set up for the vault.
    vault.device_id()?;
    let rules = vault.ignore_rules()?;
    let max_mb = vault.manifest.raw.max_file_mb;
    let max_bytes = u64::from(max_mb) * 1024 * 1024;
    capture::client_dir(&vault, &rules, &args.client)?;

    // Check everything before writing anything.
    let mut items = Vec::new();
    let mut skipped = Vec::new();
    for input in &args.inputs {
        if input.as_os_str() == "-" {
            items.push(stdin_item(max_bytes, max_mb)?);
            continue;
        }
        let meta =
            fs::metadata(input).with_context(|| format!("cannot read {}", input.display()))?;
        if meta.is_dir() {
            bail!(
                "{} is a folder; capture the files inside it instead",
                input.display()
            );
        }
        if meta.len() > max_bytes {
            bail!(
                "{} is larger than the {max_mb} MB limit (raw.max_file_mb in fjord.json)",
                input.display()
            );
        }
        let name = input
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if rules.is_ignored(&name, false) {
            skipped.push(input.display().to_string());
            continue;
        }
        items.push(Item::named(
            Source::File(input.clone()),
            input.display().to_string(),
            name,
        ));
    }
    if let Some(text) = &args.text {
        if text.len() as u64 > max_bytes {
            bail!("--text is larger than the {max_mb} MB limit");
        }
        items.push(Item::unnamed(
            text.as_bytes().to_vec(),
            "--text note",
            TEXT_NOTE_EXT,
        ));
    }

    let request = Request {
        client: &args.client,
        sensitivity,
        tags: &args.tags,
        lock_wait: fjord_git::wait_from_env(),
    };
    let stored = capture::capture(&vault, &Git::at(&vault.root), &request, &items).map_err(
        // The lock error keeps its own type so it exits with code 4.
        |err| match err {
            CaptureError::Lock(e) => anyhow::Error::new(e),
            other => anyhow::Error::new(other),
        },
    )?;

    if !globals.quiet {
        for path in &skipped {
            println!("Skipped {path} (matches .fjordignore)");
        }
        for (item, stored) in items.iter().zip(&stored) {
            println!("Captured {} → {}", item.label, stored.path);
        }
    }
    Ok(())
}

fn stdin_item(max_bytes: u64, max_mb: u32) -> Result<Item> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .context("cannot read standard input")?;
    if bytes.len() as u64 > max_bytes {
        bail!("standard input is larger than the {max_mb} MB limit");
    }
    let ext = if std::str::from_utf8(&bytes).is_ok() {
        STDIN_TEXT_EXT
    } else {
        BINARY_EXT
    };
    Ok(Item::unnamed(bytes, "standard input", ext))
}
