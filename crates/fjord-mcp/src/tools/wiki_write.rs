//! `fjord_wiki_write`: create or update a wiki page (`SPEC.md` §10.4,
//! §13.1).

use fjord_core::access::Tool;
use fjord_git::wiki::{self, Request};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Context;
use crate::error::ToolError;

/// Arguments of `fjord_wiki_write`.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WikiWriteArgs {
    /// Vault-relative path of a `.md` page in the wiki folder, e.g.
    /// wiki/concepts/fjords.md.
    pub path: String,
    /// The whole page in Markdown, optionally with YAML frontmatter (title,
    /// type, sensitivity, tags, sources). Fjord assigns id (leave it out,
    /// or send back the page's own) and sets updated. A page's created time
    /// is kept; send one only for a page that has none, or Fjord sets it on
    /// a new page. Without frontmatter an existing page keeps its own, and
    /// leaving out sensitivity keeps the page's level.
    pub content: String,
    /// To update a page, the `hash` that `fjord_read` returned for it; leave
    /// out to create a page. The write is refused with `conflict` if the
    /// page changed.
    #[serde(default)]
    pub base_hash: Option<String>,
}

/// A written page.
#[derive(Debug, Clone, Serialize)]
pub struct PageWritten {
    /// Vault-relative path.
    pub path: String,
    /// The page's id.
    pub id: String,
    /// The stored version's hash, for the next update.
    pub hash: String,
    /// Whether the page is new.
    pub created: bool,
}

/// Create or update one wiki page and commit it.
pub fn wiki_write(context: &Context, args: WikiWriteArgs) -> Result<PageWritten, ToolError> {
    context.guard(Tool::WikiWrite)?;
    let vault = context.vault()?;
    let request = Request {
        path: &args.path,
        content: &args.content,
        base_hash: args.base_hash.as_deref(),
        lock_wait: context.lock_wait,
    };
    let written = wiki::write_page(&vault, &context.git, &request)?;
    Ok(PageWritten {
        path: args.path,
        id: written.id,
        hash: written.hash,
        created: written.created,
    })
}
