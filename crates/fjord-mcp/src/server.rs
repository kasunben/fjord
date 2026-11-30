//! The Fjord MCP server (`SPEC.md` §13).

use std::path::PathBuf;

use fjord_core::access::{Preset, Tool};
use fjord_git::{Vault, status};
use rmcp::{
    ServerHandler,
    handler::server::router::tool::ToolRouter,
    model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use serde::Serialize;
use serde_json::json;

use crate::error::ToolError;

/// What the server tells clients about itself.
const INSTRUCTIONS: &str = "Fjord is a personal knowledge vault. Notes live in three zones: \
raw (captured sources, write-once), wiki (curated Markdown pages) and out (deliverables). \
Use fjord_status to see what the vault holds.";

/// Turn a tool outcome into an MCP tool result.
fn respond<T: Serialize>(outcome: Result<T, ToolError>) -> CallToolResult {
    match outcome.and_then(|value| {
        serde_json::to_value(value)
            .map_err(|e| ToolError::new(crate::error::ErrorCode::Internal, e.to_string()))
    }) {
        Ok(value) => CallToolResult::structured(value),
        Err(err) => err.into_result(),
    }
}

/// An MCP server for one vault, acting for one client preset.
#[derive(Debug, Clone)]
pub struct FjordServer {
    root: PathBuf,
    preset: Preset,
    tool_router: ToolRouter<Self>,
}

#[tool_router(router = tool_router)]
impl FjordServer {
    /// A server for the vault at `root`. The preset must come from the
    /// transport or authentication, never from a client's own claim
    /// (`AGENTS.md` invariant 3).
    pub fn new(root: PathBuf, preset: Preset) -> Self {
        Self {
            root,
            preset,
            tool_router: Self::tool_router(),
        }
    }

    /// The preset this server acts for.
    pub fn preset(&self) -> Preset {
        self.preset
    }

    /// Refuse a tool the preset may not call. "Not allowed" is reported as
    /// `not_found`, like a tool that does not exist (`SPEC.md` §8.3).
    fn guard(&self, tool: Tool) -> Result<(), ToolError> {
        if self.preset.may_call(tool) {
            Ok(())
        } else {
            Err(ToolError::not_found(tool.name()))
        }
    }

    fn vault(&self) -> Result<Vault, ToolError> {
        Ok(Vault::open_root(self.root.clone())?)
    }

    /// Show what the vault holds.
    #[tool(
        name = "fjord_status",
        description = "Show the vault's files per zone (raw, wiki, out), uncommitted changes and commits not yet pushed."
    )]
    async fn status(&self) -> CallToolResult {
        respond(self.status_value())
    }

    fn status_value(&self) -> Result<serde_json::Value, ToolError> {
        self.guard(Tool::Status)?;
        let vault = self.vault()?;
        let full = self.preset.full_status();
        let report = status::collect(&vault, full)?;
        let value = if full {
            serde_json::to_value(report)
        } else {
            // Other presets see counts only: no paths, device or remote.
            serde_json::to_value(json!({ "zones": report.zones }))
        };
        value.map_err(|e| ToolError::new(crate::error::ErrorCode::Internal, e.to_string()))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for FjordServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("fjord", fjord_core::VERSION))
            .with_instructions(INSTRUCTIONS)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use fjord_core::vault::{InitOptions, plan_init};
    use fjord_git::Git;

    use super::*;

    fn vault() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let plan = plan_init(InitOptions {
            vault_id: "01JDX5W6Q8T2Z3N4M5P6R7S8T9".into(),
            device_id: "k7f3ab".into(),
            device_name: "Test".into(),
            raw_dir: "raw".into(),
            out_dir: "out".into(),
        })
        .unwrap();
        for dir in &plan.dirs {
            fs::create_dir_all(tmp.path().join(dir)).unwrap();
        }
        for file in &plan.files {
            fs::write(tmp.path().join(&file.path), &file.contents).unwrap();
        }
        Git::at(tmp.path()).init("main").unwrap();
        tmp
    }

    #[test]
    fn owner_sees_full_status() {
        let tmp = vault();
        let server = FjordServer::new(tmp.path().to_path_buf(), Preset::Owner);
        let value = server.status_value().unwrap();
        assert_eq!(value["vault_id"], "01JDX5W6Q8T2Z3N4M5P6R7S8T9");
        assert_eq!(value["device"]["device_id"], "k7f3ab");
    }

    #[test]
    fn other_presets_see_counts_only() {
        let tmp = vault();
        for preset in [Preset::Capture, Preset::Assistant, Preset::Reader] {
            let server = FjordServer::new(tmp.path().to_path_buf(), preset);
            let value = server.status_value().unwrap();
            let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
            assert_eq!(keys, ["zones"], "{preset:?}");
        }
    }

    #[test]
    fn disallowed_tools_look_like_missing_ones() {
        let tmp = vault();
        let server = FjordServer::new(tmp.path().to_path_buf(), Preset::Capture);
        let err = server.guard(Tool::Search).unwrap_err();
        assert_eq!(err, ToolError::not_found("fjord_search"));
        assert!(server.guard(Tool::Capture).is_ok());
    }
}
