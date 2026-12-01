//! Capturing raw files (`SPEC.md` §6.4), shared by `fjord capture` and the
//! MCP `fjord_capture` tool.
//!
//! A capture claims a new name for each item, writes the file and its
//! sidecar, and commits them together. Nothing is ever overwritten, and a
//! failed capture leaves nothing behind.

use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use fjord_core::{
    access::Sensitivity,
    capture::{BINARY_EXT, extension_of, raw_file_name, slug_of},
    id::is_slug,
    ignore::IgnoreRules,
    note::is_tag,
    sidecar::{RawSidecar, sidecar_path},
    time::Timestamp,
    zone::Zone,
};

use crate::{Git, GitError, LockError, Vault, VaultError, VaultLock, ids, paths};

/// Most attempts to find a free file name in one second.
const MAX_ATTEMPTS: u32 = 10_000;

/// Where a capture's bytes come from.
#[derive(Debug, Clone)]
pub enum Source {
    /// Copy a file on this machine. Only for trusted local callers: never
    /// build this from something a remote client sent.
    File(PathBuf),
    /// Write these bytes.
    Bytes(Vec<u8>),
}

/// One thing to capture.
#[derive(Debug, Clone)]
pub struct Item {
    /// The bytes.
    pub source: Source,
    /// What to call it in messages.
    pub label: String,
    /// Its name before capture, kept in the sidecar.
    pub original_name: Option<String>,
    /// Readable part of the stored name.
    pub slug: Option<String>,
    /// Extension of the stored name.
    pub ext: String,
}

impl Item {
    /// An item that had the file name `name`: the stored name takes its
    /// slug and extension.
    pub fn named(source: Source, label: impl Into<String>, name: String) -> Self {
        Self {
            source,
            label: label.into(),
            ext: extension_of(&name).unwrap_or_else(|| BINARY_EXT.into()),
            slug: slug_of(&name),
            // A sidecar must not hold a blank name.
            original_name: Some(name).filter(|n| !n.trim().is_empty()),
        }
    }

    /// An item without a file name, stored with extension `ext`.
    pub fn unnamed(bytes: Vec<u8>, label: impl Into<String>, ext: &str) -> Self {
        Self {
            source: Source::Bytes(bytes),
            label: label.into(),
            original_name: None,
            slug: None,
            ext: ext.into(),
        }
    }
}

/// How to capture a set of items.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    /// The raw subfolder. Callers fix this from how the client connected.
    pub client: &'a str,
    /// Sensitivity label; the vault's capture default when `None`.
    pub sensitivity: Option<Sensitivity>,
    /// Tags for every item.
    pub tags: &'a [String],
    /// How long to wait for another writer, and then for Git's index.
    pub lock_wait: Duration,
}

/// One stored capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// The raw file's vault-relative path.
    pub path: String,
    /// The raw file's id, as listed in wiki page `sources`.
    pub id: String,
}

/// Why a capture failed. Nothing is kept when it does.
#[derive(Debug)]
pub enum CaptureError {
    /// A client name or tag is malformed.
    Invalid(String),
    /// `.fjordignore` excludes the client's folder.
    Excluded(String),
    /// An item is over `raw.max_file_mb`.
    TooLarge {
        /// The item's label.
        label: String,
        /// The limit in megabytes.
        max_mb: u32,
    },
    /// The vault could not be read.
    Vault(VaultError),
    /// The vault lock could not be taken.
    Lock(LockError),
    /// A file could not be read or written.
    Io {
        /// What was being done.
        what: String,
        /// The underlying error.
        source: io::Error,
    },
    /// The capture could not be committed.
    Commit(GitError),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::Invalid(message) => f.write_str(message),
            CaptureError::Excluded(dir) => write!(
                f,
                "{dir}/ is excluded by .fjordignore, so nothing can be captured there"
            ),
            CaptureError::TooLarge { label, max_mb } => write!(
                f,
                "{label} is larger than the {max_mb} MB limit (raw.max_file_mb in fjord.json)"
            ),
            CaptureError::Vault(e) => write!(f, "{e}"),
            CaptureError::Lock(e) => write!(f, "{e}"),
            CaptureError::Io { what, source } => write!(f, "{what}: {source}"),
            CaptureError::Commit(e) => {
                write!(
                    f,
                    "could not save the capture to Git; nothing was kept: {e}"
                )
            }
        }
    }
}

impl std::error::Error for CaptureError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CaptureError::Vault(e) => Some(e),
            CaptureError::Lock(e) => Some(e),
            CaptureError::Io { source, .. } => Some(source),
            CaptureError::Commit(e) => Some(e),
            _ => None,
        }
    }
}

impl From<VaultError> for CaptureError {
    fn from(e: VaultError) -> Self {
        CaptureError::Vault(e)
    }
}

/// The folder `client` captures into, e.g. `raw/cli`, if it may.
pub fn client_dir(
    vault: &Vault,
    rules: &IgnoreRules,
    client: &str,
) -> Result<String, CaptureError> {
    if !is_slug(client) {
        return Err(CaptureError::Invalid(format!(
            "client `{client}` must be 1 to 32 lowercase letters, digits, - or _"
        )));
    }
    let dir = format!("{}/{client}", vault.zone_dir(Zone::Raw));
    if rules.is_ignored(&dir, true) {
        return Err(CaptureError::Excluded(dir));
    }
    Ok(dir)
}

/// Store `items` in the client's raw folder and commit them as one commit.
pub fn capture(
    vault: &Vault,
    git: &Git,
    request: &Request<'_>,
    items: &[Item],
) -> Result<Vec<Stored>, CaptureError> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(bad) = request.tags.iter().find(|t| !is_tag(t)) {
        return Err(CaptureError::Invalid(format!(
            "tag `{bad}` must be non-empty, without spaces or a leading #"
        )));
    }
    let device_id = vault.device_id()?;
    let client_dir = client_dir(vault, &vault.ignore_rules()?, request.client)?;
    let max_mb = vault.manifest.raw.max_file_mb;
    let max_bytes = u64::from(max_mb) * 1024 * 1024;
    for item in items {
        let size = match &item.source {
            Source::File(path) => fs::metadata(path)
                .map_err(|e| io_error(format!("cannot read {}", path.display()), e))?
                .len(),
            Source::Bytes(bytes) => bytes.len() as u64,
        };
        if size > max_bytes {
            return Err(CaptureError::TooLarge {
                label: item.label.clone(),
                max_mb,
            });
        }
    }

    // One writer at a time: hold the vault lock while naming, writing and
    // committing.
    let _lock = VaultLock::acquire(&vault.root, request.lock_wait).map_err(CaptureError::Lock)?;
    let now_ms = ids::now_ms().map_err(|e| io_error("cannot read the clock", e))?;
    let now_secs = now_ms / 1000;
    // Never write through a symlink, which could lead outside the vault.
    paths::check_folder(&vault.root, &client_dir).map_err(|problem| {
        CaptureError::Invalid(format!(
            "{client_dir}/ cannot be used: it {}",
            problem.message()
        ))
    })?;
    let target = vault.root.join(&client_dir);
    fs::create_dir_all(&target).map_err(|e| io_error(format!("cannot create {client_dir}/"), e))?;

    let mut written: Vec<PathBuf> = Vec::new();
    let mut stored = Vec::new();
    let mut paths: Vec<String> = Vec::new();
    for item in items {
        let result = ids::new_ulid(now_ms)
            .map_err(|e| io_error("cannot make an id", e))
            .and_then(|id| {
                let sidecar = RawSidecar {
                    id,
                    client: request.client.to_string(),
                    device_id: device_id.clone(),
                    captured_at: Timestamp::from_unix_seconds(now_secs),
                    original_name: item.original_name.clone(),
                    sensitivity: request
                        .sensitivity
                        .or(Some(vault.manifest.encryption.capture_default_sensitivity)),
                    tags: request.tags.to_vec(),
                };
                let name = write_item(&target, item, &sidecar, now_secs, &device_id, &mut written)?;
                Ok((name, sidecar.id))
            });
        match result {
            Ok((name, id)) => {
                let path = format!("{client_dir}/{name}");
                paths.push(sidecar_path(&path));
                paths.push(path.clone());
                stored.push(Stored { path, id });
            }
            Err(err) => {
                remove(&written);
                return Err(match err {
                    CaptureError::Io { what, source } => CaptureError::Io {
                        what: format!("could not capture {}: {what}", item.label),
                        source,
                    },
                    other => other,
                });
            }
        }
    }

    let message = match stored.len() {
        1 => "fjord: capture 1 item".to_string(),
        n => format!("fjord: capture {n} items"),
    };
    if let Err(err) = git.commit_paths(&paths, &message, request.lock_wait) {
        let _ = git.unstage(&paths, request.lock_wait);
        remove(&written);
        return Err(CaptureError::Commit(err));
    }
    Ok(stored)
}

fn io_error(what: impl Into<String>, source: io::Error) -> CaptureError {
    CaptureError::Io {
        what: what.into(),
        source,
    }
}

/// Remove the files a failed capture created, newest first.
fn remove(written: &[PathBuf]) {
    for path in written.iter().rev() {
        let _ = fs::remove_file(path);
    }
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
) -> Result<String, CaptureError> {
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
            Err(e) => return Err(io_error(format!("cannot create {name}"), e)),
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
            Err(e) => return Err(io_error(format!("cannot create {name}.meta.json"), e)),
        };
        written.push(meta_path);

        match &item.source {
            Source::File(path) => {
                let mut src = File::open(path)
                    .map_err(|e| io_error(format!("cannot open {}", path.display()), e))?;
                io::copy(&mut src, &mut raw)
                    .map_err(|e| io_error(format!("cannot copy {}", path.display()), e))?;
            }
            Source::Bytes(bytes) => raw
                .write_all(bytes)
                .map_err(|e| io_error("cannot write the capture", e))?,
        }
        raw.sync_all()
            .map_err(|e| io_error("cannot save the capture", e))?;
        meta.write_all(sidecar.to_json_pretty().as_bytes())
            .map_err(|e| io_error("cannot write the sidecar", e))?;
        meta.sync_all()
            .map_err(|e| io_error("cannot save the sidecar", e))?;
        return Ok(name);
    }
    Err(io_error(
        format!("no free file name after {MAX_ATTEMPTS} attempts"),
        io::ErrorKind::AlreadyExists.into(),
    ))
}

fn create_new(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}
