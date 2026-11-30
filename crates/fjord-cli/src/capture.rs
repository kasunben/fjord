//! `fjord capture` (`docs/CLI.md` §4, `SPEC.md` §6.4).

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use clap::Args;
use fjord_core::{
    access::Sensitivity,
    capture::{
        BINARY_EXT, CLI_CLIENT, STDIN_TEXT_EXT, TEXT_NOTE_EXT, extension_of, raw_file_name, slug_of,
    },
    id::is_slug,
    note::is_tag,
    sidecar::{RawSidecar, sidecar_path},
    time::Timestamp,
    zone::Zone,
};

use fjord_git::{Git, VaultLock};

use fjord_git::Vault;

use crate::{Globals, UsageError, ids};

/// Most attempts to find a free file name in one second.
const MAX_ATTEMPTS: u32 = 10_000;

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

/// Where a capture's bytes come from.
enum Source {
    File(PathBuf),
    Bytes(Vec<u8>),
}

/// One validated item waiting to be written.
struct Item {
    source: Source,
    /// What to call it in messages.
    label: String,
    original_name: Option<String>,
    slug: Option<String>,
    ext: String,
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
    let device_id = vault.device_id()?;
    let rules = vault.ignore_rules()?;
    let max_mb = vault.manifest.raw.max_file_mb;
    let max_bytes = u64::from(max_mb) * 1024 * 1024;
    let raw_dir = vault.zone_dir(Zone::Raw);
    let client_dir = format!("{raw_dir}/{}", args.client);
    if rules.is_ignored(&client_dir, true) {
        bail!("{client_dir}/ is excluded by .fjordignore, so nothing can be captured there");
    }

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
        items.push(Item {
            source: Source::File(input.clone()),
            label: input.display().to_string(),
            ext: extension_of(&name).unwrap_or_else(|| BINARY_EXT.into()),
            slug: slug_of(&name),
            original_name: Some(name),
        });
    }
    if let Some(text) = &args.text {
        if text.len() as u64 > max_bytes {
            bail!("--text is larger than the {max_mb} MB limit");
        }
        items.push(Item {
            source: Source::Bytes(text.as_bytes().to_vec()),
            label: "--text note".into(),
            original_name: None,
            slug: None,
            ext: TEXT_NOTE_EXT.into(),
        });
    }

    if items.is_empty() {
        if !globals.quiet {
            for path in &skipped {
                println!("Skipped {path} (matches .fjordignore)");
            }
        }
        return Ok(());
    }

    // One writer at a time: hold the vault lock while naming, writing and
    // committing.
    let _lock = VaultLock::acquire(&vault.root, crate::lock_wait())?;
    let now_ms = ids::now_ms()?;
    let now_secs = now_ms / 1000;
    let target = vault.root.join(&client_dir);
    fs::create_dir_all(&target).with_context(|| format!("cannot create {client_dir}/"))?;

    let mut written: Vec<PathBuf> = Vec::new();
    let mut captured = Vec::new();
    let mut paths: Vec<String> = Vec::new();
    for item in &items {
        let sidecar = RawSidecar {
            id: ids::new_ulid(now_ms)?,
            client: args.client.clone(),
            device_id: device_id.clone(),
            captured_at: Timestamp::from_unix_seconds(now_secs),
            original_name: item.original_name.clone(),
            sensitivity: sensitivity
                .or(Some(vault.manifest.encryption.capture_default_sensitivity)),
            tags: args.tags.clone(),
        };
        match write_item(&target, item, &sidecar, now_secs, &device_id, &mut written) {
            Ok(name) => {
                let stored = format!("{client_dir}/{name}");
                paths.push(sidecar_path(&stored));
                paths.push(stored.clone());
                captured.push((item.label.clone(), stored));
            }
            Err(err) => {
                for path in written.iter().rev() {
                    let _ = fs::remove_file(path);
                }
                return Err(err.context(format!("could not capture {}", item.label)));
            }
        }
    }

    let git = Git::at(&vault.root);
    let message = match captured.len() {
        1 => "fjord: capture 1 item".to_string(),
        n => format!("fjord: capture {n} items"),
    };
    if let Err(err) = git.commit_paths(&paths, &message) {
        let _ = git.unstage(&paths);
        for path in written.iter().rev() {
            let _ = fs::remove_file(path);
        }
        return Err(
            anyhow::Error::new(err).context("could not save the capture to Git; nothing was kept")
        );
    }

    if !globals.quiet {
        for path in &skipped {
            println!("Skipped {path} (matches .fjordignore)");
        }
        for (label, path) in &captured {
            println!("Captured {label} → {path}");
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
    Ok(Item {
        source: Source::Bytes(bytes),
        label: "standard input".into(),
        original_name: None,
        slug: None,
        ext: ext.into(),
    })
}

/// Claim a free name with `create_new` (so nothing is ever overwritten),
/// then write the file and its sidecar. Returns the stored file name.
fn write_item(
    dir: &Path,
    item: &Item,
    sidecar: &RawSidecar,
    now_secs: u64,
    device_id: &str,
    written: &mut Vec<PathBuf>,
) -> Result<String> {
    for attempt in 1..=MAX_ATTEMPTS {
        let name = raw_file_name(
            now_secs,
            device_id,
            item.slug.as_deref(),
            &item.ext,
            attempt,
        );
        let raw_path = dir.join(&name);
        let mut raw = match create_new(&raw_path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("cannot create {name}")),
        };
        written.push(raw_path.clone());

        let meta_path = dir.join(sidecar_path(&name));
        let mut meta = match create_new(&meta_path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                // A stray sidecar holds this name; give it up and try the next.
                drop(raw);
                let _ = fs::remove_file(&raw_path);
                written.pop();
                continue;
            }
            Err(e) => return Err(e).with_context(|| format!("cannot create {name}.meta.json")),
        };
        written.push(meta_path);

        match &item.source {
            Source::File(path) => {
                let mut src =
                    File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
                io::copy(&mut src, &mut raw)
                    .with_context(|| format!("cannot copy {}", path.display()))?;
            }
            Source::Bytes(bytes) => raw.write_all(bytes).context("cannot write the capture")?,
        }
        raw.sync_all().context("cannot save the capture")?;
        meta.write_all(sidecar.to_json_pretty().as_bytes())
            .context("cannot write the sidecar")?;
        meta.sync_all().context("cannot save the sidecar")?;
        return Ok(name);
    }
    bail!("no free file name after {MAX_ATTEMPTS} attempts")
}

fn create_new(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}
