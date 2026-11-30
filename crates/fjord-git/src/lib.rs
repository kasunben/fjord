//! Git operations for Fjord vaults: clean/smudge/textconv filters, merge driver and sync.
//!
//! Fjord drives the system `git` binary. Every argument is passed as its own
//! element through [`std::process::Command::args`]; nothing is ever run
//! through a shell (`AGENTS.md` invariant 5).

mod lock;

pub use lock::{DEFAULT_WAIT, LOCK_FILE, LockError, VaultLock};

use std::{
    ffi::OsStr,
    fmt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// Author used for a commit when the user has no Git identity configured.
pub const FALLBACK_NAME: &str = "Fjord";

/// Email used for a commit when the user has no Git identity configured.
pub const FALLBACK_EMAIL: &str = "fjord@localhost";

/// Environment variables that could redirect Git away from the vault.
const REDIRECTING_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];

/// Why a Git operation failed.
#[derive(Debug)]
pub enum GitError {
    /// The `git` binary could not be started.
    NotInstalled(std::io::Error),
    /// Git ran and reported an error.
    Failed {
        /// The Git subcommand, e.g. `commit`.
        subcommand: String,
        /// Git's error output, trimmed.
        stderr: String,
    },
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitError::NotInstalled(e) => write!(
                f,
                "Git is not installed or not on PATH ({e}). Install Git and try again."
            ),
            GitError::Failed { subcommand, stderr } => {
                write!(f, "git {subcommand} failed: {stderr}")
            }
        }
    }
}

impl std::error::Error for GitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            GitError::NotInstalled(e) => Some(e),
            GitError::Failed { .. } => None,
        }
    }
}

/// A Git working tree at a fixed path.
#[derive(Debug, Clone)]
pub struct Git {
    dir: PathBuf,
    env: Vec<(String, String)>,
}

impl Git {
    /// Operate on the working tree at `dir`.
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            env: Vec::new(),
        }
    }

    /// Set an environment variable for every Git command this value runs,
    /// e.g. `GIT_CONFIG_GLOBAL` to isolate tests from the user's config.
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// The working tree path.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The installed Git version string, e.g. `git version 2.47.0`.
    pub fn version() -> Result<String, GitError> {
        let output = base_command()
            .arg("--version")
            .output()
            .map_err(GitError::NotInstalled)?;
        check("--version", output)
    }

    /// Create a repository with `branch` as its first branch.
    pub fn init(&self, branch: &str) -> Result<(), GitError> {
        let flag = format!("--initial-branch={branch}");
        self.run("init", ["--quiet", flag.as_str()]).map(drop)
    }

    /// Stage the given paths, relative to the working tree.
    pub fn add<I, S>(&self, paths: I) -> Result<(), GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut args: Vec<std::ffi::OsString> = vec!["--".into()];
        args.extend(paths.into_iter().map(|p| p.as_ref().to_os_string()));
        self.run("add", args).map(drop)
    }

    /// Whether Git has a user name and email to author commits with.
    pub fn has_identity(&self) -> bool {
        ["user.name", "user.email"].iter().all(|key| {
            self.run("config", ["--get", key])
                .is_ok_and(|v| !v.trim().is_empty())
        })
    }

    /// Stage `paths` and commit exactly those paths, leaving anything else
    /// a person has staged untouched (`git commit -- <paths>`).
    pub fn commit_paths<S: AsRef<str>>(&self, paths: &[S], message: &str) -> Result<(), GitError> {
        let paths: Vec<&str> = paths.iter().map(AsRef::as_ref).collect();
        self.add(&paths)?;
        let mut command = self.commit_command();
        command
            .args(["commit", "--quiet", "-m", message, "--"])
            .args(&paths);
        let output = command.output().map_err(GitError::NotInstalled)?;
        check("commit", output).map(drop)
    }

    /// Unstage `paths` (used to roll back a failed operation).
    pub fn unstage<S: AsRef<str>>(&self, paths: &[S]) -> Result<(), GitError> {
        let mut args = vec!["--quiet", "--"];
        args.extend(paths.iter().map(AsRef::as_ref));
        self.run("reset", args).map(drop)
    }

    /// The current commit id, abbreviated.
    pub fn head_short(&self) -> Result<String, GitError> {
        Ok(self
            .run("rev-parse", ["--short", "HEAD"])?
            .trim()
            .to_string())
    }

    /// Add a remote.
    pub fn remote_add(&self, name: &str, url: &str) -> Result<(), GitError> {
        self.run("remote", ["add", "--", name, url]).map(drop)
    }

    /// Run `git <subcommand> <args>` in the working tree and return stdout.
    pub fn run<I, S>(&self, subcommand: &str, args: I) -> Result<String, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let output = self
            .command()
            .arg(subcommand)
            .args(args)
            .output()
            .map_err(GitError::NotInstalled)?;
        check(subcommand, output)
    }

    /// A `git` command that authors commits as [`FALLBACK_NAME`] when the
    /// user has no Git identity.
    fn commit_command(&self) -> Command {
        let mut command = self.command();
        if !self.has_identity() {
            command
                .arg("-c")
                .arg(format!("user.name={FALLBACK_NAME}"))
                .arg("-c")
                .arg(format!("user.email={FALLBACK_EMAIL}"));
        }
        command
    }

    fn command(&self) -> Command {
        let mut command = base_command();
        command.current_dir(&self.dir);
        command.envs(self.env.iter().map(|(k, v)| (k, v)));
        command
    }
}

fn base_command() -> Command {
    let mut command = Command::new("git");
    for var in REDIRECTING_ENV {
        command.env_remove(var);
    }
    command
}

fn check(subcommand: &str, output: Output) -> Result<String, GitError> {
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(GitError::Failed {
            subcommand: subcommand.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        })
    }
}
