//! The single-writer vault lock (`SPEC.md` §10.2).
//!
//! The lock is an OS advisory lock on `.fjord/lock`, so it is released
//! automatically if the process exits or crashes: there are no stale locks
//! to clean up. The file itself is never deleted, which would let two
//! writers lock different files with the same name.

use std::{
    fmt,
    fs::{File, OpenOptions, TryLockError},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// Lock file path relative to the vault root.
pub const LOCK_FILE: &str = ".fjord/lock";

/// How long a writer waits for the lock by default.
pub const DEFAULT_WAIT: Duration = Duration::from_secs(10);

/// The wait chosen with `FJORD_LOCK_WAIT_MS`, or [`DEFAULT_WAIT`].
pub fn wait_from_env() -> Duration {
    std::env::var("FJORD_LOCK_WAIT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map(Duration::from_millis)
        .unwrap_or(DEFAULT_WAIT)
}

/// How often a waiting writer retries.
const POLL: Duration = Duration::from_millis(25);

/// Why the lock could not be taken.
#[derive(Debug)]
pub enum LockError {
    /// Another process held the lock for the whole wait.
    Held {
        /// What the holder wrote into the lock file, e.g. `pid 4242`.
        holder: Option<String>,
        /// How long we waited.
        waited: Duration,
    },
    /// The lock file could not be opened or locked.
    Io(std::io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::Held { holder, waited } => {
                write!(
                    f,
                    "the vault is busy: another Fjord process is writing to it"
                )?;
                if let Some(holder) = holder {
                    write!(f, " ({holder})")?;
                }
                write!(
                    f,
                    ". Waited {:.1} s; try again when it finishes.",
                    waited.as_secs_f32()
                )
            }
            LockError::Io(e) => write!(f, "cannot lock the vault: {e}"),
        }
    }
}

impl std::error::Error for LockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LockError::Io(e) => Some(e),
            LockError::Held { .. } => None,
        }
    }
}

/// A held vault lock. Dropping it releases the lock.
#[derive(Debug)]
pub struct VaultLock {
    file: File,
    path: PathBuf,
}

impl VaultLock {
    /// Take the lock for the vault at `root`, waiting up to `wait`.
    /// `.fjord/` must already exist.
    pub fn acquire(root: &Path, wait: Duration) -> Result<Self, LockError> {
        let path = root.join(LOCK_FILE);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(LockError::Io)?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if start.elapsed() < wait => thread::sleep(POLL),
                Err(TryLockError::WouldBlock) => {
                    return Err(LockError::Held {
                        holder: read_holder(&mut file),
                        waited: start.elapsed(),
                    });
                }
                Err(TryLockError::Error(e)) => return Err(LockError::Io(e)),
            }
        }
        // Record who holds it, for the message another writer sees.
        file.set_len(0).map_err(LockError::Io)?;
        file.seek(SeekFrom::Start(0)).map_err(LockError::Io)?;
        writeln!(file, "pid {}", std::process::id()).map_err(LockError::Io)?;
        file.flush().map_err(LockError::Io)?;
        Ok(Self { file, path })
    }

    /// The lock file path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for VaultLock {
    fn drop(&mut self) {
        // Closing the file would release it too; unlock explicitly anyway.
        let _ = self.file.unlock();
    }
}

fn read_holder(file: &mut File) -> Option<String> {
    let mut text = String::new();
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_to_string(&mut text).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}
