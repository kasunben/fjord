//! Keeping file access inside the vault: vault-relative paths are checked
//! one component at a time and symlinks are never followed.

use std::{fs, io, path::Path};

/// Why a vault-relative path cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathProblem {
    /// Empty, absolute, or has `.`, `..` or control characters.
    Malformed,
    /// A component is a symlink.
    Symlink,
    /// A parent is not a folder, or the target is not a regular file.
    WrongKind,
    /// A component exists with different upper or lower case.
    CaseDiffers,
    /// A component could not be inspected.
    Unreadable,
}

impl PathProblem {
    /// The problem in plain words.
    pub const fn message(self) -> &'static str {
        match self {
            PathProblem::Malformed => "is not a plain vault-relative path",
            PathProblem::Symlink => "goes through a symlink",
            PathProblem::WrongKind => "is not a file inside folders",
            PathProblem::CaseDiffers => "exists with different upper or lower case",
            PathProblem::Unreadable => "cannot be inspected",
        }
    }
}

/// Whether `rel` is `/`-separated, relative, and free of `.`, `..`, empty
/// parts and control characters.
pub fn is_plain_relative(rel: &str) -> bool {
    !rel.chars().any(char::is_control)
        && rel
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Whether `rel` is a regular file under `root`, reached without following
/// any symlink.
pub fn is_plain_file(root: &Path, rel: &str) -> bool {
    if !is_plain_relative(rel) {
        return false;
    }
    let mut path = root.to_path_buf();
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return false;
        };
        let fits = if parts.peek().is_some() {
            meta.is_dir()
        } else {
            meta.is_file()
        };
        if !fits {
            return false;
        }
    }
    true
}

/// Check that a file may be written at `rel`: every part that already
/// exists is a real folder (or, last, a regular file) spelled the same way.
/// Returns whether the file exists.
pub fn check_target(root: &Path, rel: &str) -> Result<bool, PathProblem> {
    check(root, rel, false)
}

/// Check that files may be created in the folder `rel`: every part that
/// already exists is a real folder spelled the same way.
pub fn check_folder(root: &Path, rel: &str) -> Result<(), PathProblem> {
    check(root, rel, true).map(drop)
}

/// Walk `rel` as far as it exists. Returns whether all of it does.
fn check(root: &Path, rel: &str, folder: bool) -> Result<bool, PathProblem> {
    if !is_plain_relative(rel) {
        return Err(PathProblem::Malformed);
    }
    let mut parent = root.to_path_buf();
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        let path = parent.join(part);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(_) => return Err(PathProblem::Unreadable),
        };
        if meta.is_symlink() {
            return Err(PathProblem::Symlink);
        }
        let fits = if folder || parts.peek().is_some() {
            meta.is_dir()
        } else {
            meta.is_file()
        };
        if !fits {
            return Err(PathProblem::WrongKind);
        }
        if differs_in_case(&parent, part)? {
            return Err(PathProblem::CaseDiffers);
        }
        parent = path;
    }
    Ok(true)
}

/// On a case-insensitive filesystem `name` may exist under another
/// spelling.
fn differs_in_case(parent: &Path, name: &str) -> Result<bool, PathProblem> {
    let wanted = name.to_lowercase();
    let mut similar = false;
    for entry in fs::read_dir(parent).map_err(|_| PathProblem::Unreadable)? {
        let entry = entry.map_err(|_| PathProblem::Unreadable)?;
        let found = entry.file_name();
        if found == name {
            return Ok(false);
        }
        similar |= found.to_string_lossy().to_lowercase() == wanted;
    }
    Ok(similar)
}
