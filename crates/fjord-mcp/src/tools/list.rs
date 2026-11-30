//! `fjord_list`: browse by zone, folder or tag (`SPEC.md` §13.1).

use fjord_core::{
    access::{Sensitivity, Tool},
    zone::Zone,
};
use fjord_git::paths::is_plain_relative;
use fjord_index::{Document, Filter};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Context, MAX_TITLE_CHARS, ZoneName, check_tags, clip, invalid};
use crate::{
    cursor::{self, Page},
    error::ToolError,
};

/// Arguments of `fjord_list`.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    /// Zones to list; all when empty.
    #[serde(default)]
    pub zones: Vec<ZoneName>,
    /// Only files inside this vault-relative folder, e.g. wiki/concepts,
    /// including its subfolders.
    #[serde(default)]
    pub folder: Option<String>,
    /// Only files carrying all of these tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Most files per page (default 20, at most 100).
    #[serde(default)]
    pub limit: Option<usize>,
    /// `next_cursor` from the previous page.
    #[serde(default)]
    pub cursor: Option<String>,
}

/// One listed file.
#[derive(Debug, Clone, Serialize)]
pub struct ListItem {
    /// Vault-relative path; pass it to `fjord_read`.
    pub path: String,
    /// The zone it is in.
    pub zone: Zone,
    /// Its title, or the file name when its text is not read.
    pub title: String,
    /// The note's id, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Page type.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub note_type: Option<String>,
    /// Tags.
    pub tags: Vec<String>,
    /// The note's date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// Sensitivity level.
    pub sensitivity: Sensitivity,
    /// Size in bytes.
    pub size: u64,
}

impl From<Document> for ListItem {
    fn from(doc: Document) -> Self {
        let name = || doc.path.rsplit('/').next().unwrap_or_default().to_string();
        let title = doc.title.clone().unwrap_or_else(name);
        Self {
            title: clip(&title, MAX_TITLE_CHARS),
            path: doc.path,
            zone: doc.zone,
            id: doc.id,
            note_type: doc.note_type,
            tags: doc.tags,
            date: doc.date,
            sensitivity: doc.sensitivity,
            size: doc.size,
        }
    }
}

/// List files, ordered by path.
pub fn list(context: &Context, args: ListArgs) -> Result<Page<ListItem>, ToolError> {
    context.guard(Tool::List)?;
    check_tags(&args.tags)?;
    let folder = args
        .folder
        .map(|f| f.trim_end_matches('/').to_string())
        .filter(|f| !f.is_empty());
    if folder.as_deref().is_some_and(|f| !is_plain_relative(f)) {
        return Err(invalid("folder must be a vault-relative path"));
    }
    let filter = Filter {
        zones: args.zones.into_iter().map(Zone::from).collect(),
        folder,
        tags: args.tags,
        ..Filter::default()
    };
    let limit = cursor::limit(args.limit)?;
    let offset = cursor::decode(args.cursor.as_deref())?;

    let vault = context.vault()?;
    let index = context.synced_index(&vault)?;
    let items = index
        .list(&filter, limit + 1, offset)?
        .into_iter()
        .map(ListItem::from)
        .collect();
    Ok(cursor::page(items, offset, limit))
}
