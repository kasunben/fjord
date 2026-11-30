//! `fjord_search`: keyword search (`SPEC.md` §9.3, §13.1).

use fjord_core::{access::Tool, id::is_slug, time::Timestamp, zone::Zone};
use fjord_index::{Filter, SearchOptions};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Context, MAX_TITLE_CHARS, ZoneName, check_tags, clip, invalid};
use crate::{
    cursor::{self, Page},
    error::ToolError,
};

/// Longest excerpt sent with a hit.
const MAX_SNIPPET_CHARS: usize = 400;

/// Arguments of `fjord_search`.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchArgs {
    /// Words to find. Every word must match; the last also matches as a
    /// prefix. Search operators have no effect.
    pub query: String,
    /// Zones to search; all when empty.
    #[serde(default)]
    pub zones: Vec<ZoneName>,
    /// Only notes carrying all of these tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Only pages of this frontmatter type, e.g. concept or journal.
    #[serde(rename = "type", default)]
    pub note_type: Option<String>,
    /// Only notes dated on or after this day (YYYY-MM-DD, UTC) or RFC 3339
    /// time. A note's date is when a raw file was captured, or a page's
    /// updated or created time; undated notes are left out.
    #[serde(default)]
    pub since: Option<String>,
    /// Only notes dated on or before this day or time.
    #[serde(default)]
    pub until: Option<String>,
    /// Most hits per page (default 20, at most 100).
    #[serde(default)]
    pub limit: Option<usize>,
    /// `next_cursor` from the previous page.
    #[serde(default)]
    pub cursor: Option<String>,
}

/// One search result.
#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    /// Vault-relative path; pass it to `fjord_read`.
    pub path: String,
    /// The zone it is in.
    pub zone: Zone,
    /// Its title.
    pub title: String,
    /// A short excerpt with matches in `[` `]`.
    pub snippet: String,
    /// Relevance; higher is better.
    pub score: f64,
}

/// Search note text, best matches first. Secret notes are not searched.
pub fn search(context: &Context, args: SearchArgs) -> Result<Page<SearchHit>, ToolError> {
    context.guard(Tool::Search)?;
    if args.query.split_whitespace().next().is_none() {
        return Err(invalid("query must have at least one word"));
    }
    if args.query.contains('\0') {
        return Err(invalid("query must not contain a NUL character"));
    }
    check_tags(&args.tags)?;
    if args.note_type.as_deref().is_some_and(|t| !is_slug(t)) {
        return Err(invalid("type must be lowercase letters, digits, - or _"));
    }
    let filter = Filter {
        zones: args.zones.into_iter().map(Zone::from).collect(),
        folder: None,
        tags: args.tags,
        note_type: args.note_type,
        since: moment("since", args.since.as_deref(), "T00:00:00Z")?,
        until: moment("until", args.until.as_deref(), "T23:59:59Z")?,
    };
    let limit = cursor::limit(args.limit)?;
    let offset = cursor::decode(args.cursor.as_deref())?;

    let vault = context.vault()?;
    let index = context.synced_index(&vault)?;
    // One extra hit tells whether another page follows.
    let options = SearchOptions {
        filter,
        limit: limit + 1,
        offset,
    };
    let hits = index
        .search(&args.query, &options)?
        .into_iter()
        .map(|hit| SearchHit {
            path: hit.path,
            zone: hit.zone,
            title: clip(&hit.title, MAX_TITLE_CHARS),
            snippet: clip(&hit.snippet, MAX_SNIPPET_CHARS),
            score: hit.score,
        })
        .collect();
    Ok(cursor::page(hits, offset, limit))
}

/// A date bound as Unix seconds; a bare day gets `time_of_day`.
fn moment(name: &str, value: Option<&str>, time_of_day: &str) -> Result<Option<i64>, ToolError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let full = if value.len() == "YYYY-MM-DD".len() {
        format!("{value}{time_of_day}")
    } else {
        value.to_string()
    };
    Timestamp::parse(&full)
        .map(|t| Some(t.unix_seconds()))
        .map_err(|_| {
            invalid(format!(
                "{name} must be a day like 2026-11-30 or a time like 2026-11-30T19:00:00Z"
            ))
        })
}
