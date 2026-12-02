//! `fjord serve` (`docs/CLI.md` §5, `SPEC.md` §8.5, §13).

use std::{
    io::IsTerminal,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow};
use clap::Args;
use fjord_core::access::Preset;
use fjord_git::Vault;
use fjord_mcp::{
    http::{HostName, HttpOptions, HttpServer, check_address, shutdown_signal},
    token::{TOKENS_FILE, Tokens},
    tools,
};

use crate::{Globals, NeedsSetup, UsageError};

/// Arguments for `fjord serve`.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// Serve over standard input/output with the `owner` preset (the default).
    #[arg(long, conflicts_with = "http")]
    stdio: bool,

    /// Serve over HTTP on an IP address and port, to clients holding the
    /// vault's token.
    #[arg(
        long,
        value_name = "ADDR",
        num_args = 0..=1,
        default_missing_value = "127.0.0.1:8742"
    )]
    http: Option<SocketAddr>,

    /// Let --http listen on an address other machines can reach.
    // clap drops `requires` when the required flag conflicts with another
    // one given, so --stdio is refused by name.
    #[arg(long, requires = "http", conflicts_with = "stdio")]
    expose: bool,

    /// Also answer HTTP requests that call this computer NAME, such as
    /// host.docker.internal. Opens nothing to other machines. May be repeated.
    #[arg(
        long,
        value_name = "NAME",
        requires = "http",
        // An exposed server answers to any name already.
        conflicts_with_all = ["stdio", "expose"]
    )]
    allow_host: Vec<HostName>,
}

/// Run `fjord serve`. Over standard input/output, standard output belongs to
/// the MCP protocol from here on; messages always go to standard error.
pub fn run(args: ServeArgs, globals: Globals) -> Result<()> {
    let _ = args.stdio;
    if let Some(addr) = args.http {
        check_address(addr, args.expose).map_err(|e| UsageError(e.to_string()))?;
    }
    let vault = Vault::open(globals.vault.as_deref())?;
    let root = vault
        .root
        .canonicalize()
        .with_context(|| format!("cannot open {}", vault.root.display()))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the server")?;
    match args.http {
        None => runtime
            .block_on(fjord_mcp::serve_stdio(root))
            .map_err(|e| anyhow!("the MCP server stopped: {e}")),
        Some(addr) => {
            let options = HttpOptions {
                expose: args.expose,
                allow_hosts: args.allow_host,
            };
            runtime.block_on(serve_http(root, addr, &options, globals.quiet))
        }
    }
}

/// Serve over HTTP until asked to stop, making the vault's token first if it
/// has none.
async fn serve_http(
    root: PathBuf,
    addr: SocketAddr,
    options: &HttpOptions,
    quiet: bool,
) -> Result<()> {
    let tokens = Tokens::of(&root);
    let needs_token = !tokens.exist()?;
    // A token is shown once, to a person: never into a service's log.
    if needs_token && !std::io::stderr().is_terminal() {
        return Err(NeedsSetup(no_terminal(&root)).into());
    }
    // Watch for the signals before saying that the server is ready.
    let signal = shutdown_signal().context("cannot watch for signals")?;
    // Each request's token decides its preset; this one allows next to nothing.
    let context = tools::Context::new(root, Preset::Reader);
    // Listen first, so that no token is made for a server that cannot start.
    let server = HttpServer::bind(context, addr, options).await?;

    if needs_token && let Some(token) = tokens.create_owner(fjord_git::wait_from_env())? {
        eprintln!(
            "Created this vault's owner token. It is shown only this once:\n\n    {}\n\n\
             Clients send it as the header `Authorization: Bearer <token>`. It gives full\n\
             access to the vault. To replace it, delete {TOKENS_FILE} and run this again.\n",
            token.as_str()
        );
    }
    if !server.local_addr().ip().is_loopback() {
        eprintln!(
            "Warning: other machines can reach this address, and the connection is not\n\
             encrypted: the token and your notes travel in clear. Put a TLS proxy,\n\
             Tailscale or WireGuard in front of it."
        );
    }
    if !quiet {
        eprintln!("Listening on {}", server.url());
    }
    let longest = server.stop_wait().as_secs();
    server
        .run(async move {
            signal.await;
            if !quiet {
                // A request in progress can take a while: this is no hang.
                eprintln!("Stopping: finishing requests in progress (up to {longest} s).");
            }
        })
        .await;
    Ok(())
}

fn no_terminal(root: &Path) -> String {
    format!(
        "this vault has no token yet, and a new one is shown only in a terminal. \
         Run `fjord --vault '{}' serve --http` in a terminal once; the token is kept \
         for later starts.",
        root.display()
    )
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use fjord_mcp::http::DEFAULT_ADDR;

    use super::*;

    #[derive(Parser)]
    struct Command {
        #[command(flatten)]
        args: ServeArgs,
    }

    #[test]
    fn http_alone_listens_on_the_default_loopback_address() {
        let parsed = |line: &[&str]| Command::try_parse_from(line).unwrap().args.http;
        assert_eq!(parsed(&["serve", "--http"]), Some(DEFAULT_ADDR));
        assert_eq!(parsed(&["serve"]), None);
        assert!(DEFAULT_ADDR.ip().is_loopback());

        // As documented: `--http` does not swallow the flag after it.
        let line = ["serve", "--http", "--allow-host", "host.docker.internal"];
        let args = Command::try_parse_from(line).unwrap().args;
        assert_eq!(args.http, Some(DEFAULT_ADDR));
        assert_eq!(args.allow_host, ["host.docker.internal".parse().unwrap()]);
    }
}
