//! Integration tests for the Git wrapper, isolated from the user's Git config.

use std::fs;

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
    git.add(["a.txt"]).unwrap();
    git.commit("first").unwrap();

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
    git.add(["a.txt"]).unwrap();
    git.commit("first").unwrap();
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
