//! Finding and opening a vault on disk (`docs/CLI.md` §1).
//!
//! Shared by the CLI and the MCP server so both see the vault the same way.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use fjord_core::{
    ignore::{IgnoreRules, default_rules},
    manifest::{MANIFEST_FILE, Manifest, ManifestError},
    vault::{DEVICE_FILE, DeviceFile, FJORDIGNORE_FILE},
    zone::Zone,
};

/// Why a vault could not be found or read.
#[derive(Debug)]
pub enum VaultError {
    /// No vault at or above the folder, or the given folder is not one.
    NotFound(String),
    /// `fjord.json` (or the device file) is invalid.
    Manifest(ManifestError),
    /// This device has no id for the vault.
    NoDevice(String),
    /// A file could not be read.
    Io {
        /// What was being read.
        what: String,
        /// The underlying error.
        source: io::Error,
    },
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VaultError::NotFound(msg) | VaultError::NoDevice(msg) => f.write_str(msg),
            VaultError::Manifest(e) => write!(f, "{e}"),
            VaultError::Io { what, source } => write!(f, "cannot read {what}: {source}"),
        }
    }
}

impl std::error::Error for VaultError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            VaultError::Manifest(e) => Some(e),
            VaultError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// An opened vault.
#[derive(Debug, Clone)]
pub struct Vault {
    /// The vault root (the folder holding `fjord.json`).
    pub root: PathBuf,
    /// The parsed manifest.
    pub manifest: Manifest,
}

impl Vault {
    /// Open the vault at `explicit` (from `--vault` or `FJORD_VAULT`), or
    /// the nearest folder at or above the current one holding `fjord.json`.
    pub fn open(explicit: Option<&Path>) -> Result<Self, VaultError> {
        let root = locate(explicit)?;
        Self::open_root(root)
    }

    /// Open the vault whose root is exactly `root`.
    pub fn open_root(root: PathBuf) -> Result<Self, VaultError> {
        let path = root.join(MANIFEST_FILE);
        let text = fs::read_to_string(&path).map_err(|source| VaultError::Io {
            what: path.display().to_string(),
            source,
        })?;
        let manifest = Manifest::from_json(&text).map_err(VaultError::Manifest)?;
        Ok(Self { root, manifest })
    }

    /// This device's id, from `.fjord/device.json`.
    pub fn device_id(&self) -> Result<String, VaultError> {
        let text = fs::read_to_string(self.root.join(DEVICE_FILE)).map_err(|_| {
            VaultError::NoDevice(format!(
                "this device is not set up for the vault at {} ({DEVICE_FILE} is missing)",
                self.root.display()
            ))
        })?;
        Ok(DeviceFile::from_json(&text)
            .map_err(VaultError::Manifest)?
            .device_id)
    }

    /// The vault's ignore rules, or the defaults if `.fjordignore` is missing.
    pub fn ignore_rules(&self) -> Result<IgnoreRules, VaultError> {
        match fs::read_to_string(self.root.join(FJORDIGNORE_FILE)) {
            Ok(text) => Ok(IgnoreRules::parse(&text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(default_rules()),
            Err(source) => Err(VaultError::Io {
                what: ".fjordignore".into(),
                source,
            }),
        }
    }

    /// The folder name of a zone.
    pub fn zone_dir(&self, zone: Zone) -> &str {
        self.manifest.paths.dir(zone)
    }
}

/// The vault root for `explicit`, or the nearest folder at or above the
/// current one holding `fjord.json`. Does not read the manifest.
pub fn locate(explicit: Option<&Path>) -> Result<PathBuf, VaultError> {
    match explicit {
        Some(path) => {
            if !path.join(MANIFEST_FILE).is_file() {
                return Err(VaultError::NotFound(format!(
                    "{} is not a Fjord vault (no fjord.json)",
                    path.display()
                )));
            }
            Ok(path.to_path_buf())
        }
        None => {
            let cwd = std::env::current_dir().map_err(|source| VaultError::Io {
                what: "the current folder".into(),
                source,
            })?;
            find_root(&cwd)
        }
    }
}

fn find_root(start: &Path) -> Result<PathBuf, VaultError> {
    start
        .ancestors()
        .find(|dir| dir.join(MANIFEST_FILE).is_file())
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            VaultError::NotFound(format!(
                "not inside a Fjord vault: no fjord.json in {} or any folder above it (use --vault <path>)",
                start.display()
            ))
        })
}
