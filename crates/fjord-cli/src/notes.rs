//! `fjord search` and `fjord read` (`docs/CLI.md` §4, `SPEC.md` §9.3).
//!
//! Both run the MCP tools themselves, so the command line and an agent get
//! the same answers; `--json` prints exactly what a tool returns.

use std::io::{self, Write};

use anyhow::{Context as _, Result};
use clap::Args;
use fjord_core::{access::Preset, id::is_ulid};
use fjord_git::Vault;
use fjord_mcp::{
    cursor::Page,
    error::{ErrorCode, ToolError},
    tools::{self, Context, Note, SearchHit, ZoneName},
};
use serde::Serialize;

use crate::{Globals, UsageError};

/// Arguments for `fjord search`.
#[derive(Debug, Args)]
pub struct SearchArgs {
    /// Words to find. Every word must match; the last also as a prefix.
    query: String,

    /// Search this zone only: raw, wiki or out. May be repeated.
    #[arg(long = "zone", value_name = "ZONE", value_parser = zone)]
    zones: Vec<ZoneName>,

    /// Only notes with this tag. May be repeated; all must match.
    #[arg(long = "tag", value_name = "TAG")]
    tags: Vec<String>,

    /// Only pages of this frontmatter type.
    #[arg(long = "type", value_name = "TYPE")]
    note_type: Option<String>,

    /// Only notes dated on or after this day (YYYY-MM-DD) or RFC 3339 time.
    #[arg(long, value_name = "DATE")]
    since: Option<String>,

    /// Only notes dated on or before this day or time.
    #[arg(long, value_name = "DATE")]
    until: Option<String>,

    /// Most results to show (default 20, at most 100).
    #[arg(long, value_name = "N")]
    limit: Option<usize>,

    /// Show the results after an earlier search's `next_cursor`.
    #[arg(long, value_name = "CURSOR")]
    cursor: Option<String>,
}

/// Arguments for `fjord read`.
#[derive(Debug, Args)]
pub struct ReadArgs {
    /// A note's path from the vault's root, as search shows it, or its id.
    note: String,

    /// With --json, the part of a long note after an earlier `next_cursor`.
    #[arg(long, value_name = "CURSOR")]
    cursor: Option<String>,
}

fn zone(name: &str) -> Result<ZoneName, String> {
    match name {
        "raw" => Ok(ZoneName::Raw),
        "wiki" => Ok(ZoneName::Wiki),
        "out" => Ok(ZoneName::Out),
        _ => Err("expected raw, wiki or out".into()),
    }
}

/// The tools as the owner: whoever runs a command on this device has full
/// access to the vault, like a local stdio client (`SPEC.md` §8.2).
fn context(globals: &Globals) -> Result<Context> {
    let vault = Vault::open(globals.vault.as_deref())?;
    let root = vault
        .root
        .canonicalize()
        .with_context(|| format!("cannot open {}", vault.root.display()))?;
    Ok(Context::new(root, Preset::Owner))
}

/// Run `fjord search`.
pub fn search(args: SearchArgs, globals: Globals) -> Result<()> {
    let found = tools::search(
        &context(&globals)?,
        tools::SearchArgs {
            query: args.query,
            zones: args.zones,
            tags: args.tags,
            note_type: args.note_type,
            since: args.since,
            until: args.until,
            limit: args.limit,
            cursor: args.cursor,
        },
    )?;
    if globals.json {
        return print_json(&found);
    }
    print(&listing(&found))
}

/// Run `fjord read`.
pub fn read(args: ReadArgs, globals: Globals) -> Result<()> {
    if args.cursor.is_some() && !globals.json {
        return Err(UsageError(
            "--cursor needs --json; without it the whole note is printed".into(),
        )
        .into());
    }
    let context = context(&globals)?;
    // A path in a zone always has a `/`, so an id cannot be mistaken for one.
    let (path, id) = if is_ulid(&args.note) {
        (None, Some(args.note.clone()))
    } else {
        (Some(args.note.clone()), None)
    };
    let hint = |e| with_hint(e, &args.note);
    if globals.json {
        let args = tools::ReadArgs {
            path,
            id,
            cursor: args.cursor,
        };
        return print_json(&tools::read(&context, args).map_err(hint)?);
    }
    let note = tools::read_whole(&context, path, id).map_err(hint)?;
    let terminal = io::IsTerminal::is_terminal(&io::stdout());
    match &note.content {
        // Piped on, the text is passed through byte for byte.
        Some(text) if !terminal => print(text),
        Some(text) => print(&for_terminal(text)),
        None => print(&metadata(&note)),
    }
}

/// Say which note was not found, and how paths are written.
fn with_hint(mut error: ToolError, asked: &str) -> ToolError {
    if error.code == ErrorCode::NotFound {
        error.message = format!(
            "{}: {} (paths start at the vault's root, as `fjord search` shows them)",
            error.message,
            one_line(asked)
        );
    }
    error
}

/// Search results for people.
fn listing(found: &Page<SearchHit>) -> String {
    if found.items.is_empty() {
        return "No matches.\n".into();
    }
    let mut out = String::new();
    for hit in &found.items {
        out.push_str(&format!(
            "{}  {}\n    {}\n",
            visible(&hit.path),
            one_line(&hit.title),
            one_line(&hit.snippet)
        ));
    }
    if let Some(next) = &found.next_cursor {
        out.push_str(&format!("More matches: add --cursor {next}\n"));
    }
    out
}

/// What is known about a file whose text cannot be read.
fn metadata(note: &Note) -> String {
    let mut rows = vec![
        ("Title", one_line(&note.title)),
        ("Size", format!("{} bytes", note.size)),
        ("Sensitivity", note.sensitivity.as_str().to_string()),
    ];
    if !note.tags.is_empty() {
        rows.push(("Tags", one_line(&note.tags.join(", "))));
    }
    if let Some(id) = &note.id {
        rows.push(("Id", one_line(id)));
    }
    if let Some(source) = &note.source {
        rows.push((
            "Captured",
            one_line(&format!(
                "{} by {} on {}",
                source.captured_at, source.client, source.device_id
            )),
        ));
        if let Some(name) = &source.original_name {
            rows.push(("Was", one_line(name)));
        }
    }
    let mut out = format!(
        "{}\nNo text can be read from this file yet: until M3, only UTF-8 Markdown, \
         plain text and JSON.\n",
        visible(&note.path)
    );
    for (label, value) in rows {
        out.push_str(&format!("{label:<12} {value}\n"));
    }
    out
}

/// `text` on one line, without control characters.
fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` with each control character shown as `�`, spaces kept as they are.
fn visible(text: &str) -> String {
    text.replace(char::is_control, "\u{fffd}")
}

/// A note's text without control characters a terminal would act on, such as
/// escape sequences in captured content.
fn for_terminal(text: &str) -> String {
    let mut out: String = text
        .chars()
        .filter(|c| *c != '\r')
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() => '\u{fffd}',
            c => c,
        })
        .collect();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn print_json(value: &impl Serialize) -> Result<()> {
    print(&format!("{}\n", serde_json::to_string_pretty(value)?))
}

/// Write to standard output. A reader that stops early, such as `head`, is
/// not an error.
fn print(text: &str) -> Result<()> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
            Err(e).context("cannot write to standard output")
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_output_keeps_lines_but_no_escape_sequences() {
        let text = "a\r\n\tb\u{1b}]0;title\u{7}\u{9b}31m";
        assert_eq!(
            for_terminal(text),
            "a\n\tb\u{fffd}]0;title\u{fffd}\u{fffd}31m\n"
        );
        assert_eq!(for_terminal(""), "");
        assert_eq!(one_line(" a\n\u{1b}b   c "), "a b c");
        assert_eq!(
            visible("wiki/two  spaces\n.md"),
            "wiki/two  spaces\u{fffd}.md"
        );
    }
}
