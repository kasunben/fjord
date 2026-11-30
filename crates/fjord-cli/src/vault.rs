//! Finding and opening a vault (`docs/CLI.md` §1).

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use fjord_core::{
    ignore::{IgnoreRules, default_rules},
    manifest::{MANIFEST_FILE, Manifest},
    vault::{DEVICE_FILE, DeviceFile, FJORDIGNORE_FILE},
    zone::Zone,
};

/// An opened vault.
#[derive(Debug)]
pub struct Vault {
    /// The vault root (the folder holding `fjord.json`).
    pub root: PathBuf,
    /// The parsed manifest.
    pub manifest: Manifest,
}

impl Vault {
    /// Open the vault at `explicit` (from `--vault` or `FJORD_VAULT`), or
    /// the nearest folder at or above the current one holding `fjord.json`.
    pub fn open(explicit: Option<&Path>) -> Result<Self> {
        let root = locate(explicit)?;
        let text = fs::read_to_string(root.join(MANIFEST_FILE))
            .with_context(|| format!("cannot read {}", root.join(MANIFEST_FILE).display()))?;
        let manifest = Manifest::from_json(&text)?;
        Ok(Self { root, manifest })
    }

    /// This device's id, from `.fjord/device.json`.
    pub fn device_id(&self) -> Result<String> {
        let path = self.root.join(DEVICE_FILE);
        let text = fs::read_to_string(&path).with_context(|| {
            format!(
                "this device is not set up for the vault at {} ({DEVICE_FILE} is missing)",
                self.root.display()
            )
        })?;
        Ok(DeviceFile::from_json(&text)?.device_id)
    }

    /// The vault's ignore rules, or the defaults if `.fjordignore` is missing.
    pub fn ignore_rules(&self) -> Result<IgnoreRules> {
        match fs::read_to_string(self.root.join(FJORDIGNORE_FILE)) {
            Ok(text) => Ok(IgnoreRules::parse(&text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(default_rules()),
            Err(e) => Err(e).context("cannot read .fjordignore"),
        }
    }

    /// The folder name of a zone.
    pub fn zone_dir(&self, zone: Zone) -> &str {
        self.manifest.paths.dir(zone)
    }
}

/// The vault root for `explicit`, or the nearest folder at or above the
/// current one holding `fjord.json`. Does not read the manifest.
pub fn locate(explicit: Option<&Path>) -> Result<PathBuf> {
    match explicit {
        Some(path) => {
            if !path.join(MANIFEST_FILE).is_file() {
                bail!("{} is not a Fjord vault (no fjord.json)", path.display());
            }
            Ok(path.to_path_buf())
        }
        None => find_root(&std::env::current_dir().context("cannot read the current folder")?),
    }
}

fn find_root(start: &Path) -> Result<PathBuf> {
    for dir in start.ancestors() {
        if dir.join(MANIFEST_FILE).is_file() {
            return Ok(dir.to_path_buf());
        }
    }
    bail!(
        "not inside a Fjord vault: no fjord.json in {} or any folder above it (use --vault <path>)",
        start.display()
    )
}
