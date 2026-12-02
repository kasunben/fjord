//! Vault status (`SPEC.md` §10.3), shared by `fjord status` and the MCP
//! `fjord_status` tool.

use std::{fs, path::Path};

use fjord_core::{ignore::IgnoreRules, sidecar::is_sidecar, zone::Zone};
use serde::Serialize;

use crate::{Error, Git, vault::Vault};

/// The status report; also the `--json` shape.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// Vault folder.
    pub vault: String,
    /// Vault id.
    pub vault_id: String,
    /// Current branch; `None` when detached.
    pub branch: Option<String>,
    /// This device.
    pub device: Device,
    /// Files per zone.
    pub zones: Zones,
    /// Number of uncommitted paths.
    pub uncommitted: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Uncommitted paths, when asked for.
    pub uncommitted_paths: Option<Vec<String>>,
    /// The configured remote, if any.
    pub remote: Option<Remote>,
    /// Commits not on the upstream; `None` without one.
    pub unpushed: Option<u64>,
}

/// This device.
#[derive(Debug, Clone, Serialize)]
pub struct Device {
    /// Device id.
    pub device_id: String,
    /// Name from fjord.json, if listed.
    pub name: Option<String>,
}

/// Files per zone.
#[derive(Debug, Clone, Serialize)]
pub struct Zones {
    /// Raw zone.
    pub raw: ZoneCount,
    /// Wiki zone.
    pub wiki: ZoneCount,
    /// Out zone.
    pub out: ZoneCount,
}

/// One zone's folder and file count.
#[derive(Debug, Clone, Serialize)]
pub struct ZoneCount {
    /// Folder name.
    pub folder: String,
    /// Files on disk.
    pub files: usize,
}

/// The configured remote.
#[derive(Debug, Clone, Serialize)]
pub struct Remote {
    /// Remote name.
    pub name: String,
    /// Remote URL.
    pub url: String,
    /// Upstream branch, if set.
    pub upstream: Option<String>,
}

/// Collect the status of `vault`; `with_paths` includes uncommitted paths.
pub fn collect(vault: &Vault, with_paths: bool) -> Result<Status, Error> {
    let git = Git::at(&vault.root);
    let rules = vault.ignore_rules()?;
    let device_id = vault.device_id()?;
    let name = vault
        .manifest
        .devices
        .iter()
        .find(|d| d.device_id == device_id)
        .map(|d| d.name.clone());

    let count = |zone: Zone| -> Result<ZoneCount, Error> {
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
fn count_files(root: &Path, folder: &str, zone: Zone, rules: &IgnoreRules) -> Result<usize, Error> {
    let mut count = 0;
    let mut stack = vec![folder.to_string()];
    while let Some(rel) = stack.pop() {
        let dir = root.join(&rel);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(Error::Io {
                    what: format!("{rel}/"),
                    source,
                });
            }
        };
        for entry in entries {
            let entry = entry.map_err(|source| Error::Io {
                what: format!("{rel}/"),
                source,
            })?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = format!("{rel}/{name}");
            let is_dir = entry
                .file_type()
                .map_err(|source| Error::Io {
                    what: path.clone(),
                    source,
                })?
                .is_dir();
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
