//! The `fjord` command-line interface (see `docs/CLI.md`).

mod capture;
mod ids;
mod init;
mod prompt;
mod vault;

use std::{path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};

/// Exit code for usage errors (`docs/CLI.md` §1.4).
pub const EXIT_USAGE: u8 = 2;

/// Exit code when another Fjord process holds the vault lock.
pub const EXIT_LOCKED: u8 = 4;

/// How long to wait for the vault lock: `FJORD_LOCK_WAIT_MS`, or 10 s.
pub fn lock_wait() -> std::time::Duration {
    std::env::var("FJORD_LOCK_WAIT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map(std::time::Duration::from_millis)
        .unwrap_or(fjord_git::DEFAULT_WAIT)
}

/// Local-first, Git-versioned, privacy-gated personal knowledge.
#[derive(Debug, Parser)]
#[command(name = "fjord", version, about)]
struct Cli {
    /// Use this vault instead of finding one from the current folder.
    #[arg(long, global = true, env = "FJORD_VAULT", value_name = "PATH")]
    vault: Option<PathBuf>,

    /// Accept confirmations and defaults; never prompt.
    #[arg(long, global = true)]
    yes: bool,

    /// Print only errors.
    #[arg(short, long, global = true)]
    quiet: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create a new vault.
    Init(init::InitArgs),
    /// Add files, standard input or a text note to the raw zone.
    Capture(capture::CaptureArgs),
}

/// Global options every command can read.
#[derive(Debug, Clone)]
pub struct Globals {
    /// `--vault` / `FJORD_VAULT`.
    pub vault: Option<PathBuf>,
    /// Never prompt.
    pub yes: bool,
    /// Print only errors.
    pub quiet: bool,
}

/// An error caused by bad arguments; exits with [`EXIT_USAGE`].
#[derive(Debug)]
pub struct UsageError(pub String);

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let globals = Globals {
        vault: cli.vault,
        yes: cli.yes,
        quiet: cli.quiet,
    };
    let result = match cli.command {
        Command::Init(args) => init::run(args, globals),
        Command::Capture(args) => capture::run(args, globals),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            if err.downcast_ref::<UsageError>().is_some() {
                ExitCode::from(EXIT_USAGE)
            } else if matches!(
                err.downcast_ref::<fjord_git::LockError>(),
                Some(fjord_git::LockError::Held { .. })
            ) {
                ExitCode::from(EXIT_LOCKED)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
