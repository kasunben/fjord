//! `fjord init` (`docs/CLI.md` §3, `SPEC.md` §6).

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use clap::Args;
use fjord_core::{
    id::{DEVICE_ID_LEN, device_id_from_random, ulid_from_parts},
    manifest::{MANIFEST_FILE, ManifestError},
    vault::{INIT_COMMIT_MESSAGE, InitOptions, InitPlan, plan_init},
    zone::Zone,
};
use fjord_git::Git;

use crate::{Globals, UsageError, prompt};

/// Files that may already be in a folder before `fjord init` runs.
const TOLERATED_FILES: &[&str] = &[".DS_Store"];

/// Arguments for `fjord init`.
#[derive(Debug, Args)]
pub struct InitArgs {
    /// Folder to create the vault in (default: the current folder).
    path: Option<PathBuf>,

    /// Folder name for the raw zone (default `raw`).
    #[arg(long, value_name = "NAME")]
    raw_dir: Option<String>,

    /// Folder name for the out zone (default `out`).
    #[arg(long, value_name = "NAME")]
    out_dir: Option<String>,

    /// Turn on vault encryption (available from milestone M2).
    #[arg(long)]
    encrypt: bool,

    /// Git remote URL to record as `origin`. Nothing is pushed.
    #[arg(long, value_name = "GIT_URL")]
    remote: Option<String>,
}

/// Run `fjord init`.
pub fn run(args: InitArgs, globals: Globals) -> Result<()> {
    if args.encrypt {
        bail!(
            "vault encryption is not available yet (it arrives in milestone M2). Run `fjord init` without --encrypt for now."
        );
    }

    let root = args.path.unwrap_or_else(|| PathBuf::from("."));
    check_target(&root)?;
    // Fail before writing anything if Git is missing.
    Git::version()?;

    let interactive = prompt::interactive(globals.yes);
    let raw_dir = answer(
        args.raw_dir,
        interactive,
        "Folder for raw sources",
        Zone::Raw,
    )?;
    let out_dir = answer(args.out_dir, interactive, "Folder for outputs", Zone::Out)?;

    let plan = plan_init(InitOptions {
        vault_id: new_vault_id()?,
        device_id: new_device_id()?,
        device_name: device_name(),
        raw_dir,
        out_dir,
    })
    .map_err(|e| match e {
        ManifestError::Invalid(_) => anyhow::Error::new(UsageError(e.to_string())),
        ManifestError::Parse(_) => anyhow::Error::new(e),
    })?;

    let existed = root.exists();
    if let Err(err) = create(&root, &plan, args.remote.as_deref()) {
        undo(&root, &plan, existed);
        return Err(err);
    }

    if !globals.quiet {
        print_summary(&root, &plan);
    }
    Ok(())
}

/// The folder must be missing or empty (apart from [`TOLERATED_FILES`]).
fn check_target(root: &Path) -> Result<()> {
    if !root.exists() {
        return Ok(());
    }
    if !root.is_dir() {
        bail!("{} exists and is not a folder", root.display());
    }
    if root.join(MANIFEST_FILE).exists() {
        bail!("{} is already a Fjord vault", root.display());
    }
    if root.join(".git").exists() {
        bail!(
            "{} is already a Git repository; choose an empty folder",
            root.display()
        );
    }
    let mut entries =
        fs::read_dir(root).with_context(|| format!("cannot read {}", root.display()))?;
    let occupied = entries
        .any(|entry| entry.is_ok_and(|e| !TOLERATED_FILES.iter().any(|t| e.file_name() == *t)));
    if occupied {
        bail!(
            "{} is not empty; choose an empty or new folder",
            root.display()
        );
    }
    Ok(())
}

fn answer(given: Option<String>, interactive: bool, question: &str, zone: Zone) -> Result<String> {
    match given {
        Some(value) => Ok(value),
        None if interactive => Ok(prompt::ask(question, zone.as_str())?),
        None => Ok(zone.as_str().to_string()),
    }
}

fn new_vault_id() -> Result<String> {
    let mut random = [0u8; 10];
    getrandom::fill(&mut random).map_err(|e| anyhow::anyhow!("no random source: {e}"))?;
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before 1970")?
        .as_millis();
    Ok(ulid_from_parts(unix_ms as u64, random))
}

fn new_device_id() -> Result<String> {
    let mut random = [0u8; DEVICE_ID_LEN];
    getrandom::fill(&mut random).map_err(|e| anyhow::anyhow!("no random source: {e}"))?;
    Ok(device_id_from_random(random))
}

/// This machine's name, e.g. `Kasuns-MacBook-Pro`, used as the device name.
fn device_name() -> String {
    let host = gethostname::gethostname().to_string_lossy().into_owned();
    let name = host.trim().trim_end_matches(".local").trim();
    let name: String = name.chars().take(64).collect();
    if name.is_empty() {
        "This device".to_string()
    } else {
        name
    }
}

fn create(root: &Path, plan: &InitPlan, remote: Option<&str>) -> Result<()> {
    fs::create_dir_all(root).with_context(|| format!("cannot create {}", root.display()))?;
    for dir in &plan.dirs {
        fs::create_dir_all(root.join(dir)).with_context(|| format!("cannot create {dir}/"))?;
    }
    for file in &plan.files {
        let path = root.join(&file.path);
        let mut handle = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("cannot create {}", file.path))?;
        handle
            .write_all(file.contents.as_bytes())
            .with_context(|| format!("cannot write {}", file.path))?;
    }

    let git = Git::at(root);
    git.init(&plan.manifest.git.branch)?;
    git.add(plan.committed_paths())?;
    git.commit(INIT_COMMIT_MESSAGE)?;
    if let Some(url) = remote {
        git.remote_add(&plan.manifest.git.remote, url)?;
    }
    Ok(())
}

/// Remove what a failed `fjord init` created, so it can be retried.
fn undo(root: &Path, plan: &InitPlan, existed: bool) {
    if !existed {
        let _ = fs::remove_dir_all(root);
        return;
    }
    let _ = fs::remove_dir_all(root.join(".git"));
    for file in &plan.files {
        let _ = fs::remove_file(root.join(&file.path));
    }
    for dir in plan.dirs.iter().rev() {
        let _ = fs::remove_dir(root.join(dir));
    }
}

fn print_summary(root: &Path, plan: &InitPlan) {
    let paths = &plan.manifest.paths;
    let device = &plan.manifest.devices[0];
    println!("Created a Fjord vault in {}", root.display());
    for zone in Zone::ALL {
        println!("  {:<4} → {}/", zone.as_str(), paths.dir(zone));
    }
    println!("  device: {} ({})", device.name, device.device_id);
}
