//! Local Fjord index: SQLCipher storage, FTS5, vector search and the link graph.
//!
//! The index lives in `.fjord/index.db` and is a cache: it can always be
//! rebuilt from the vault. Documents are keyed by `(path, blob OID)`
//! (`SPEC.md` §9.1): a sync compares each file's current Git blob OID with
//! the stored one and re-reads only files that changed. Extracted text goes
//! to `.fjord/cache/` and into an FTS5 table for keyword search (§9.3).
//! `secret` notes are never indexed (§9.2). Until vault encryption arrives
//! (M2) the database is plain SQLite.

mod rebuild;
mod search;
mod sync;

use std::{
    fmt, io,
    path::{Path, PathBuf},
};

use fjord_core::{access::Sensitivity, zone::Zone};
use fjord_git::{Git, GitError};
use rusqlite::{Connection, OptionalExtension, params};

pub use rebuild::{Rebuilt, rebuild};
pub use search::{Filter, Hit, SearchOptions};
pub use sync::{SyncReport, indexable, unreadable_labels};

/// Index database path relative to the vault root.
pub const INDEX_FILE: &str = ".fjord/index.db";

/// Extraction cache folder relative to the vault root.
pub const CACHE_DIR: &str = ".fjord/cache";

/// Version of the database layout. A different stored version means the
/// index is dropped and rebuilt on open.
pub const SCHEMA_VERSION: i64 = 5;

/// Why an index operation failed.
#[derive(Debug)]
pub enum IndexError {
    /// The database reported an error.
    Sqlite(rusqlite::Error),
    /// The database failed its own consistency check.
    Damaged,
    /// Git could not list the vault's files.
    Git(GitError),
    /// A file could not be read or written.
    Io {
        /// Vault-relative path.
        path: String,
        /// The underlying error.
        source: io::Error,
    },
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IndexError::Sqlite(e) => write!(f, "index database error: {e}"),
            IndexError::Damaged => write!(f, "the index database is damaged"),
            IndexError::Git(e) => write!(f, "{e}"),
            IndexError::Io { path, source } => write!(f, "cannot read or write {path}: {source}"),
        }
    }
}

impl std::error::Error for IndexError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            IndexError::Sqlite(e) => Some(e),
            IndexError::Damaged => None,
            IndexError::Git(e) => Some(e),
            IndexError::Io { source, .. } => Some(source),
        }
    }
}

impl From<rusqlite::Error> for IndexError {
    fn from(e: rusqlite::Error) -> Self {
        IndexError::Sqlite(e)
    }
}

impl From<GitError> for IndexError {
    fn from(e: GitError) -> Self {
        IndexError::Git(e)
    }
}

/// One indexed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// Vault-relative path, `/`-separated.
    pub path: String,
    /// The zone the file is in.
    pub zone: Zone,
    /// Git blob OID of the file as last indexed.
    pub blob_oid: String,
    /// Git blob OID of a raw file's sidecar, if it has one, or a marker for
    /// a sidecar Git gives none for.
    pub meta_oid: Option<String>,
    /// SHA-256 of the file's plaintext, for duplicate detection.
    pub sha256: String,
    /// Size in bytes.
    pub size: u64,
    /// When this version was indexed.
    pub indexed_at: String,
    /// Title, when the file's text could be read.
    pub title: Option<String>,
    /// The raw sidecar's or page frontmatter's id.
    pub id: Option<String>,
    /// Tags from frontmatter and the raw sidecar.
    pub tags: Vec<String>,
    /// Page type from frontmatter.
    pub note_type: Option<String>,
    /// Capture time of a raw file, or a page's `updated`/`created` time.
    pub date: Option<String>,
    /// Sensitivity from frontmatter or sidecar (`private` when unlabelled).
    pub sensitivity: Sensitivity,
    /// Whether the text is in keyword search (supported type, not secret).
    pub searchable: bool,
}

/// An open index for one vault.
#[derive(Debug)]
pub struct Index {
    conn: Connection,
    root: PathBuf,
    git: Git,
}

impl Index {
    /// Open (or create) the index at `<root>/.fjord/index.db`.
    pub fn open(root: &Path) -> Result<Self, IndexError> {
        Self::open_at(root, &root.join(INDEX_FILE))
    }

    /// Open (or create) an index for the vault at `root` stored at `db`.
    pub fn open_at(root: &Path, db: &Path) -> Result<Self, IndexError> {
        let conn = Connection::open(db)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // Overwrite what is deleted, so text that may not be indexed any
        // more (a page now `secret`, a dropped old index) does not linger.
        conn.pragma_update(None, "secure_delete", "ON")?;
        // Temporary tables and sorting stay in memory, never in a file.
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        migrate(&conn)?;
        Ok(Self {
            conn,
            root: root.to_path_buf(),
            git: Git::at(root),
        })
    }

    /// Ask this `git` (for the same vault) about the files when syncing.
    pub fn with_git(mut self, git: Git) -> Self {
        self.git = git;
        self
    }

    /// The indexed document at `path`, if any.
    pub fn document(&self, path: &str) -> Result<Option<Document>, IndexError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {DOC_COLUMNS} FROM documents WHERE path = ?1"),
                params![path],
                row_to_document,
            )
            .optional()?)
    }

    /// All indexed documents, ordered by path.
    pub fn documents(&self) -> Result<Vec<Document>, IndexError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {DOC_COLUMNS} FROM documents ORDER BY path"
        ))?;
        let docs = stmt
            .query_map([], row_to_document)?
            .collect::<Result<_, _>>()?;
        Ok(docs)
    }

    /// Paths of the documents with this id, ordered by path.
    pub fn paths_with_id(&self, id: &str) -> Result<Vec<String>, IndexError> {
        let mut stmt = self
            .conn
            .prepare("SELECT path FROM documents WHERE note_id = ?1 ORDER BY path")?;
        let paths = stmt
            .query_map(params![id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(paths)
    }

    /// Paths of other documents with the same plaintext as `path`.
    pub fn duplicates_of(&self, path: &str) -> Result<Vec<String>, IndexError> {
        let mut stmt = self.conn.prepare(
            "SELECT d.path FROM documents d
             JOIN documents me ON me.sha256 = d.sha256
             WHERE me.path = ?1 AND d.path <> ?1 ORDER BY d.path",
        )?;
        let paths = stmt
            .query_map(params![path], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(paths)
    }
}

const DOC_COLUMNS: &str = "path, zone, blob_oid, meta_oid, sha256, size, indexed_at, title, \
     sensitivity, searchable, note_id, tags, note_type, date";

fn migrate(conn: &Connection) -> Result<(), IndexError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )?;
    let version: Option<i64> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .and_then(|v| v.parse().ok());
    if version != Some(SCHEMA_VERSION) {
        // The index is a cache: start again from scratch.
        let tx = conn.unchecked_transaction()?;
        create_tables(&tx)?;
        tx.commit()?;
    }
    Ok(())
}

/// Drop the indexed data and create empty tables. Call in a transaction, so
/// that no reader sees them half made.
fn create_tables(conn: &Connection) -> Result<(), IndexError> {
    conn.execute_batch(
        "DROP TABLE IF EXISTS documents;
             DROP TABLE IF EXISTS fts;
             CREATE TABLE documents (
               path TEXT PRIMARY KEY,
               zone TEXT NOT NULL,
               blob_oid TEXT NOT NULL,
               meta_oid TEXT,
               sha256 TEXT NOT NULL,
               size INTEGER NOT NULL,
               indexed_at TEXT NOT NULL,
               title TEXT,
               sensitivity TEXT NOT NULL,
               searchable INTEGER NOT NULL,
               note_id TEXT,
               tags TEXT NOT NULL,
               note_type TEXT,
               date TEXT,
               date_unix INTEGER
             );
             CREATE INDEX documents_sha256 ON documents (sha256);
             CREATE INDEX documents_note_id ON documents (note_id);
             CREATE VIRTUAL TABLE fts USING fts5(
               path UNINDEXED, title, tags, body,
               tokenize = 'unicode61 remove_diacritics 2'
             );
             INSERT INTO fts (fts, rank) VALUES ('secure-delete', 1);",
    )?;
    conn.execute(
        "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = ?1",
        params![SCHEMA_VERSION.to_string()],
    )?;
    Ok(())
}

fn zone_from(name: &str) -> Zone {
    Zone::ALL
        .into_iter()
        .find(|z| z.as_str() == name)
        .unwrap_or(Zone::Raw)
}

fn row_to_document(row: &rusqlite::Row<'_>) -> rusqlite::Result<Document> {
    let zone: String = row.get(1)?;
    let sensitivity: String = row.get(8)?;
    Ok(Document {
        path: row.get(0)?,
        zone: zone_from(&zone),
        blob_oid: row.get(2)?,
        meta_oid: row.get(3)?,
        sha256: row.get(4)?,
        size: u64::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
        indexed_at: row.get(6)?,
        title: row.get(7)?,
        sensitivity: Sensitivity::from_name(&sensitivity).unwrap_or_default(),
        searchable: row.get(9)?,
        id: row.get(10)?,
        tags: serde_json::from_str(&row.get::<_, String>(11)?).unwrap_or_default(),
        note_type: row.get(12)?,
        date: row.get(13)?,
    })
}
