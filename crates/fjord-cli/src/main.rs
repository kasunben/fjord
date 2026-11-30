//! The `fjord` command-line interface (see `docs/CLI.md`).

mod init;
mod prompt;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Exit code for usage errors (`docs/CLI.md` §1.2).
pub const EXIT_USAGE: u8 = 2;

/// Local-first, Git-versioned, privacy-gated personal knowledge.
#[derive(Debug, Parser)]
#[command(name = "fjord", version, about)]
struct Cli {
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
}

/// Global options every command can read.
#[derive(Debug, Clone, Copy)]
pub struct Globals {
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
        yes: cli.yes,
        quiet: cli.quiet,
    };
    let result = match cli.command {
        Command::Init(args) => init::run(args, globals),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            if err.downcast_ref::<UsageError>().is_some() {
                ExitCode::from(EXIT_USAGE)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
