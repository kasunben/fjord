//! Local Fjord index: SQLCipher storage, FTS5, vector search and the link graph.
//!
//! The index lives in `.fjord/index.db` and is a cache: it can always be
//! rebuilt from the vault. Documents are keyed by `(path, blob OID)`
//! (`SPEC.md` §9.1): a sync compares each file's current Git blob OID with
//! the stored one and re-reads only files that changed. Until vault
//! encryption arrives (M2) the database is plain SQLite (§9.2).

use std::{
    collections::BTreeMap,
    fmt,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use fjord_core::{
    ignore::IgnoreRules, manifest::Manifest, sidecar::is_sidecar, time::Timestamp, zone::Zone,
};
use fjord_git::{Git, GitError};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

/// Index database path relative to the vault root.
pub const INDEX_FILE: &str = ".fjord/index.db";

/// Version of the database layout. A different stored version means the
/// index is dropped and rebuilt on open.
pub const SCHEMA_VERSION: i64 = 1;

/// Why an index operation failed.
#[derive(Debug)]
pub enum IndexError {
    /// The database reported an error.
    Sqlite(rusqlite::Error),
    /// Git could not list the vault's files.
    Git(GitError),
    /// A file could not be read.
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
            IndexError::Git(e) => write!(f, "{e}"),
            IndexError::Io { path, source } => write!(f, "cannot read {path}: {source}"),
        }
    }
}

impl std::error::Error for IndexError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            IndexError::Sqlite(e) => Some(e),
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
    /// SHA-256 of the file's plaintext, for duplicate detection.
    pub sha256: String,
    /// Size in bytes.
    pub size: u64,
    /// When this version was indexed.
    pub indexed_at: String,
}

/// What a sync changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Paths indexed for the first time.
    pub added: Vec<String>,
    /// Paths whose blob OID changed and were re-read.
    pub updated: Vec<String>,
    /// Paths no longer in the vault.
    pub removed: Vec<String>,
    /// Files whose blob OID matched and were not read.
    pub unchanged: usize,
}

impl SyncReport {
    /// Whether the sync changed anything.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.updated.is_empty() && self.removed.is_empty()
    }
}

/// An open index for one vault.
#[derive(Debug)]
pub struct Index {
    conn: Connection,
    root: PathBuf,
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
        migrate(&conn)?;
        Ok(Self {
            conn,
            root: root.to_path_buf(),
        })
    }

    /// Bring the index up to date with the vault's working tree.
    pub fn sync(
        &mut self,
        manifest: &Manifest,
        rules: &IgnoreRules,
    ) -> Result<SyncReport, IndexError> {
        let current: BTreeMap<String, (Zone, String)> = Git::at(&self.root)
            .blob_oids()?
            .into_iter()
            .filter_map(|(path, oid)| {
                indexable(&path, manifest, rules).map(|zone| (path, (zone, oid)))
            })
            .collect();

        let tx = self.conn.transaction()?;
        let stored: BTreeMap<String, String> = {
            let mut stmt = tx.prepare("SELECT path, blob_oid FROM documents")?;
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?
        };

        let mut report = SyncReport::default();
        let now = now();
        for (path, (zone, oid)) in &current {
            match stored.get(path) {
                Some(old) if old == oid => report.unchanged += 1,
                existing => {
                    let (sha256, size) = hash_file(&self.root, path)?;
                    tx.execute(
                        "INSERT INTO documents (path, zone, blob_oid, sha256, size, indexed_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                         ON CONFLICT(path) DO UPDATE SET zone = ?2, blob_oid = ?3,
                           sha256 = ?4, size = ?5, indexed_at = ?6",
                        params![
                            path,
                            zone.as_str(),
                            oid,
                            sha256,
                            i64::try_from(size).unwrap_or(i64::MAX),
                            now
                        ],
                    )?;
                    if existing.is_some() {
                        report.updated.push(path.clone());
                    } else {
                        report.added.push(path.clone());
                    }
                }
            }
        }
        for path in stored.keys().filter(|p| !current.contains_key(*p)) {
            tx.execute("DELETE FROM documents WHERE path = ?1", params![path])?;
            report.removed.push(path.clone());
        }
        tx.commit()?;
        Ok(report)
    }

    /// The indexed document at `path`, if any.
    pub fn document(&self, path: &str) -> Result<Option<Document>, IndexError> {
        Ok(self
            .conn
            .query_row(
                "SELECT path, zone, blob_oid, sha256, size, indexed_at
                 FROM documents WHERE path = ?1",
                params![path],
                row_to_document,
            )
            .optional()?)
    }

    /// All indexed documents, ordered by path.
    pub fn documents(&self) -> Result<Vec<Document>, IndexError> {
        let mut stmt = self.conn.prepare(
            "SELECT path, zone, blob_oid, sha256, size, indexed_at
             FROM documents ORDER BY path",
        )?;
        let docs = stmt
            .query_map([], row_to_document)?
            .collect::<Result<_, _>>()?;
        Ok(docs)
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
        conn.execute_batch(
            "DROP TABLE IF EXISTS documents;
             CREATE TABLE documents (
               path TEXT PRIMARY KEY,
               zone TEXT NOT NULL,
               blob_oid TEXT NOT NULL,
               sha256 TEXT NOT NULL,
               size INTEGER NOT NULL,
               indexed_at TEXT NOT NULL
             );
             CREATE INDEX documents_sha256 ON documents (sha256);",
        )?;
        conn.execute(
            "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![SCHEMA_VERSION.to_string()],
        )?;
    }
    Ok(())
}

fn row_to_document(row: &rusqlite::Row<'_>) -> rusqlite::Result<Document> {
    let zone: String = row.get(1)?;
    Ok(Document {
        path: row.get(0)?,
        zone: Zone::ALL
            .into_iter()
            .find(|z| z.as_str() == zone)
            .unwrap_or(Zone::Raw),
        blob_oid: row.get(2)?,
        sha256: row.get(3)?,
        size: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
        indexed_at: row.get(5)?,
    })
}

/// The zone of an indexable path, or `None` for files the index skips:
/// outside the zones, dotfiles or dot-folders, raw sidecars and
/// `.fjordignore` matches.
pub fn indexable(path: &str, manifest: &Manifest, rules: &IgnoreRules) -> Option<Zone> {
    let (first, rest) = path.split_once('/')?;
    let zone = Zone::ALL
        .into_iter()
        .find(|z| manifest.paths.dir(*z) == first)?;
    if rest.split('/').any(|part| part.starts_with('.')) {
        return None;
    }
    if zone == Zone::Raw && is_sidecar(path) {
        return None;
    }
    if rules.is_ignored(path, false) {
        return None;
    }
    Some(zone)
}

fn hash_file(root: &Path, path: &str) -> Result<(String, u64), IndexError> {
    let io_err = |source| IndexError::Io {
        path: path.to_string(),
        source,
    };
    let mut file = File::open(root.join(path)).map_err(io_err)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    let hex = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((hex, size))
}

fn now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Timestamp::from_unix_seconds(secs).to_string()
}
