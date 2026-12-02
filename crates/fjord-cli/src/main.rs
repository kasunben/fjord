//! The `fjord` command-line interface (see `docs/CLI.md`).

mod capture;
mod config;
mod doctor;
mod index;
mod init;
mod log;
mod notes;
mod prompt;
mod serve;
mod service;
mod status;

use std::{path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};
use fjord_git::{GitError, LockError};
use fjord_mcp::error::{ErrorCode, ToolError};

/// Exit code for usage errors (`docs/CLI.md` §1.4).
pub const EXIT_USAGE: u8 = 2;

/// Exit code when something changed since it was read, or is ambiguous.
pub const EXIT_CONFLICT: u8 = 3;

/// Exit code when the vault is busy: another Fjord process holds its lock,
/// or another program holds Git's index lock.
pub const EXIT_LOCKED: u8 = 4;

/// Exit code when something asked for does not exist.
pub const EXIT_NOT_FOUND: u8 = 5;

/// Exit code when something only a person can do first is missing, such as a
/// vault's first token, which is shown only in a terminal. A service manager
/// is told not to restart a server that exits with it: a restart cannot help.
pub const EXIT_SETUP: u8 = 6;

/// Local-first, Git-versioned, privacy-gated personal knowledge.
#[derive(Debug, Parser)]
#[command(name = "fjord", version, about)]
struct Cli {
    /// Use this vault instead of finding one from the current folder.
    #[arg(long, global = true, env = "FJORD_VAULT", value_name = "PATH")]
    vault: Option<PathBuf>,

    /// Machine-readable output (read commands).
    #[arg(long, global = true)]
    json: bool,

    /// Accept confirmations and defaults; never prompt.
    #[arg(long, global = true)]
    yes: bool,

    /// Print only errors.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    quiet: bool,

    /// More detail (never prints note contents, tokens or keys).
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create a new vault.
    Init(init::InitArgs),
    /// Add files, standard input or a text note to the raw zone.
    Capture(capture::CaptureArgs),
    /// Show files per zone, uncommitted changes and unpushed commits.
    Status(status::StatusArgs),
    /// Show vault history.
    Log(log::LogArgs),
    /// Search the vault by keyword.
    Search(notes::SearchArgs),
    /// Print a note, by path or id.
    Read(notes::ReadArgs),
    /// Look after the search index.
    Index(index::IndexArgs),
    /// Show or change settings in fjord.json.
    Config(config::ConfigArgs),
    /// Check the vault and say in plain words what to fix.
    Doctor(doctor::DoctorArgs),
    /// Run the MCP server for AI agents and apps.
    Serve(serve::ServeArgs),
    /// Run the MCP server in the background at login.
    Service(service::ServiceArgs),
}

/// Global options every command can read.
#[derive(Debug, Clone)]
pub struct Globals {
    /// `--vault` / `FJORD_VAULT`.
    pub vault: Option<PathBuf>,
    /// Machine-readable output.
    pub json: bool,
    /// Never prompt.
    pub yes: bool,
    /// Print only errors.
    pub quiet: bool,
    /// More detail.
    pub verbose: bool,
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

/// Something asked for does not exist; exits with [`EXIT_NOT_FOUND`].
#[derive(Debug)]
pub struct NotFound(pub String);

impl std::fmt::Display for NotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotFound {}

/// Something only a person can set up first; exits with [`EXIT_SETUP`].
#[derive(Debug)]
pub struct NeedsSetup(pub String);

impl std::fmt::Display for NeedsSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NeedsSetup {}

/// Whether someone else was writing for as long as we were willing to wait.
fn is_busy(err: &anyhow::Error) -> bool {
    // anyhow finds an error under added context; walking the causes also
    // finds one inside another command's error.
    matches!(
        err.downcast_ref::<LockError>(),
        Some(LockError::Held { .. })
    ) || err.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<LockError>(),
            Some(LockError::Held { .. })
        ) || matches!(
            cause.downcast_ref::<GitError>(),
            Some(GitError::Busy { .. })
        )
    })
}

/// The exit code for a failed tool call (`docs/CLI.md` §1.4).
fn tool_exit(error: &ToolError) -> u8 {
    match error.code {
        _ if error.is_busy() => EXIT_LOCKED,
        ErrorCode::Conflict => EXIT_CONFLICT,
        ErrorCode::NotFound => EXIT_NOT_FOUND,
        ErrorCode::InvalidArgument => EXIT_USAGE,
        ErrorCode::TooLarge | ErrorCode::RateLimited | ErrorCode::Internal => 1,
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let globals = Globals {
        vault: cli.vault,
        json: cli.json,
        yes: cli.yes,
        quiet: cli.quiet,
        verbose: cli.verbose,
    };
    let result = match cli.command {
        Command::Init(args) => init::run(args, globals),
        Command::Capture(args) => capture::run(args, globals),
        Command::Status(args) => status::run(args, globals),
        Command::Log(args) => log::run(args, globals),
        Command::Search(args) => notes::search(args, globals),
        Command::Read(args) => notes::read(args, globals),
        Command::Index(args) => index::run(args, globals),
        Command::Config(args) => config::run(args, globals),
        Command::Doctor(args) => doctor::run(args, globals),
        Command::Serve(args) => serve::run(args, globals),
        Command::Service(args) => service::run(args, globals),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        // The report already explains each problem.
        Err(err) if err.downcast_ref::<doctor::Unhealthy>().is_some() => ExitCode::FAILURE,
        Err(err) => {
            // A tool's message reads on its own; its code is the exit code.
            if let Some(tool) = err.downcast_ref::<ToolError>() {
                eprintln!("error: {}", tool.message);
                return ExitCode::from(tool_exit(tool));
            }
            eprintln!("error: {err:#}");
            if err.downcast_ref::<UsageError>().is_some() {
                ExitCode::from(EXIT_USAGE)
            } else if err.downcast_ref::<NotFound>().is_some() {
                ExitCode::from(EXIT_NOT_FOUND)
            } else if err.downcast_ref::<NeedsSetup>().is_some() {
                ExitCode::from(EXIT_SETUP)
            } else if is_busy(&err) {
                ExitCode::from(EXIT_LOCKED)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
