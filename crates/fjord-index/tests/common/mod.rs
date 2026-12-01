//! Shared test vault for the index tests.
#![allow(dead_code)]

use std::{fs, path::Path};

use fjord_core::{
    ignore::IgnoreRules,
    manifest::Manifest,
    vault::{InitOptions, plan_init},
};
use fjord_git::Git;
use fjord_index::{Index, SyncReport};

pub struct Vault {
    _tmp: tempfile::TempDir,
    pub manifest: Manifest,
    pub git: Git,
}

impl Vault {
    /// A committed vault with raw/stdin, wiki and out, plus some files.
    pub fn new() -> Self {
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
        v.write(
            "stdin/cli/a.md.meta.json",
            r#"{"id":"01JDX5Z0000000000000000001","client":"cli","device_id":"k7f3ab","captured_at":"2026-11-30T19:00:00Z"}"#,
        );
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
        v.git
            .commit_paths(&paths, "seed", fjord_git::DEFAULT_WAIT)
            .unwrap();
        v
    }

    pub fn root(&self) -> &Path {
        self.git.dir()
    }

    pub fn write(&self, path: &str, text: &str) {
        let full = self.root().join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }

    pub fn sync(&self, index: &mut Index) -> SyncReport {
        let rules =
            IgnoreRules::parse(&fs::read_to_string(self.root().join(".fjordignore")).unwrap());
        index.sync(&self.manifest, &rules).unwrap()
    }

    pub fn index(&self) -> Index {
        Index::open(self.root()).unwrap()
    }
}

/// Fail if `word` is anywhere in the index database or its cache.
pub fn assert_not_on_disk(v: &Vault, word: &str) {
    for dir in [".fjord", fjord_index::CACHE_DIR] {
        for entry in fs::read_dir(v.root().join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let bytes = fs::read(&path).unwrap();
                assert!(
                    !bytes.windows(word.len()).any(|w| w == word.as_bytes()),
                    "{word} is still in {}",
                    path.display()
                );
            }
        }
    }
}
