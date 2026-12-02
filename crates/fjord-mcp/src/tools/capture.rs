//! `fjord_capture`: store new raw sources (`SPEC.md` §6.4, §13.1).

use base64::{Engine as _, engine::general_purpose::STANDARD};
use fjord_core::{
    access::{Sensitivity, Tool},
    capture::{BINARY_EXT, MCP_CLIENT, STDIN_TEXT_EXT, TEXT_NOTE_EXT},
};
use fjord_git::capture::{self, Item, Request, Source};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Context, check_tags, invalid};
use crate::error::{ErrorCode, ToolError};

/// Longest file name accepted, in bytes.
const MAX_FILE_NAME_BYTES: usize = 255;

/// Arguments of `fjord_capture`. Give `text` or `content_base64`. There is
/// no way to name a file on the server: the content travels in the call.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptureArgs {
    /// Text to store, as Markdown unless `file_name` says otherwise.
    #[serde(default)]
    pub text: Option<String>,
    /// A file's bytes in standard base64.
    #[serde(default)]
    pub content_base64: Option<String>,
    /// The file's name, without folders. Its extension is kept.
    #[serde(default)]
    pub file_name: Option<String>,
    /// Sensitivity label; the vault's capture default when left out.
    #[serde(default)]
    pub sensitivity: Option<SensitivityName>,
    /// Tags.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A sensitivity level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SensitivityName {
    /// Safe to share with anyone.
    Public,
    /// Fine for trusted assistants and readers.
    Internal,
    /// Personal.
    Private,
    /// Never indexed on disk.
    Secret,
}

impl From<SensitivityName> for Sensitivity {
    fn from(name: SensitivityName) -> Self {
        match name {
            SensitivityName::Public => Sensitivity::Public,
            SensitivityName::Internal => Sensitivity::Internal,
            SensitivityName::Private => Sensitivity::Private,
            SensitivityName::Secret => Sensitivity::Secret,
        }
    }
}

/// A stored capture.
#[derive(Debug, Clone, Serialize)]
pub struct Captured {
    /// Vault-relative path of the new raw file.
    pub path: String,
    /// Its id, to list in a wiki page's `sources`.
    pub id: String,
}

/// Store one new raw file in the client's folder and commit it.
pub fn capture(context: &Context, args: CaptureArgs) -> Result<Captured, ToolError> {
    context.guard(Tool::Capture)?;
    check_tags(&args.tags)?;
    if args.file_name.as_deref().is_some_and(|n| !is_file_name(n)) {
        return Err(invalid("file_name must be a file name without folders"));
    }
    let vault = context.vault()?;
    let max_mb = vault.manifest.raw.max_file_mb;
    let max_bytes = u64::from(max_mb) * 1024 * 1024;
    let too_large = || {
        ToolError::new(
            ErrorCode::TooLarge,
            format!("the capture is larger than the {max_mb} MB limit"),
        )
    };

    let (bytes, is_text) = match (args.text, args.content_base64) {
        (Some(text), None) => (text.into_bytes(), true),
        (None, Some(encoded)) => {
            let encoded: String = encoded
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            // Refuse an oversized file before decoding it.
            if encoded.len() as u64 > max_bytes.div_ceil(3) * 4 {
                return Err(too_large());
            }
            let bytes = STANDARD
                .decode(encoded)
                .map_err(|_| invalid("content_base64 is not valid base64"))?;
            (bytes, false)
        }
        _ => return Err(invalid("give either text or content_base64")),
    };
    if bytes.is_empty() {
        return Err(invalid("there is nothing to capture"));
    }
    if bytes.len() as u64 > max_bytes {
        return Err(too_large());
    }

    let item = match args.file_name {
        Some(name) => {
            if vault.ignore_rules()?.is_ignored(&name, false) {
                return Err(invalid(
                    "file_name matches .fjordignore, so it is not captured",
                ));
            }
            Item::named(Source::Bytes(bytes), "the capture", name)
        }
        None => {
            let ext = if is_text {
                TEXT_NOTE_EXT
            } else if std::str::from_utf8(&bytes).is_ok() {
                STDIN_TEXT_EXT
            } else {
                BINARY_EXT
            };
            Item::unnamed(bytes, "the capture", ext)
        }
    };
    // The folder comes from the server, never from the call, so a client
    // cannot write into another client's folder.
    let request = Request {
        client: MCP_CLIENT,
        sensitivity: args.sensitivity.map(Sensitivity::from),
        tags: &args.tags,
        lock_wait: context.lock_wait,
    };
    let stored = capture::capture(&vault, &context.git, &request, &[item])?
        .into_iter()
        .next()
        .ok_or_else(|| ToolError::internal("nothing was captured"))?;
    Ok(Captured {
        path: stored.path,
        id: stored.id,
    })
}

fn is_file_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= MAX_FILE_NAME_BYTES
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}
