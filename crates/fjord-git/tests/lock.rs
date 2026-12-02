//! Tests for the single-writer vault lock and path-limited commits.

use std::{
    fs,
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use fjord_git::{Git, LockError, VaultLock};

fn vault_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".fjord")).unwrap();
    dir
}

fn git(dir: &Path) -> Git {
    Git::at(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
}

#[test]
fn second_writer_fails_cleanly_while_held() {
    let dir = vault_dir();
    let held = VaultLock::acquire(dir.path(), Duration::ZERO).unwrap();

    let start = Instant::now();
    let err = VaultLock::acquire(dir.path(), Duration::from_millis(150)).unwrap_err();
    assert!(start.elapsed() >= Duration::from_millis(150));
    match &err {
        LockError::Held { holder, .. } => {
            let expected = format!("pid {}", std::process::id());
            assert_eq!(holder.as_deref(), Some(expected.as_str()));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(err.to_string().contains("busy"));
    drop(held);

    // Released: the next writer gets it at once.
    VaultLock::acquire(dir.path(), Duration::ZERO).unwrap();
}

#[test]
fn waiting_writer_gets_the_lock_when_released() {
    let dir = vault_dir();
    let held = VaultLock::acquire(dir.path(), Duration::ZERO).unwrap();
    let root = dir.path().to_path_buf();
    let (tx, rx) = mpsc::channel();
    let waiter = thread::spawn(move || {
        let lock = VaultLock::acquire(&root, Duration::from_secs(5));
        tx.send(()).unwrap();
        lock.map(drop)
    });
    thread::sleep(Duration::from_millis(200));
    assert!(rx.try_recv().is_err(), "waiter must still be waiting");
    drop(held);
    waiter.join().unwrap().unwrap();
}

#[test]
fn lock_file_is_kept_after_release() {
    let dir = vault_dir();
    let lock = VaultLock::acquire(dir.path(), Duration::ZERO).unwrap();
    let path = lock.path().to_path_buf();
    drop(lock);
    assert!(path.exists());
}

#[test]
fn missing_fjord_folder_is_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let err = VaultLock::acquire(dir.path(), Duration::ZERO).unwrap_err();
    assert!(matches!(err, LockError::Io(_)));
}

#[test]
fn commit_paths_leaves_other_staged_changes_alone() {
    let dir = tempfile::tempdir().unwrap();
    let g = git(dir.path());
    g.init("main").unwrap();
    fs::write(dir.path().join("seed"), "").unwrap();
    g.commit_paths(&["seed"], "seed", fjord_git::DEFAULT_WAIT)
        .unwrap();

    fs::write(dir.path().join("mine.md"), "a person's staged edit").unwrap();
    g.add(["mine.md"], fjord_git::DEFAULT_WAIT).unwrap();
    fs::write(dir.path().join("fjord.md"), "fjord's change").unwrap();

    g.commit_paths(
        &["fjord.md"],
        "fjord: capture 1 item",
        fjord_git::DEFAULT_WAIT,
    )
    .unwrap();

    let committed = g.run("show", ["--name-only", "--format=", "HEAD"]).unwrap();
    assert_eq!(committed.trim(), "fjord.md");
    let staged = g.run("diff", ["--cached", "--name-only"]).unwrap();
    assert_eq!(
        staged.trim(),
        "mine.md",
        "the person's staged file stays staged"
    );
}

#[test]
fn unstage_rolls_back_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let g = git(dir.path());
    g.init("main").unwrap();
    fs::write(dir.path().join("seed"), "").unwrap();
    g.commit_paths(&["seed"], "seed", fjord_git::DEFAULT_WAIT)
        .unwrap();
    fs::write(dir.path().join("a.md"), "x").unwrap();
    g.add(["a.md"], fjord_git::DEFAULT_WAIT).unwrap();
    g.unstage(&["a.md"], fjord_git::DEFAULT_WAIT).unwrap();
    assert_eq!(g.run("diff", ["--cached", "--name-only"]).unwrap(), "");
    assert!(g.head_short().unwrap().len() >= 7);
}
