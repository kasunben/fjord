//! Bringing the index up to date with the working tree.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use fjord_core::{
    access::Sensitivity,
    extract::{Kind, LabelProblem, extract, kind_of, label_problem, sensitivity_of},
    ignore::IgnoreRules,
    manifest::Manifest,
    sidecar::{Sidecar, is_sidecar, sidecar_path},
    time::Timestamp,
    zone::Zone,
};
use fjord_git::{Git, sidecar::read_sidecar};
use rusqlite::{Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use crate::{CACHE_DIR, Index, IndexError};

/// What a sync changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Paths indexed for the first time.
    pub added: Vec<String>,
    /// Paths whose file or sidecar changed and were re-read.
    pub updated: Vec<String>,
    /// Paths no longer in the vault.
    pub removed: Vec<String>,
    /// Files whose blob OIDs matched and were not read.
    pub unchanged: usize,
}

impl SyncReport {
    /// Whether the sync changed anything.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.updated.is_empty() && self.removed.is_empty()
    }
}

/// A file to index, as Git sees it now.
struct Current {
    zone: Zone,
    oid: String,
    meta_oid: Option<String>,
}

impl Index {
    /// Bring the index up to date with the vault's working tree.
    pub fn sync(
        &mut self,
        manifest: &Manifest,
        rules: &IgnoreRules,
    ) -> Result<SyncReport, IndexError> {
        self.sync_files(manifest, rules, false)
    }

    /// A sync that first, if `afresh`, empties the index in the same
    /// transaction, so that every file is read and extracted again.
    pub(crate) fn sync_files(
        &mut self,
        manifest: &Manifest,
        rules: &IgnoreRules,
        afresh: bool,
    ) -> Result<SyncReport, IndexError> {
        let oids = self.git.blob_oids()?;
        let current: BTreeMap<String, Current> = oids
            .iter()
            .filter_map(|(path, oid)| {
                let zone = indexable(path, manifest, rules)?;
                let meta_oid = (zone == Zone::Raw)
                    .then(|| {
                        let listed = oids.get(&sidecar_path(path)).cloned();
                        listed.or_else(|| unlisted_key(&read_sidecar(&self.root, path)))
                    })
                    .flatten();
                Some((
                    path.clone(),
                    Current {
                        zone,
                        oid: oid.clone(),
                        meta_oid,
                    },
                ))
            })
            .collect();

        let cache = self.root.join(CACHE_DIR);
        fs::create_dir_all(&cache).map_err(|source| IndexError::Io {
            path: CACHE_DIR.into(),
            source,
        })?;

        // Take the write lock now, so a concurrent sync waits its turn.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if afresh {
            crate::create_tables(&tx)?;
        }
        let stored: BTreeMap<String, (String, Option<String>)> = {
            let mut stmt = tx.prepare("SELECT path, blob_oid, meta_oid FROM documents")?;
            stmt.query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
                .collect::<Result<_, _>>()?
        };

        let mut report = SyncReport::default();
        let now = now();
        for (path, cur) in &current {
            match stored.get(path) {
                Some((oid, meta)) if *oid == cur.oid && *meta == cur.meta_oid => {
                    report.unchanged += 1;
                }
                existing => {
                    index_file(&tx, &self.root, path, cur, &now, afresh)?;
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
            tx.execute("DELETE FROM fts WHERE path = ?1", params![path])?;
            report.removed.push(path.clone());
        }
        let keep: BTreeSet<String> = {
            let mut stmt = tx.prepare("SELECT sha256 FROM documents WHERE searchable = 1")?;
            stmt.query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        tx.commit()?;
        // Deleted text stays in the database files until the write-ahead log
        // is folded back and emptied. A reader in the way leaves that to a
        // later sync, so failing here is not an error.
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        prune_cache(&cache, &keep);
        Ok(report)
    }
}

/// Read one file, extract its text, and write its rows and cache entry. An
/// entry already cached for the same content is kept unless `afresh`.
fn index_file(
    tx: &Transaction<'_>,
    root: &Path,
    path: &str,
    cur: &Current,
    now: &str,
    afresh: bool,
) -> Result<(), IndexError> {
    let bytes = fs::read(root.join(path)).map_err(|source| IndexError::Io {
        path: path.into(),
        source,
    })?;
    let sha256 = sha256_hex(&bytes);

    let sidecar = if cur.zone == Zone::Raw {
        read_sidecar(root, path)
    } else {
        Sidecar::Absent
    };
    let metadata = sidecar.metadata();
    let name = path.rsplit('/').next().unwrap_or(path);
    let extracted = extract(name, &bytes, &sidecar);
    let sensitivity = sensitivity_of(extracted.as_ref(), &sidecar);
    // Secret notes are never indexed (SPEC.md §9.2): no text, no cache.
    let searchable = extracted.is_some() && sensitivity != Sensitivity::Secret;

    tx.execute("DELETE FROM fts WHERE path = ?1", params![path])?;
    if let (true, Some(e)) = (searchable, &extracted) {
        tx.execute(
            "INSERT INTO fts (path, title, tags, body) VALUES (?1, ?2, ?3, ?4)",
            params![path, e.title, e.tags.join(" "), e.body],
        )?;
        let file = root.join(CACHE_DIR).join(format!("{sha256}.txt"));
        if afresh || !file.exists() {
            fs::write(&file, &e.body).map_err(|source| IndexError::Io {
                path: format!("{CACHE_DIR}/{sha256}.txt"),
                source,
            })?;
        }
    }
    // A secret note keeps its id and date only: nothing taken from its text.
    let open = sensitivity != Sensitivity::Secret;
    let from_text = extracted.as_ref().filter(|_| open);
    let title = from_text.map(|e| e.title.clone());
    let note_type = from_text.and_then(|e| e.note_type.clone());
    let tags: &[String] = match (&extracted, metadata) {
        _ if !open => &[],
        (Some(e), _) => &e.tags,
        (None, Some(s)) => &s.tags,
        (None, None) => &[],
    };
    let tags = serde_json::Value::from(tags.to_vec()).to_string();
    let id = metadata
        .map(|s| s.id.clone())
        .or_else(|| extracted.as_ref().and_then(|e| e.id.clone()));
    let date = metadata
        .map(|s| s.captured_at.clone())
        .or_else(|| extracted.as_ref().and_then(|e| e.date.clone()));
    tx.execute(
        "INSERT OR REPLACE INTO documents (path, zone, blob_oid, meta_oid, sha256, size,
           indexed_at, title, sensitivity, searchable, note_id, tags, note_type, date,
           date_unix)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            path,
            cur.zone.as_str(),
            cur.oid,
            cur.meta_oid,
            sha256,
            i64::try_from(bytes.len()).unwrap_or(i64::MAX),
            now,
            title,
            sensitivity.as_str(),
            searchable,
            id,
            tags,
            note_type,
            date.as_ref().map(|d| d.as_str()),
            date.as_ref().map(|d| d.unix_seconds())
        ],
    )?;
    Ok(())
}

/// The files that count as `secret` only because a label cannot be read,
/// ordered by path. This reads the working tree as a sync would, and neither
/// opens nor changes the index.
pub fn unreadable_labels(
    git: &Git,
    manifest: &Manifest,
    rules: &IgnoreRules,
) -> Result<Vec<(String, LabelProblem)>, IndexError> {
    let root = git.dir();
    let mut found = Vec::new();
    for path in git.blob_oids()?.into_keys() {
        let Some(zone) = indexable(&path, manifest, rules) else {
            continue;
        };
        let sidecar = if zone == Zone::Raw {
            read_sidecar(root, &path)
        } else {
            Sidecar::Absent
        };
        let name = path.rsplit('/').next().unwrap_or(&path);
        // Only Markdown carries a label of its own.
        let bytes = if kind_of(name) == Some(Kind::Markdown) {
            fs::read(root.join(&path)).map_err(|source| IndexError::Io {
                path: path.clone(),
                source,
            })?
        } else {
            Vec::new()
        };
        if let Some(problem) = label_problem(name, &bytes, &sidecar) {
            found.push((path, problem));
        }
    }
    Ok(found)
}

/// A change key for a sidecar Git gives no OID for (ignored, a symlink or a
/// folder), so that its raw file is read again when it appears or changes.
fn unlisted_key(sidecar: &Sidecar) -> Option<String> {
    match sidecar {
        Sidecar::Absent => None,
        Sidecar::Unreadable => Some("unreadable".into()),
        Sidecar::Read(metadata) => Some(format!(
            "unlisted:{}",
            sha256_hex(metadata.to_json_pretty().as_bytes())
        )),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Remove cache files no searchable document refers to any more.
fn prune_cache(cache: &Path, keep: &BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(sha) = name.strip_suffix(".txt")
            && !keep.contains(sha)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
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

fn now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Timestamp::from_unix_seconds(secs).to_string()
}
