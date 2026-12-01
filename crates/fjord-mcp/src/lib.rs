//! Fjord MCP server: stdio and Streamable HTTP transports, authentication,
//! scopes, audit and tools (`SPEC.md` §8, §13).
//!
//! The client's preset is fixed by the transport: local stdio is `owner`.
//! Standard output carries only protocol messages, so nothing else may be
//! printed to it while serving.

pub mod cursor;
pub mod error;
pub mod http;
mod server;
pub mod token;
pub mod tools;

use std::path::PathBuf;

use fjord_core::access::Preset;
use rmcp::ServiceExt;

pub use server::FjordServer;

/// Why the server stopped with an error.
pub type ServeError = Box<dyn std::error::Error + Send + Sync>;

/// Serve the vault at `root` over standard input and output with the
/// `owner` preset, until the client disconnects.
pub async fn serve_stdio(root: PathBuf) -> Result<(), ServeError> {
    let server = FjordServer::new(root, Preset::Owner);
    let running = server.serve(rmcp::transport::stdio()).await?;
    running.waiting().await?;
    Ok(())
}
