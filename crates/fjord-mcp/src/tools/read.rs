//! `fjord_read`: one note by path or id (`SPEC.md` §13.1).

use std::fs;

use fjord_core::{
    access::{Sensitivity, Tool},
    capture::split_name,
    extract::{extract, kind_of},
    id::is_ulid,
    sidecar::{RawSidecar, sidecar_path},
    time::Timestamp,
    zone::Zone,
};
use fjord_git::{
    Vault,
    paths::{check_target, is_plain_file},
};
use fjord_index::indexable;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Context, invalid};
use crate::{
    cursor,
    error::{ErrorCode, ToolError},
};

/// Most bytes of a note's text in one response.
pub const MAX_READ_BYTES: usize = 64 * 1024;

/// Most paths named when an id is used more than once.
const MAX_NAMED_PATHS: usize = 5;

/// Arguments of `fjord_read`. Give `path` or `id`.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadArgs {
    /// Vault-relative path, as returned by search and list.
    #[serde(default)]
    pub path: Option<String>,
    /// A wiki page's or raw file's id (ULID).
    #[serde(default)]
    pub id: Option<String>,
    /// `next_cursor` from the previous part of a long note.
    #[serde(default)]
    pub cursor: Option<String>,
}

/// A note's metadata and text.
#[derive(Debug, Clone, Serialize)]
pub struct Note {
    /// Vault-relative path.
    pub path: String,
    /// The zone it is in.
    pub zone: Zone,
    /// Version of the file read. Pass it to `fjord_wiki_write` as
    /// `base_hash` to update the page.
    pub hash: String,
    /// Size of the file in bytes.
    pub size: u64,
    /// Its title.
    pub title: String,
    /// Its id, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Page type.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub note_type: Option<String>,
    /// Tags.
    pub tags: Vec<String>,
    /// Sensitivity level.
    pub sensitivity: Sensitivity,
    /// The note's date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<Timestamp>,
    /// How a raw file was captured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// The file's text, frontmatter included; `null` for files whose text
    /// cannot be read yet (anything but Markdown, plain text and JSON).
    pub content: Option<String>,
    /// Pass as `cursor` for the rest of a long note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// A raw file's capture details.
#[derive(Debug, Clone, Serialize)]
pub struct Source {
    /// The client that captured it.
    pub client: String,
    /// The device that captured it.
    pub device_id: String,
    /// When it was captured.
    pub captured_at: Timestamp,
    /// Its name before capture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
}

/// Read a note.
pub fn read(context: &Context, args: ReadArgs) -> Result<Note, ToolError> {
    context.guard(Tool::Read)?;
    let offset = cursor::decode(args.cursor.as_deref())?;
    let vault = context.vault()?;
    let path = match (args.path, args.id) {
        (Some(path), None) => path,
        (None, Some(id)) => path_of(context, &vault, &id)?,
        _ => return Err(invalid("give either path or id")),
    };

    // Only files that search and list would show: inside a zone, not
    // ignored, not a sidecar or dotfile, never through a symlink, and
    // spelled exactly, so another letter case cannot get past a rule.
    let missing = || ToolError::not_found("note");
    let zone = indexable(&path, &vault.manifest, &vault.ignore_rules()?)
        .filter(|_| check_target(&vault.root, &path) == Ok(true))
        .ok_or_else(missing)?;
    if !context.git.lists(&path)? {
        return Err(missing());
    }

    let bytes = fs::read(vault.root.join(&path))
        .map_err(|e| ToolError::new(ErrorCode::Internal, format!("cannot read {path}: {e}")))?;
    // Hash exactly the bytes returned, so base_hash matches what was read.
    let hash = context.git.blob_oid_of(&path, &bytes)?;
    let sidecar = (zone == Zone::Raw)
        .then(|| sidecar_path(&path))
        .filter(|meta| is_plain_file(&vault.root, meta))
        .and_then(|meta| fs::read_to_string(vault.root.join(meta)).ok())
        .and_then(|text| RawSidecar::from_json(&text).ok());
    let name = path.rsplit('/').next().unwrap_or(&path);
    let extracted = extract(name, &bytes, sidecar.as_ref());
    let text = kind_of(name).and_then(|_| std::str::from_utf8(&bytes).ok());
    let (content, next_cursor) = match text {
        Some(text) => {
            let (part, next) = slice(text, offset)?;
            (Some(part.to_string()), next.map(cursor::encode))
        }
        None if offset == 0 => (None, None),
        None => return Err(invalid("the cursor is not valid for this note")),
    };

    let (title, id, note_type, tags, sensitivity, date) = match extracted {
        Some(e) => (e.title, e.id, e.note_type, e.tags, e.sensitivity, e.date),
        None => {
            let original = sidecar.as_ref().and_then(|s| s.original_name.as_deref());
            let title = split_name(original.unwrap_or(name)).0.to_string();
            match &sidecar {
                Some(s) => (
                    title,
                    Some(s.id.clone()),
                    None,
                    s.tags.clone(),
                    s.effective_sensitivity(),
                    Some(s.captured_at.clone()),
                ),
                None => (title, None, None, Vec::new(), Sensitivity::default(), None),
            }
        }
    };

    Ok(Note {
        zone,
        hash,
        size: bytes.len() as u64,
        title,
        id,
        note_type,
        tags,
        sensitivity,
        date,
        source: sidecar.map(|s| Source {
            client: s.client,
            device_id: s.device_id,
            captured_at: s.captured_at,
            original_name: s.original_name,
        }),
        content,
        next_cursor,
        path,
    })
}

/// The one file with this id.
fn path_of(context: &Context, vault: &Vault, id: &str) -> Result<String, ToolError> {
    if !is_ulid(id) {
        return Err(invalid("id must be a ULID"));
    }
    let mut paths = context.synced_index(vault)?.paths_with_id(id)?;
    match paths.len() {
        0 => Err(ToolError::not_found("note")),
        1 => Ok(paths.remove(0)),
        n => {
            paths.truncate(MAX_NAMED_PATHS);
            Err(ToolError::new(
                ErrorCode::Conflict,
                format!(
                    "{n} files have this id; read one by path: {}",
                    paths.join(", ")
                ),
            ))
        }
    }
}

/// The part of `text` from byte `start`, at most [`MAX_READ_BYTES`] long,
/// and where the rest begins.
fn slice(text: &str, start: usize) -> Result<(&str, Option<usize>), ToolError> {
    if start > text.len() || !text.is_char_boundary(start) {
        return Err(invalid("the cursor is not valid for this note"));
    }
    let mut end = text.len().min(start + MAX_READ_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Ok((&text[start..end], (end < text.len()).then_some(end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_between_characters() {
        let text = "é".repeat(MAX_READ_BYTES);
        let mut seen = String::new();
        let mut start = Some(0);
        while let Some(at) = start {
            let (part, next) = slice(&text, at).unwrap();
            assert!(part.len() <= MAX_READ_BYTES);
            seen.push_str(part);
            start = next;
        }
        assert_eq!(seen, text);
        assert!(slice(&text, 1).is_err(), "inside a character");
        assert!(slice(&text, text.len() + 1).is_err());
        // An odd limit lands inside a two-byte character.
        let odd = format!("a{text}");
        let (part, next) = slice(&odd, 0).unwrap();
        assert_eq!(part.len(), MAX_READ_BYTES - 1);
        assert_eq!(next, Some(MAX_READ_BYTES - 1));
    }
}
