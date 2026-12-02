//! Git operations for Fjord vaults: clean/smudge/textconv filters, merge driver and sync.
//!
//! Fjord drives the system `git` binary. Every argument is passed as its own
//! element through [`std::process::Command::args`]; nothing is ever run
//! through a shell (`AGENTS.md` invariant 5).

pub mod capture;
pub mod ids;
mod lock;
pub mod paths;
pub mod sidecar;
pub mod status;
pub mod vault;
pub mod wiki;

pub use lock::{DEFAULT_WAIT, LOCK_FILE, LockError, VaultLock, wait_from_env};
pub use vault::{Vault, VaultError};

/// An error from a vault operation shared by the CLI and the MCP server.
#[derive(Debug)]
pub enum Error {
    /// The vault could not be opened.
    Vault(VaultError),
    /// Git failed.
    Git(GitError),
    /// The vault lock could not be taken.
    Lock(LockError),
    /// A file or folder could not be read or written.
    Io {
        /// What was being read or written.
        what: String,
        /// The underlying error.
        source: std::io::Error,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Vault(e) => write!(f, "{e}"),
            Error::Git(e) => write!(f, "{e}"),
            Error::Lock(e) => write!(f, "{e}"),
            Error::Io { what, source } => write!(f, "cannot read or write {what}: {source}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Vault(e) => Some(e),
            Error::Git(e) => Some(e),
            Error::Lock(e) => Some(e),
            Error::Io { source, .. } => Some(source),
        }
    }
}

impl From<VaultError> for Error {
    fn from(e: VaultError) -> Self {
        Error::Vault(e)
    }
}

impl From<GitError> for Error {
    fn from(e: GitError) -> Self {
        Error::Git(e)
    }
}

impl From<LockError> for Error {
    fn from(e: LockError) -> Self {
        Error::Lock(e)
    }
}

use std::{
    ffi::OsStr,
    fmt,
    path::{Path, PathBuf},
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

/// Author used for a commit when the user has no Git identity configured.
pub const FALLBACK_NAME: &str = "Fjord";

/// Email used for a commit when the user has no Git identity configured.
pub const FALLBACK_EMAIL: &str = "fjord@localhost";

/// How long a write pauses before trying a locked index again, doubling up
/// to [`LONGEST_PAUSE`].
const FIRST_PAUSE: Duration = Duration::from_millis(25);

/// The longest pause between two tries.
const LONGEST_PAUSE: Duration = Duration::from_millis(200);

/// Treat path arguments as file names, never as patterns.
const LITERAL: &str = "--literal-pathspecs";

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
    /// Talking to a running Git process failed.
    Io(std::io::Error),
    /// Git ran and reported an error.
    Failed {
        /// The Git subcommand, e.g. `commit`.
        subcommand: String,
        /// Git's error output, trimmed.
        stderr: String,
    },
    /// Another process held Git's index lock for the whole wait.
    Busy {
        /// The lock file, usable from wherever the command was run.
        lock: String,
        /// How long we waited.
        waited: Duration,
    },
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitError::NotInstalled(e) => write!(
                f,
                "Git is not installed or not on PATH ({e}). Install Git and try again."
            ),
            GitError::Io(e) => write!(f, "could not talk to Git: {e}"),
            GitError::Failed { subcommand, stderr } => {
                write!(f, "git {subcommand} failed: {stderr}")
            }
            GitError::Busy { lock, waited } => write!(
                f,
                "another Git program is using the vault's index, for example a \
                 `git commit` waiting in an editor. Waited {:.1} s; try again \
                 when it finishes. If no Git program is running, one may have \
                 crashed: remove {lock}.",
                waited.as_secs_f32()
            ),
        }
    }
}

impl std::error::Error for GitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            GitError::NotInstalled(e) | GitError::Io(e) => Some(e),
            GitError::Failed { .. } | GitError::Busy { .. } => None,
        }
    }
}

/// One uncommitted change from `git status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    /// Two-letter porcelain code, e.g. ` M` or `??`.
    pub code: String,
    /// Path relative to the working tree.
    pub path: String,
}

/// One commit from `git log`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// Full commit id.
    pub commit: String,
    /// Abbreviated commit id.
    pub short: String,
    /// Author date, ISO 8601 with offset.
    pub date: String,
    /// Author name.
    pub author: String,
    /// Author email.
    pub email: String,
    /// First line of the message.
    pub subject: String,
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

    /// Stage the given paths, relative to the working tree. Paths are taken
    /// literally: `*`, `?` and `[` match only themselves. Waits up to `wait`
    /// for another program to release the index.
    pub fn add<I, S>(&self, paths: I, wait: Duration) -> Result<(), GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.stage(paths, wait, Instant::now())
    }

    fn stage<I, S>(&self, paths: I, wait: Duration, started: Instant) -> Result<(), GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = self.command();
        command.args([LITERAL, "add", "--"]);
        command.args(paths.into_iter().map(|p| p.as_ref().to_os_string()));
        self.write_index("add", &mut command, wait, started)
    }

    /// Whether Git has a user name and email to author commits with.
    pub fn has_identity(&self) -> bool {
        ["user.name", "user.email"].iter().all(|key| {
            self.run("config", ["--get", key])
                .is_ok_and(|v| !v.trim().is_empty())
        })
    }

    /// Stage `paths` and commit exactly those paths, leaving anything else
    /// a person has staged untouched (`git commit -- <paths>`). Waits up to
    /// `wait` in all for another program to release the index.
    pub fn commit_paths<S: AsRef<str>>(
        &self,
        paths: &[S],
        message: &str,
        wait: Duration,
    ) -> Result<(), GitError> {
        let paths: Vec<&str> = paths.iter().map(AsRef::as_ref).collect();
        let started = Instant::now();
        self.stage(&paths, wait, started)?;
        let mut command = self.commit_command();
        command
            .args([LITERAL, "commit", "--quiet", "-m", message, "--"])
            .args(&paths);
        self.write_index("commit", &mut command, wait, started)
    }

    /// Unstage `paths` (used to roll back a failed operation), waiting up to
    /// `wait` for the index.
    pub fn unstage<S: AsRef<str>>(&self, paths: &[S], wait: Duration) -> Result<(), GitError> {
        let paths: Vec<&str> = paths.iter().map(AsRef::as_ref).collect();
        // With nothing staged there is nothing to wait for.
        if !self.has_staged(&paths)? {
            return Ok(());
        }
        let mut command = self.command();
        command
            .args([LITERAL, "reset", "--quiet", "--"])
            .args(&paths);
        self.write_index("reset", &mut command, wait, Instant::now())
    }

    /// Whether any of `paths` has a staged change.
    fn has_staged(&self, paths: &[&str]) -> Result<bool, GitError> {
        let output = self
            .command()
            .args([LITERAL, "diff", "--cached", "--quiet", "--no-ext-diff"])
            .arg("--")
            .args(paths)
            .output()
            .map_err(GitError::NotInstalled)?;
        match output.status.code() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => check("diff", output).map(|_| true),
        }
    }

    /// Run a command that writes the index. While another process holds the
    /// index lock, run it again, until `wait` has passed since `started`.
    /// Git takes that lock before it changes anything, so trying again is
    /// safe. The lock file is never removed: its owner may still be alive.
    fn write_index(
        &self,
        subcommand: &str,
        command: &mut Command,
        wait: Duration,
        started: Instant,
    ) -> Result<(), GitError> {
        let mut pause = FIRST_PAUSE;
        loop {
            let output = command.output().map_err(GitError::NotInstalled)?;
            let Some(lock) = self.held_index_lock(&output) else {
                return check(subcommand, output).map(drop);
            };
            let left = wait.saturating_sub(started.elapsed());
            if left.is_zero() {
                let waited = started.elapsed();
                return Err(GitError::Busy { lock, waited });
            }
            thread::sleep(pause.min(left));
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }

    /// The index lock file, if Git failed because it is taken. Git then exits
    /// with 128 (a hook's refusal does not) and names the file, whatever
    /// language its message is in.
    fn held_index_lock(&self, output: &Output) -> Option<String> {
        if output.status.code() != Some(128) {
            return None;
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.contains("index.lock") {
            return None;
        }
        // The exact path, so that a ref named `index` is not mistaken for it.
        let lock = self.run("rev-parse", ["--git-path", "index.lock"]).ok()?;
        let lock = lock.trim();
        stderr
            .contains(lock)
            .then(|| self.dir.join(lock).display().to_string())
    }

    /// The current commit id, abbreviated.
    pub fn head_short(&self) -> Result<String, GitError> {
        Ok(self
            .run("rev-parse", ["--short", "HEAD"])?
            .trim()
            .to_string())
    }

    /// The current branch name, or `None` on a detached HEAD.
    pub fn branch(&self) -> Result<Option<String>, GitError> {
        let name = self.run("branch", ["--show-current"])?.trim().to_string();
        Ok((!name.is_empty()).then_some(name))
    }

    /// Uncommitted changes: modified, staged and untracked paths.
    pub fn status_entries(&self) -> Result<Vec<StatusEntry>, GitError> {
        let out = self.run("status", ["--porcelain=v1", "-z", "--untracked-files=all"])?;
        let mut entries = Vec::new();
        let mut fields = out.split('\0').filter(|f| !f.is_empty());
        while let Some(field) = fields.next() {
            if field.len() < 4 {
                continue;
            }
            let code = field[..2].to_string();
            let path = field[3..].to_string();
            // Renames and copies are followed by the original path.
            if code.starts_with('R') || code.starts_with('C') {
                fields.next();
            }
            entries.push(StatusEntry { code, path });
        }
        Ok(entries)
    }

    /// The upstream branch of the current branch, e.g. `origin/main`.
    pub fn upstream(&self) -> Option<String> {
        self.run(
            "rev-parse",
            ["--abbrev-ref", "--symbolic-full-name", "@{upstream}"],
        )
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    }

    /// Commits on the current branch not yet on its upstream; `None` when
    /// there is no upstream.
    pub fn ahead_of_upstream(&self) -> Result<Option<u64>, GitError> {
        if self.upstream().is_none() {
            return Ok(None);
        }
        let count = self.run("rev-list", ["--count", "@{upstream}..HEAD"])?;
        Ok(count.trim().parse().ok())
    }

    /// The URL of a remote, or `None` if it does not exist.
    pub fn remote_url(&self, name: &str) -> Option<String> {
        self.run("remote", ["get-url", "--", name])
            .ok()
            .map(|s| s.trim().to_string())
    }

    /// The newest `limit` commits on the current branch, newest first.
    pub fn log(&self, limit: usize) -> Result<Vec<LogEntry>, GitError> {
        let count = format!("--max-count={limit}");
        let out = self.run(
            "log",
            [
                count.as_str(),
                "--format=%H%x1f%h%x1f%aI%x1f%an%x1f%ae%x1f%s%x1e",
            ],
        )?;
        Ok(out
            .split('\x1e')
            .filter_map(|record| {
                let mut f = record.trim_start_matches('\n').split('\x1f');
                Some(LogEntry {
                    commit: f.next()?.to_string(),
                    short: f.next()?.to_string(),
                    date: f.next()?.to_string(),
                    author: f.next()?.to_string(),
                    email: f.next()?.to_string(),
                    subject: f.next()?.to_string(),
                })
            })
            .collect())
    }

    /// Whether Git knows `path` as a tracked or untracked (not ignored)
    /// file, spelled exactly like that.
    pub fn lists(&self, path: &str) -> Result<bool, GitError> {
        let out = self.run(
            "ls-files",
            [
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--",
                &format!(":(literal){path}"),
            ],
        )?;
        Ok(out.split('\0').any(|listed| listed == path))
    }

    /// Whether Git's ignore rules exclude the untracked file `path`.
    pub fn is_ignored(&self, path: &str) -> Result<bool, GitError> {
        let output = self
            .command()
            .args(["check-ignore", "--quiet", "--", path])
            .output()
            .map_err(GitError::NotInstalled)?;
        // Exit 1 means "not ignored"; anything else above it is a failure.
        match output.status.code() {
            Some(1) => Ok(false),
            _ => check("check-ignore", output).map(|_| true),
        }
    }

    /// Whether `path` has no uncommitted change.
    pub fn is_clean(&self, path: &str) -> Result<bool, GitError> {
        let out = self.run(
            "status",
            [
                "--porcelain=v1",
                "--untracked-files=all",
                "--",
                &format!(":(literal){path}"),
            ],
        )?;
        Ok(out.is_empty())
    }

    /// The blob OID `bytes` would have as the file at `path`, with Git's
    /// filters for that path applied.
    pub fn blob_oid_of(&self, path: &str, bytes: &[u8]) -> Result<String, GitError> {
        use std::io::Write as _;
        let mut child = self
            .command()
            .args(["hash-object", "--stdin"])
            .arg(format!("--path={path}"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(GitError::NotInstalled)?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(bytes).map_err(GitError::Io)?;
        }
        let output = child.wait_with_output().map_err(GitError::Io)?;
        Ok(check("hash-object", output)?.trim().to_string())
    }

    /// The blob OID of every regular file in the working tree, keyed by path:
    /// the index's OID for clean tracked files, and a freshly computed one
    /// (with Git's filters applied) for modified and untracked files.
    /// Ignored files, symlinks (and anything reached through one) and files
    /// deleted from the working tree are left out.
    pub fn blob_oids(&self) -> Result<std::collections::BTreeMap<String, String>, GitError> {
        let mut oids = std::collections::BTreeMap::new();
        let staged = self.run("ls-files", ["--stage", "-z"])?;
        for entry in staged.split('\0').filter(|e| !e.is_empty()) {
            // "<mode> <oid> <stage>\t<path>"
            let Some((meta, path)) = entry.split_once('\t') else {
                continue;
            };
            if let Some(oid) = meta.split(' ').nth(1) {
                oids.insert(path.to_string(), oid.to_string());
            }
        }

        let mut dirty: Vec<String> = Vec::new();
        for entry in self.status_entries()? {
            let worktree = entry.code.chars().nth(1).unwrap_or(' ');
            if worktree == 'D' || entry.code.starts_with('D') {
                oids.remove(&entry.path);
            } else if worktree != ' ' || entry.code == "??" {
                dirty.push(entry.path);
            }
        }
        // Only regular files that exist can be hashed.
        dirty.retain(|p| paths::is_plain_file(&self.dir, p));
        if !dirty.is_empty() {
            for (path, oid) in dirty.iter().zip(self.hash_objects(&dirty)?) {
                oids.insert(path.clone(), oid);
            }
        }
        oids.retain(|path, _| paths::is_plain_file(&self.dir, path));
        Ok(oids)
    }

    /// `git hash-object --stdin-paths`: OIDs for files, in order.
    fn hash_objects(&self, paths: &[String]) -> Result<Vec<String>, GitError> {
        use std::io::Write as _;
        let mut child = self
            .command()
            .args(["hash-object", "--stdin-paths"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(GitError::NotInstalled)?;
        let list: String = paths.iter().map(|p| format!("{p}\n")).collect();
        let stdin = child.stdin.take();
        // Git answers while it is still reading: feed it from another
        // thread, or both sides stall once the pipes are full.
        let (written, output) = std::thread::scope(|scope| {
            let writer = scope.spawn(move || match stdin {
                Some(mut stdin) => stdin.write_all(list.as_bytes()),
                None => Ok(()),
            });
            let output = child.wait_with_output();
            (writer.join(), output)
        });
        // Git's own error explains more than a broken pipe does.
        let out = check("hash-object", output.map_err(GitError::Io)?)?;
        written
            .map_err(|_| GitError::Io(std::io::Error::other("writing to Git stopped")))?
            .map_err(GitError::Io)?;
        Ok(out.lines().map(str::to_string).collect())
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

    /// A `git` command in the working tree. It takes Git's index lock only
    /// to write: commands that read, `status` among them, do not save what
    /// they refresh, so they never make a commit running alongside fail.
    fn command(&self) -> Command {
        let mut command = base_command();
        command.current_dir(&self.dir);
        command.env("GIT_OPTIONAL_LOCKS", "0");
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
