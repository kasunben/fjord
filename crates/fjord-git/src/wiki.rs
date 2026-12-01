//! Writing wiki pages (`SPEC.md` §6.5, §10.4).
//!
//! A writer sends the hash of the version it read. The page is replaced only
//! if it still has that hash, and every write ends in a commit. Nothing a
//! person left uncommitted in the page is lost: it is committed first.

use std::{
    fmt,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use fjord_core::{
    note::{Frontmatter, WikiNote},
    time::Timestamp,
    zone::Zone,
};

use crate::{Git, GitError, LockError, Vault, VaultError, VaultLock, ids, paths::check_target};

/// Largest page that can be written.
pub const MAX_PAGE_BYTES: usize = 1024 * 1024;

/// Longest file or folder name in a page path, in bytes.
const MAX_NAME_BYTES: usize = 200;

/// Commit message for a new page. Subjects never name the page (§7.8).
const CREATE_MESSAGE: &str = "fjord: create wiki page";
/// Commit message for a changed page.
const UPDATE_MESSAGE: &str = "fjord: update wiki page";
/// Commit message for saving a person's uncommitted edit before replacing it.
const PRESERVE_MESSAGE: &str = "fjord: save wiki page before update";

/// A page to write.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    /// Vault-relative path of a `.md` file in the wiki.
    pub path: &'a str,
    /// The whole page. Without frontmatter, an existing page keeps its own.
    pub content: &'a str,
    /// Blob hash of the version being replaced; `None` creates a new page.
    pub base_hash: Option<&'a str>,
    /// How long to wait for another writer, and then for Git's index.
    pub lock_wait: Duration,
}

/// A written page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The page's id.
    pub id: String,
    /// Blob hash of the page as stored, which differs from the content sent
    /// because Fjord maintains the frontmatter.
    pub hash: String,
    /// Whether the page is new.
    pub created: bool,
}

/// Why a page was not written. The vault is unchanged, apart from a
/// person's earlier edit possibly having been committed.
#[derive(Debug)]
pub enum WriteError {
    /// The path or content is not acceptable.
    Invalid(String),
    /// The page is not at the version the writer read.
    Conflict(String),
    /// The content is over [`MAX_PAGE_BYTES`].
    TooLarge,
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
    /// Git failed.
    Git(GitError),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Invalid(message) | WriteError::Conflict(message) => f.write_str(message),
            WriteError::TooLarge => write!(
                f,
                "the page is larger than the {} KB limit",
                MAX_PAGE_BYTES / 1024
            ),
            WriteError::Vault(e) => write!(f, "{e}"),
            WriteError::Lock(e) => write!(f, "{e}"),
            WriteError::Io { what, source } => write!(f, "{what}: {source}"),
            WriteError::Git(e) => write!(f, "the page was not saved: {e}"),
        }
    }
}

impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            WriteError::Vault(e) => Some(e),
            WriteError::Lock(e) => Some(e),
            WriteError::Io { source, .. } => Some(source),
            WriteError::Git(e) => Some(e),
            _ => None,
        }
    }
}

impl From<VaultError> for WriteError {
    fn from(e: VaultError) -> Self {
        WriteError::Vault(e)
    }
}

impl From<GitError> for WriteError {
    fn from(e: GitError) -> Self {
        WriteError::Git(e)
    }
}

/// The most times one write may wait up to its `lock_wait`. This is the
/// longest write, a page with an uncommitted edit, waiting in turn for:
///
/// 1. the vault lock;
/// 2. Git's index, to save that edit;
/// 3. Git's index, to commit the new page;
/// 4. Git's index, to undo that commit when it fails.
///
/// Every other write waits no more often. Count again when [`write_page`] or
/// another write gains a wait.
pub const MOST_WAITS: u32 = 4;

/// Create or replace one wiki page and commit it.
pub fn write_page(vault: &Vault, git: &Git, request: &Request<'_>) -> Result<Written, WriteError> {
    let path = request.path;
    check_page_path(vault, path)?;
    if request.content.len() > MAX_PAGE_BYTES {
        return Err(WriteError::TooLarge);
    }
    let note = WikiNote::parse(request.content)
        .map_err(|e| WriteError::Invalid(format!("the page's frontmatter is invalid: {e}")))?;
    if note.frontmatter.has_unread_secret_label() {
        return Err(WriteError::Invalid(
            "the page's frontmatter has a sensitivity label that cannot be read; \
             write the key as `sensitivity`"
                .into(),
        ));
    }
    let has_frontmatter = note.body.len() != request.content.len();

    // One writer at a time, from the version check to the commit.
    let _lock = VaultLock::acquire(&vault.root, request.lock_wait).map_err(WriteError::Lock)?;
    let exists = check_target(&vault.root, path).map_err(|problem| {
        WriteError::Invalid(format!(
            "{path} cannot be written: it {}",
            problem.message()
        ))
    })?;
    if git.is_ignored(path)? {
        return Err(WriteError::Invalid(format!(
            "{path} is excluded by Git's ignore rules"
        )));
    }
    let file = vault.root.join(path);
    let previous = if exists {
        Some(fs::read(&file).map_err(|e| io_error(format!("cannot read {path}"), e))?)
    } else {
        None
    };
    match (&previous, request.base_hash) {
        (None, None) => {}
        (None, Some(_)) => {
            return Err(WriteError::Conflict(format!(
                "{path} no longer exists; leave out base_hash to create it"
            )));
        }
        (Some(_), None) => {
            return Err(WriteError::Conflict(format!(
                "{path} already exists; read it and send its hash as base_hash"
            )));
        }
        (Some(bytes), Some(base)) => {
            if git.blob_oid_of(path, bytes)? != base {
                return Err(WriteError::Conflict(format!(
                    "{path} changed since it was read; read it again"
                )));
            }
        }
    }

    let now_ms = ids::now_ms().map_err(|e| io_error("cannot read the clock", e))?;
    let old = previous
        .as_deref()
        .map(|bytes| stored_frontmatter(path, bytes))
        .transpose()?
        .unwrap_or_default();
    let note = complete(note, has_frontmatter, old, exists, now_ms)?;
    let id = note.frontmatter.id.clone().unwrap_or_default();
    let text = note.to_markdown();
    let hash = git.blob_oid_of(path, text.as_bytes())?;

    // Keep whatever was in the page but not yet in history.
    if exists && !git.is_clean(path)? {
        commit(git, path, PRESERVE_MESSAGE, request.lock_wait)?;
    }
    if previous.as_deref() == Some(text.as_bytes()) {
        return Ok(Written {
            id,
            hash,
            created: false,
        });
    }

    let new_folders = missing_folders(&vault.root, path);
    let saved = replace(&file, text.as_bytes(), now_ms)
        .map_err(|e| io_error(format!("cannot write {path}"), e))
        .and_then(|()| {
            let message = if exists {
                UPDATE_MESSAGE
            } else {
                CREATE_MESSAGE
            };
            commit(git, path, message, request.lock_wait)
        });
    if let Err(err) = saved {
        // Put the page back as it was.
        match &previous {
            Some(bytes) => {
                let _ = replace(&file, bytes, now_ms);
            }
            None => {
                let _ = fs::remove_file(&file);
                for folder in &new_folders {
                    let _ = fs::remove_dir(folder);
                }
            }
        }
        return Err(err);
    }
    Ok(Written {
        id,
        hash,
        created: !exists,
    })
}

/// Only visible, non-ignored `.md` files inside the wiki folder.
fn check_page_path(vault: &Vault, path: &str) -> Result<(), WriteError> {
    let wiki = vault.zone_dir(Zone::Wiki);
    let invalid = |why: &str| Err(WriteError::Invalid(format!("{path} {why}")));
    if !crate::paths::is_plain_relative(path) || path.contains('\\') {
        return invalid("is not a plain vault-relative path");
    }
    let Some(rest) = path.strip_prefix(wiki).and_then(|r| r.strip_prefix('/')) else {
        return invalid(&format!("is not inside the wiki folder {wiki}/"));
    };
    if rest.split('/').any(|part| part.starts_with('.')) {
        return invalid("has a hidden (dot) file or folder");
    }
    if rest.split('/').any(|part| part.len() > MAX_NAME_BYTES) {
        return invalid("has a name that is too long");
    }
    let name = rest.rsplit('/').next().unwrap_or(rest);
    if !name.ends_with(".md") {
        return invalid("must end in .md: the wiki holds Markdown pages");
    }
    if vault.ignore_rules()?.is_ignored(path, false) {
        return invalid("is excluded by .fjordignore");
    }
    Ok(())
}

/// The frontmatter of the page being replaced. A page that cannot be read
/// is left for a person to fix: replacing it could drop its id or its
/// sensitivity.
fn stored_frontmatter(path: &str, bytes: &[u8]) -> Result<Frontmatter, WriteError> {
    let unreadable = |why: String| {
        WriteError::Invalid(format!("{path} {why}; fix it by hand before writing to it"))
    };
    let text = std::str::from_utf8(bytes).map_err(|_| unreadable("is not UTF-8 text".into()))?;
    let note = WikiNote::parse(text)
        .map_err(|e| unreadable(format!("has frontmatter that cannot be read ({e})")))?;
    if note.frontmatter.has_unread_secret_label() {
        return Err(unreadable(
            "has a sensitivity label that cannot be read".into(),
        ));
    }
    Ok(note.frontmatter)
}

/// Fill in the frontmatter Fjord maintains: Fjord assigns a page's id,
/// which then never changes; `created` is kept, else taken from the writer,
/// else set for a new page; `updated` is now. Leaving out the frontmatter or
/// the sensitivity never drops what the page had.
fn complete(
    mut note: WikiNote,
    has_frontmatter: bool,
    old: Frontmatter,
    exists: bool,
    now_ms: u64,
) -> Result<WikiNote, WriteError> {
    let fm = &mut note.frontmatter;
    if !has_frontmatter {
        *fm = old.clone();
    }
    // An id a writer picked could point `fjord_read` at the wrong note.
    let id = match (old.id, fm.id.take()) {
        (Some(kept), Some(sent)) if kept != sent => {
            return Err(WriteError::Invalid(format!(
                "this page's id is {kept}; a page's id never changes"
            )));
        }
        (Some(kept), _) => kept,
        (None, Some(_)) => {
            return Err(WriteError::Invalid(
                "Fjord assigns page ids; leave id out".into(),
            ));
        }
        (None, None) => ids::new_ulid(now_ms).map_err(|e| io_error("cannot make an id", e))?,
    };
    let now = Timestamp::from_unix_seconds(now_ms / 1000);
    fm.id = Some(id);
    fm.sensitivity = fm.sensitivity.or(old.sensitivity);
    fm.created = old
        .created
        .or_else(|| fm.created.take())
        .or_else(|| (!exists).then(|| now.clone()));
    fm.updated = Some(now);
    Ok(note)
}

/// Commit one page, leaving the index as it was if that fails.
fn commit(git: &Git, path: &str, message: &str, wait: Duration) -> Result<(), WriteError> {
    git.commit_paths(&[path], message, wait).map_err(|e| {
        let _ = git.unstage(&[path], wait);
        WriteError::Git(e)
    })
}

/// The folders that must be created for `path`, deepest first.
fn missing_folders(root: &Path, path: &str) -> Vec<PathBuf> {
    root.join(path)
        .ancestors()
        .skip(1)
        .take_while(|dir| *dir != root && !dir.exists())
        .map(Path::to_path_buf)
        .collect()
}

/// Replace `file` in one step, through a hidden temporary file beside it.
fn replace(file: &Path, bytes: &[u8], now_ms: u64) -> io::Result<()> {
    let folder = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let temp = folder.join(format!(".fjord-{}.tmp", ids::new_ulid(now_ms)?));
    let result = (|| {
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        out.write_all(bytes)?;
        if let Ok(old) = fs::metadata(file) {
            out.set_permissions(old.permissions())?;
        }
        out.sync_all()?;
        fs::rename(&temp, file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn io_error(what: impl Into<String>, source: io::Error) -> WriteError {
    WriteError::Io {
        what: what.into(),
        source,
    }
}
