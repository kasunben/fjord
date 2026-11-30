//! `fjord serve` (`docs/CLI.md` §5, `SPEC.md` §13).

use anyhow::{Context, Result, anyhow};
use clap::Args;
use fjord_git::Vault;

use crate::Globals;

/// Arguments for `fjord serve`.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// Serve over standard input/output with the `owner` preset (the default).
    #[arg(long)]
    stdio: bool,
}

/// Run `fjord serve`. Standard output belongs to the MCP protocol from
/// here on; messages go to standard error.
pub fn run(args: ServeArgs, globals: Globals) -> Result<()> {
    let _ = args.stdio;
    let vault = Vault::open(globals.vault.as_deref())?;
    let root = vault
        .root
        .canonicalize()
        .with_context(|| format!("cannot open {}", vault.root.display()))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the server")?;
    runtime
        .block_on(fjord_mcp::serve_stdio(root))
        .map_err(|e| anyhow!("the MCP server stopped: {e}"))
}
