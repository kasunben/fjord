//! Incremental sync tests: only files whose blob OID changed are re-read.

use std::{fs, path::Path};

use fjord_core::{
    ignore::IgnoreRules,
    manifest::Manifest,
    vault::{InitOptions, plan_init},
    zone::Zone,
};
use fjord_git::Git;
use fjord_index::{Index, SyncReport};

struct Vault {
    _tmp: tempfile::TempDir,
    manifest: Manifest,
    git: Git,
}

impl Vault {
    /// A committed vault with raw/stdin, wiki and out, plus some files.
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let plan = plan_init(InitOptions {
            vault_id: "01JDX5W6Q8T2Z3N4M5P6R7S8T9".into(),
            device_id: "k7f3ab".into(),
            device_name: "Test".into(),
            raw_dir: "stdin".into(),
            out_dir: "out".into(),
        })
        .unwrap();
        for dir in &plan.dirs {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in &plan.files {
            fs::write(root.join(&file.path), &file.contents).unwrap();
        }
        let git = Git::at(&root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        git.init("main").unwrap();
        let v = Self {
            _tmp: tmp,
            manifest: plan.manifest.clone(),
            git,
        };
        v.write("stdin/cli/a.md", "alpha");
        v.write("stdin/cli/a.md.meta.json", "{}");
        v.write("wiki/concepts/b.md", "# Beta");
        v.write("wiki/c.md", "gamma");
        v.write("out/report.pdf", "%PDF");
        let mut paths: Vec<&str> = plan.committed_paths().collect();
        paths.extend([
            "stdin/cli/a.md",
            "stdin/cli/a.md.meta.json",
            "wiki/concepts/b.md",
            "wiki/c.md",
            "out/report.pdf",
        ]);
        v.git.commit_paths(&paths, "seed").unwrap();
        v
    }

    fn root(&self) -> &Path {
        self.git.dir()
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.root().join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }

    fn sync(&self, index: &mut Index) -> SyncReport {
        let rules =
            IgnoreRules::parse(&fs::read_to_string(self.root().join(".fjordignore")).unwrap());
        index.sync(&self.manifest, &rules).unwrap()
    }

    fn index(&self) -> Index {
        Index::open(self.root()).unwrap()
    }
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|i| i.to_string()).collect()
}

#[test]
fn first_sync_indexes_zone_files_only() {
    let v = Vault::new();
    let mut index = v.index();
    let report = v.sync(&mut index);
    assert_eq!(
        report.added,
        s(&[
            "out/report.pdf",
            "stdin/cli/a.md",
            "wiki/c.md",
            "wiki/concepts/b.md"
        ])
    );
    assert!(report.updated.is_empty() && report.removed.is_empty());

    let doc = index.document("stdin/cli/a.md").unwrap().unwrap();
    assert_eq!(doc.zone, Zone::Raw);
    assert_eq!(doc.size, 5);
    assert_eq!(
        doc.sha256,
        "8ed3f6ad685b959ead7022518e1af76cd816f8e8ec7ccdda1ed4018e8f2223f8"
    );
    let oid = v.git.run("hash-object", ["stdin/cli/a.md"]).unwrap();
    assert_eq!(doc.blob_oid, oid.trim());
    assert_eq!(index.document("wiki/.gitkeep").unwrap(), None);
    assert_eq!(index.document("stdin/cli/a.md.meta.json").unwrap(), None);
}

#[test]
fn second_sync_reads_nothing() {
    let v = Vault::new();
    let mut index = v.index();
    v.sync(&mut index);
    let report = v.sync(&mut index);
    assert!(report.is_empty(), "{report:?}");
    assert_eq!(report.unchanged, 4);
}

#[test]
fn modifying_one_file_reindexes_only_that_file() {
    let v = Vault::new();
    let mut index = v.index();
    v.sync(&mut index);
    let before = index.documents().unwrap();

    v.write("wiki/c.md", "gamma, edited");
    let report = v.sync(&mut index);
    assert_eq!(report.updated, s(&["wiki/c.md"]));
    assert!(report.added.is_empty() && report.removed.is_empty());
    assert_eq!(report.unchanged, 3);

    let after = index.documents().unwrap();
    for (old, new) in before.iter().zip(&after) {
        if new.path == "wiki/c.md" {
            assert_ne!(old.blob_oid, new.blob_oid);
            assert_ne!(old.sha256, new.sha256);
        } else {
            assert_eq!(old, new, "{} must be untouched", new.path);
        }
    }
}

#[test]
fn adds_removes_and_renames() {
    let v = Vault::new();
    let mut index = v.index();
    v.sync(&mut index);

    v.write("wiki/new page.md", "new");
    fs::remove_file(v.root().join("out/report.pdf")).unwrap();
    fs::rename(
        v.root().join("wiki/concepts/b.md"),
        v.root().join("wiki/concepts/beta.md"),
    )
    .unwrap();
    let report = v.sync(&mut index);
    assert_eq!(
        report.added,
        s(&["wiki/concepts/beta.md", "wiki/new page.md"])
    );
    assert_eq!(report.removed, s(&["out/report.pdf", "wiki/concepts/b.md"]));
    assert!(report.updated.is_empty());
    assert_eq!(report.unchanged, 2);
}

#[test]
fn committing_a_change_needs_no_reindex() {
    let v = Vault::new();
    let mut index = v.index();
    v.write("wiki/c.md", "edited");
    v.sync(&mut index);
    v.git.commit_paths(&["wiki/c.md"], "edit").unwrap();
    // Same content, now from Git's index instead of a fresh hash: same OID.
    assert!(v.sync(&mut index).is_empty());
}

#[test]
fn skips_dotfiles_and_ignored_files() {
    let v = Vault::new();
    v.write("wiki/.obsidian/workspace.json", "{}");
    v.write("wiki/draft.tmp", "x");
    v.write("raw/not-a-zone.md", "x");
    v.write("notes.md", "outside any zone");
    let mut index = v.index();
    let report = v.sync(&mut index);
    assert_eq!(report.added.len(), 4, "{:?}", report.added);
}

#[test]
fn duplicates_are_found_by_plaintext_hash() {
    let v = Vault::new();
    v.write("out/copy.md", "gamma");
    let mut index = v.index();
    v.sync(&mut index);
    assert_eq!(
        index.duplicates_of("wiki/c.md").unwrap(),
        s(&["out/copy.md"])
    );
    assert!(index.duplicates_of("stdin/cli/a.md").unwrap().is_empty());
}

#[test]
fn index_survives_reopen_and_rebuilds_on_schema_change() {
    let v = Vault::new();
    {
        let mut index = v.index();
        v.sync(&mut index);
    }
    let mut index = v.index();
    assert!(
        v.sync(&mut index).is_empty(),
        "reopened index is still current"
    );
    drop(index);

    let conn = rusqlite::Connection::open(v.root().join(fjord_index::INDEX_FILE)).unwrap();
    conn.execute(
        "UPDATE meta SET value = '0' WHERE key = 'schema_version'",
        [],
    )
    .unwrap();
    drop(conn);
    let mut index = v.index();
    assert_eq!(v.sync(&mut index).added.len(), 4, "old schema is rebuilt");
}
