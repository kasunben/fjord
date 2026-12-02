//! `fjord_status`: what the vault holds (`SPEC.md` §10.3, §13.1).

use fjord_core::access::Tool;
use fjord_git::status::collect;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::Context;
use crate::error::{ErrorCode, ToolError};

/// Arguments of `fjord_status`: none.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusArgs {}

/// Show what the vault holds, limited by the preset.
pub fn status(context: &Context, _args: StatusArgs) -> Result<Value, ToolError> {
    context.guard(Tool::Status)?;
    let vault = context.vault()?;
    let full = context.preset().full_status();
    let report = collect(&vault, full)?;
    let value = if full {
        serde_json::to_value(report)
    } else {
        // Other presets see counts only: no paths, device or remote.
        serde_json::to_value(json!({ "zones": report.zones }))
    };
    value.map_err(|e| ToolError::new(ErrorCode::Internal, e.to_string()))
}
