//! Building the index again from nothing (`fjord index rebuild`).

use std::{fs, io, path::Path};

use fjord_core::{ignore::IgnoreRules, manifest::Manifest};
use fjord_git::Git;
use rusqlite::ErrorCode;

use crate::{INDEX_FILE, Index, IndexError};

/// What a rebuilt index holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rebuilt {
    /// Files listed.
    pub files: usize,
    /// Of those, files whose text is in keyword search.
    pub searchable: usize,
}

/// Read every file of the vault at `root` into a new index, whatever state
/// the old one is in. Call with the vault lock held, so that no half-written
/// capture is read.
///
/// A usable database is replaced in one transaction: a reader sees the old
/// index or the new one, and a rebuild that fails leaves the old one. A
/// database that cannot be used is deleted first.
pub fn rebuild(
    root: &Path,
    git: Git,
    manifest: &Manifest,
    rules: &IgnoreRules,
) -> Result<Rebuilt, IndexError> {
    let attempt = || {
        let mut index = Index::open(root)?.with_git(git.clone());
        index.check()?;
        index.sync_files(manifest, rules, true)?;
        index.counts()
    };
    match attempt() {
        // The index is only a cache: start a new file.
        Err(e) if is_damage(&e) => {
            discard(root)?;
            attempt()
        }
        result => result,
    }
}

/// Whether the database itself is the problem, and not something around it
/// such as a full disk or another program using it.
fn is_damage(error: &IndexError) -> bool {
    match error {
        IndexError::Damaged => true,
        IndexError::Sqlite(rusqlite::Error::SqliteFailure(failure, _)) => matches!(
            failure.code,
            // `Unknown` covers a layout that does not match, among others.
            ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase | ErrorCode::Unknown
        ),
        _ => false,
    }
}

/// Delete the database and the files SQLite keeps beside it.
fn discard(root: &Path) -> Result<(), IndexError> {
    for suffix in ["", "-wal", "-shm"] {
        let name = format!("{INDEX_FILE}{suffix}");
        match fs::remove_file(root.join(&name)) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                return Err(IndexError::Io { path: name, source });
            }
            _ => {}
        }
    }
    Ok(())
}

impl Index {
    /// Ask SQLite whether the database is sound.
    fn check(&self) -> Result<(), IndexError> {
        let verdict: String = self
            .conn
            .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        if verdict == "ok" {
            Ok(())
        } else {
            Err(IndexError::Damaged)
        }
    }

    fn counts(&self) -> Result<Rebuilt, IndexError> {
        let (files, searchable): (i64, i64) = self.conn.query_row(
            "SELECT count(*), coalesce(sum(searchable), 0) FROM documents",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let count = |n: i64| usize::try_from(n).unwrap_or(0);
        Ok(Rebuilt {
            files: count(files),
            searchable: count(searchable),
        })
    }
}
