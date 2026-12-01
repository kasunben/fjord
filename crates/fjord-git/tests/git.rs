//! Integration tests for the Git wrapper, isolated from the user's Git config.

use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use fjord_git::{FALLBACK_EMAIL, Git, GitError};

/// A Git wrapper that ignores the user's global and system config.
fn git(dir: &std::path::Path) -> Git {
    Git::at(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
}

#[test]
fn init_add_commit_without_identity_uses_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let git = git(dir.path());
    git.init("main").unwrap();
    assert!(!git.has_identity());

    fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
    git.commit_paths(&["a.txt"], "first", fjord_git::DEFAULT_WAIT)
        .unwrap();

    let author = git.run("log", ["-1", "--format=%ae %s"]).unwrap();
    assert_eq!(author.trim(), format!("{FALLBACK_EMAIL} first"));
    let branch = git.run("branch", ["--show-current"]).unwrap();
    assert_eq!(branch.trim(), "main");
}

#[test]
fn commit_uses_configured_identity() {
    let dir = tempfile::tempdir().unwrap();
    let git = git(dir.path());
    git.init("main").unwrap();
    git.run("config", ["user.name", "Test User"]).unwrap();
    git.run("config", ["user.email", "test@example.com"])
        .unwrap();
    assert!(git.has_identity());

    fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
    git.commit_paths(&["a.txt"], "first", fjord_git::DEFAULT_WAIT)
        .unwrap();
    let author = git.run("log", ["-1", "--format=%ae"]).unwrap();
    assert_eq!(author.trim(), "test@example.com");
}

#[test]
fn remote_add_treats_dash_values_as_data() {
    let dir = tempfile::tempdir().unwrap();
    let git = git(dir.path());
    git.init("main").unwrap();
    git.remote_add("origin", "--upload-pack=touch pwned")
        .unwrap();
    let url = git.run("remote", ["get-url", "origin"]).unwrap();
    assert_eq!(url.trim(), "--upload-pack=touch pwned");
    assert!(!dir.path().join("pwned").exists());
}

#[test]
fn failures_report_subcommand() {
    let dir = tempfile::tempdir().unwrap();
    let err = git(dir.path()).run("log", ["-1"]).unwrap_err();
    assert!(matches!(err, GitError::Failed { ref subcommand, .. } if subcommand == "log"));
}

#[test]
fn version_is_available() {
    assert!(Git::version().unwrap().starts_with("git version"));
}

#[test]
fn status_upstream_and_log() {
    let dir = tempfile::tempdir().unwrap();
    let g = git(dir.path());
    g.init("main").unwrap();
    fs::write(dir.path().join("a.txt"), "a").unwrap();
    g.commit_paths(&["a.txt"], "first", fjord_git::DEFAULT_WAIT)
        .unwrap();
    assert_eq!(g.branch().unwrap().as_deref(), Some("main"));
    assert_eq!(g.ahead_of_upstream().unwrap(), None);
    assert_eq!(g.remote_url("origin"), None);

    fs::write(dir.path().join("a.txt"), "changed").unwrap();
    fs::write(dir.path().join("new file.md"), "n").unwrap();
    let mut entries = g.status_entries().unwrap();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let got: Vec<(&str, &str)> = entries
        .iter()
        .map(|e| (e.code.as_str(), e.path.as_str()))
        .collect();
    assert_eq!(got, [(" M", "a.txt"), ("??", "new file.md")]);

    // A local bare remote with an upstream.
    let bare = tempfile::tempdir().unwrap();
    git(bare.path()).run("init", ["--quiet", "--bare"]).unwrap();
    g.remote_add("origin", bare.path().to_str().unwrap())
        .unwrap();
    g.run("push", ["--quiet", "-u", "origin", "main"]).unwrap();
    assert_eq!(g.upstream().as_deref(), Some("origin/main"));
    assert_eq!(g.ahead_of_upstream().unwrap(), Some(0));
    g.commit_paths(
        &["a.txt"],
        "second: with | odd chars",
        fjord_git::DEFAULT_WAIT,
    )
    .unwrap();
    assert_eq!(g.ahead_of_upstream().unwrap(), Some(1));

    let log = g.log(10).unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].subject, "second: with | odd chars");
    assert_eq!(log[1].subject, "first");
    assert_eq!(log[0].email, fjord_git::FALLBACK_EMAIL);
    assert!(log[0].commit.starts_with(&log[0].short));
    assert_eq!(g.log(1).unwrap().len(), 1);
}

#[test]
fn blob_oids_cover_clean_dirty_untracked_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let g = git(dir.path());
    g.init("main").unwrap();
    for name in ["clean.md", "dirty.md", "gone.md"] {
        fs::write(dir.path().join(name), name).unwrap();
    }
    fs::write(dir.path().join(".gitignore"), "ignored.md\n").unwrap();
    g.commit_paths(
        &["clean.md", "dirty.md", "gone.md", ".gitignore"],
        "seed",
        fjord_git::DEFAULT_WAIT,
    )
    .unwrap();
    fs::write(dir.path().join("dirty.md"), "changed").unwrap();
    fs::remove_file(dir.path().join("gone.md")).unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("sub/new file.md"), "new").unwrap();
    fs::write(dir.path().join("ignored.md"), "x").unwrap();

    let oids = g.blob_oids().unwrap();
    let paths: Vec<&str> = oids.keys().map(String::as_str).collect();
    assert_eq!(
        paths,
        [".gitignore", "clean.md", "dirty.md", "sub/new file.md"]
    );

    // Each OID equals what `git hash-object` gives for the file now.
    for (path, oid) in &oids {
        let expected = g.run("hash-object", [path.as_str()]).unwrap();
        assert_eq!(oid, expected.trim(), "{path}");
    }
}

#[test]
fn hashes_thousands_of_changed_files() {
    let dir = tempfile::tempdir().unwrap();
    let repo = git(dir.path());
    repo.init("main").unwrap();
    // Enough names and ids to fill both pipes to `git hash-object`.
    for n in 0..5000 {
        let name = format!("a-reasonably-long-page-name-number-{n:05}.md");
        fs::write(dir.path().join(name), n.to_string()).unwrap();
    }
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(repo.blob_oids().map(|oids| oids.len())));
    let count = finished
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("hashing finished");
    assert_eq!(count.unwrap(), 5000);
}

/// Give an unchanged file a new time, so `git status` wants to save what it
/// finds in the index, which takes `index.lock`.
fn touch(path: &std::path::Path) {
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

#[test]
fn only_writing_commands_rewrite_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let g = git(dir.path());
    g.init("main").unwrap();
    let page = dir.path().join("page.md");
    fs::write(&page, "text").unwrap();
    g.commit_paths(&["page.md"], "seed", fjord_git::DEFAULT_WAIT)
        .unwrap();
    let index = dir.path().join(".git/index");
    let before = fs::read(&index).unwrap();

    type Call = fn(&Git);
    let calls: [(&str, Call); 3] = [
        ("status_entries", |g| {
            assert!(g.status_entries().unwrap().is_empty())
        }),
        ("is_clean", |g| assert!(g.is_clean("page.md").unwrap())),
        ("blob_oids", |g| assert_eq!(g.blob_oids().unwrap().len(), 1)),
    ];
    for (name, call) in calls {
        touch(&page);
        call(&g);
        assert!(
            fs::read(&index).unwrap() == before,
            "{name} rewrote the index"
        );
    }
    fs::write(&page, "more").unwrap();
    g.commit_paths(&["page.md"], "change", fjord_git::DEFAULT_WAIT)
        .unwrap();
    assert!(fs::read(&index).unwrap() != before, "a commit saves it");
}

/// A repository on `branch` with one commit and one new file, `new.md`.
fn with_a_new_file(branch: &str) -> (tempfile::TempDir, Git) {
    let dir = tempfile::tempdir().unwrap();
    let g = git(dir.path());
    g.init(branch).unwrap();
    fs::write(dir.path().join("seed"), "").unwrap();
    g.commit_paths(&["seed"], "seed", Duration::ZERO).unwrap();
    fs::write(dir.path().join("new.md"), "x").unwrap();
    (dir, g)
}

/// Remove `lock` after a moment, as a program that finishes would.
fn release_soon(lock: PathBuf) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        fs::remove_file(lock).unwrap();
    })
}

fn staged(g: &Git) -> String {
    g.run("diff", ["--cached", "--name-only"]).unwrap()
}

#[test]
fn a_commit_waits_for_the_index_to_be_unlocked() {
    let (dir, g) = with_a_new_file("main");
    let lock = dir.path().join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let release = release_soon(lock);
    let started = Instant::now();
    g.commit_paths(&["new.md"], "new", Duration::from_secs(10))
        .unwrap();
    assert!(started.elapsed() >= Duration::from_millis(300));
    release.join().unwrap();
    assert_eq!(g.log(1).unwrap()[0].subject, "new");
}

#[test]
fn a_commit_gives_up_on_an_index_that_stays_locked() {
    let (dir, g) = with_a_new_file("main");
    let lock = dir.path().join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let wait = Duration::from_millis(300);
    let started = Instant::now();
    let err = g.commit_paths(&["new.md"], "new", wait).unwrap_err();
    assert!(started.elapsed() >= wait);
    assert!(matches!(err, GitError::Busy { .. }), "{err:?}");
    let advice = format!("remove {}.", lock.display());
    assert!(err.to_string().contains(&advice), "{err}");
    assert!(lock.exists(), "another program's lock is never removed");
    assert_eq!(g.log(5).unwrap().len(), 1);

    // Nothing was staged, so there is nothing to wait for when undoing.
    let started = Instant::now();
    g.unstage(&["new.md"], Duration::from_secs(60)).unwrap();
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[test]
fn unstage_waits_when_something_is_staged() {
    let (dir, g) = with_a_new_file("main");
    g.add(["new.md"], Duration::ZERO).unwrap();
    let lock = dir.path().join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let err = g.unstage(&["new.md"], Duration::ZERO).unwrap_err();
    assert!(matches!(err, GitError::Busy { .. }), "{err:?}");
    let release = release_soon(lock);
    g.unstage(&["new.md"], Duration::from_secs(10)).unwrap();
    release.join().unwrap();
    assert_eq!(staged(&g), "");
}

#[test]
fn a_locked_ref_is_not_taken_for_the_index() {
    // A branch called `index` is locked through a file called `index.lock`.
    let (dir, g) = with_a_new_file("index");
    fs::write(dir.path().join(".git/refs/heads/index.lock"), "").unwrap();
    let started = Instant::now();
    let err = g
        .commit_paths(&["new.md"], "new", Duration::from_secs(60))
        .unwrap_err();
    assert!(matches!(err, GitError::Failed { .. }), "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(30), "not retried");
}
