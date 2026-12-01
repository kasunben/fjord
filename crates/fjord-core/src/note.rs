//! Wiki pages: Markdown with YAML frontmatter (`SPEC.md` §6.5).
//!
//! Frontmatter is read with a small YAML subset so this crate stays
//! `no_std`: plain, single- and double-quoted scalars, flow lists (`[a, b]`),
//! block lists (`- a`) and booleans. Fjord's own keys are parsed and written
//! in a canonical form; any other key, comment or blank line is kept
//! verbatim, in order, so people's own metadata survives a round trip.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt;

use crate::{
    access::Sensitivity,
    id::{is_slug, is_ulid},
    time::Timestamp,
};

/// The frontmatter fence.
const FENCE: &str = "---";

/// The byte order mark some editors start a file with.
const BYTE_ORDER_MARK: char = '\u{feff}';

/// Fjord's own frontmatter keys, in canonical order.
pub const KNOWN_KEYS: [&str; 9] = [
    "id",
    "title",
    "type",
    "sensitivity",
    "tags",
    "sources",
    "created",
    "updated",
    "locked",
];

/// A wiki page: frontmatter plus Markdown body.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WikiNote {
    /// Parsed frontmatter.
    pub frontmatter: Frontmatter,
    /// Everything after the closing fence, byte for byte.
    pub body: String,
}

/// Wiki page metadata. Every Fjord field is optional when parsing, because
/// people write pages too; the curator fills the gaps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frontmatter {
    /// Stable page id (ULID), kept across renames.
    pub id: Option<String>,
    /// Page title.
    pub title: Option<String>,
    /// Page type, e.g. `concept`, `entity`, `journal`.
    pub note_type: Option<String>,
    /// Sensitivity label; absent means [`Sensitivity::Private`].
    pub sensitivity: Option<Sensitivity>,
    /// Tags.
    pub tags: Vec<String>,
    /// Ids of the raw sources this page was built from.
    pub sources: Vec<String>,
    /// When the page was created.
    pub created: Option<Timestamp>,
    /// When the page was last updated.
    pub updated: Option<Timestamp>,
    /// `true` keeps the curator out of this page.
    pub locked: bool,
    /// Other keys, comments and blank lines, verbatim and in order.
    pub extra: Vec<String>,
}

impl Frontmatter {
    /// The sensitivity to enforce: the label, or `private` when unlabelled.
    pub fn effective_sensitivity(&self) -> Sensitivity {
        self.sensitivity.unwrap_or_default()
    }

    /// Whether a key Fjord does not know looks like a sensitivity label that
    /// may say `secret`, e.g. `Sensitivity: secret`. Nested keys are not
    /// labels.
    pub fn has_unread_secret_label(&self) -> bool {
        self.extra
            .iter()
            .filter_map(|chunk| chunk.lines().next())
            .any(|line| !line.starts_with([' ', '\t']) && is_doubtful_label(line))
    }

    fn is_empty(&self) -> bool {
        *self == Frontmatter::default()
    }
}

/// Why a page's frontmatter could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteError {
    /// 1-based line number in the page.
    pub line: usize,
    /// What is wrong, in plain words.
    pub message: String,
}

impl fmt::Display for NoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl core::error::Error for NoteError {}

fn err(line: usize, message: impl Into<String>) -> NoteError {
    NoteError {
        line,
        message: message.into(),
    }
}

/// Returns `true` for a valid tag: non-empty, no whitespace, not starting
/// with `#`.
pub fn is_tag(tag: &str) -> bool {
    !tag.is_empty() && !tag.starts_with('#') && !tag.chars().any(char::is_whitespace)
}

impl WikiNote {
    /// Parse a page. Text without a leading `---` fence has no frontmatter.
    /// A byte order mark before the fence is ignored.
    pub fn parse(text: &str) -> Result<Self, NoteError> {
        let Some(after_open) = open_frontmatter(text) else {
            return Ok(Self {
                frontmatter: Frontmatter::default(),
                body: text.to_string(),
            });
        };

        // Collect frontmatter lines up to the closing fence.
        let mut lines: Vec<&str> = Vec::new();
        let mut rest = after_open;
        let body = loop {
            if rest.is_empty() {
                return Err(err(1, "frontmatter starts with --- but never ends"));
            }
            let (line, next) = split_line(rest);
            if closes_frontmatter(line) {
                break next;
            }
            lines.push(line.trim_end_matches('\r'));
            rest = next;
        };

        let frontmatter = parse_frontmatter(&lines)?;
        Ok(Self {
            frontmatter,
            body: body.to_string(),
        })
    }

    /// Serialise in canonical form. A page with no frontmatter fields and
    /// no extra lines is written as its body alone.
    pub fn to_markdown(&self) -> String {
        if self.frontmatter.is_empty() {
            return self.body.clone();
        }
        let fm = &self.frontmatter;
        let mut out = String::from("---\n");
        let mut scalar = |key: &str, value: Option<&str>| {
            if let Some(v) = value {
                out.push_str(&format!("{key}: {}\n", quote_scalar(v, false)));
            }
        };
        scalar("id", fm.id.as_deref());
        scalar("title", fm.title.as_deref());
        scalar("type", fm.note_type.as_deref());
        scalar("sensitivity", fm.sensitivity.map(Sensitivity::as_str));
        if !fm.tags.is_empty() {
            out.push_str(&format!("tags: {}\n", flow_list(&fm.tags)));
        }
        if !fm.sources.is_empty() {
            out.push_str(&format!("sources: {}\n", flow_list(&fm.sources)));
        }
        if let Some(t) = &fm.created {
            out.push_str(&format!("created: {t}\n"));
        }
        if let Some(t) = &fm.updated {
            out.push_str(&format!("updated: {t}\n"));
        }
        if fm.locked {
            out.push_str("locked: true\n");
        }
        for chunk in &fm.extra {
            out.push_str(chunk);
            out.push('\n');
        }
        out.push_str("---\n");
        out.push_str(&self.body);
        out
    }
}

/// If `text` starts with a `---` line, return what follows it.
fn open_frontmatter(text: &str) -> Option<&str> {
    let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    let (line, rest) = text.split_once('\n')?;
    (line.trim_end() == FENCE).then_some(rest)
}

/// Whether this line ends a frontmatter block.
fn closes_frontmatter(line: &str) -> bool {
    matches!(line.trim_end(), FENCE | "...")
}

/// Whether a page whose frontmatter cannot be read may be labelled `secret`:
/// true if any `sensitivity` line in the block says anything but plainly
/// `public`, `internal` or `private`. A block that never ends runs to the end
/// of the text.
pub fn may_be_labelled_secret(text: &str) -> bool {
    open_frontmatter(text).is_some_and(|block| {
        block
            .lines()
            .take_while(|line| !closes_frontmatter(line))
            .any(is_doubtful_label)
    })
}

/// Whether `line` is a sensitivity label that does not clearly stay below
/// `secret`. The key is matched loosely (indented, quoted, any letter case,
/// missing its colon), since Fjord could not read it as a label.
fn is_doubtful_label(line: &str) -> bool {
    const KEY: &str = "sensitivity";
    let line = line.trim_start_matches([' ', '\t', '-', '"', '\'']);
    let Some((key, rest)) = line.split_at_checked(KEY.len()) else {
        return false;
    };
    let longer_word = rest.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-');
    if !key.eq_ignore_ascii_case(KEY) || longer_word {
        return false;
    }
    let value = rest
        .trim_start_matches(['"', '\'', ' ', '\t'])
        .strip_prefix(':')
        .and_then(|raw| {
            parse_scalar(strip_comment(raw.trim_start()), false)
                .ok()
                .flatten()
        });
    !value.is_some_and(|name| {
        Sensitivity::from_name(&name.to_ascii_lowercase())
            .is_some_and(|level| level < Sensitivity::Secret)
    })
}

/// Split off the first line (without its `\n`) and the remainder.
fn split_line(text: &str) -> (&str, &str) {
    match text.find('\n') {
        Some(i) => (&text[..i], &text[i + 1..]),
        None => (text, ""),
    }
}

fn is_continuation(line: &str) -> bool {
    line.starts_with(' ') || line.starts_with('\t') || line == "-" || line.starts_with("- ")
}

fn parse_frontmatter(lines: &[&str]) -> Result<Frontmatter, NoteError> {
    let mut fm = Frontmatter::default();
    let mut seen: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        // Page line numbers: line 1 is the opening fence.
        let line_no = i + 2;
        let line = lines[i];
        if line.trim().is_empty() || line.starts_with('#') {
            fm.extra.push(line.to_string());
            i += 1;
            continue;
        }
        if is_continuation(line) {
            return Err(err(line_no, "indented line without a key above it"));
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err(err(line_no, "expected `key: value`"));
        };
        let key = key.trim();

        // Gather continuation lines, allowing blank lines inside a block.
        let mut end = i + 1;
        while end < lines.len() {
            if is_continuation(lines[end]) {
                end += 1;
            } else if lines[end].trim().is_empty() {
                let next = lines[end..].iter().position(|l| !l.trim().is_empty());
                match next {
                    Some(offset) if is_continuation(lines[end + offset]) => end += offset,
                    _ => break,
                }
            } else {
                break;
            }
        }
        let continuation = &lines[i + 1..end];

        if KNOWN_KEYS.contains(&key) {
            if seen.contains(&key) {
                return Err(err(line_no, format!("`{key}` appears twice")));
            }
            seen.push(key);
            set_known(&mut fm, key, value.trim(), continuation, line_no)?;
        } else {
            fm.extra.push(lines[i..end].join("\n"));
        }
        i = end;
    }
    Ok(fm)
}

/// A value read for a known key.
enum Value {
    Null,
    Scalar(String),
    List(Vec<String>),
}

fn read_value(raw: &str, continuation: &[&str], line_no: usize) -> Result<Value, NoteError> {
    if !continuation.is_empty() {
        if !raw.is_empty() {
            return Err(err(
                line_no,
                "a value cannot continue on the next line here",
            ));
        }
        let mut items = Vec::new();
        for (offset, line) in continuation.iter().enumerate() {
            let item_line = line_no + 1 + offset;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some(item) = trimmed.strip_prefix('-') else {
                return Err(err(item_line, "only `- item` lists are supported here"));
            };
            match parse_scalar(item.trim(), false).map_err(|m| err(item_line, m))? {
                Some(s) => items.push(s),
                None => return Err(err(item_line, "empty list item")),
            }
        }
        return Ok(Value::List(items));
    }
    let raw = strip_comment(raw);
    if raw.starts_with('[') {
        return parse_flow_list(raw)
            .map(Value::List)
            .map_err(|m| err(line_no, m));
    }
    Ok(
        match parse_scalar(raw, false).map_err(|m| err(line_no, m))? {
            Some(s) => Value::Scalar(s),
            None => Value::Null,
        },
    )
}

fn set_known(
    fm: &mut Frontmatter,
    key: &str,
    raw: &str,
    continuation: &[&str],
    line_no: usize,
) -> Result<(), NoteError> {
    let value = read_value(raw, continuation, line_no)?;
    let fail = |what: &str| err(line_no, format!("`{key}` {what}"));
    match key {
        "tags" | "sources" => {
            let items = match value {
                Value::Null => Vec::new(),
                Value::List(items) => items,
                Value::Scalar(_) => return Err(fail("must be a list, e.g. [a, b]")),
            };
            if key == "tags" {
                if let Some(bad) = items.iter().find(|t| !is_tag(t)) {
                    return Err(fail(&format!("has an invalid tag `{bad}`")));
                }
                fm.tags = items;
            } else {
                if let Some(bad) = items.iter().find(|s| !is_ulid(s)) {
                    return Err(fail(&format!("has `{bad}`, which is not a ULID")));
                }
                fm.sources = items;
            }
        }
        _ => {
            let text = match value {
                Value::Null => return Ok(()),
                Value::Scalar(s) => s,
                Value::List(_) => return Err(fail("must be a single value, not a list")),
            };
            match key {
                "id" if is_ulid(&text) => fm.id = Some(text),
                "id" => return Err(fail("must be a ULID")),
                "title" => fm.title = Some(text),
                "type" if is_slug(&text) => fm.note_type = Some(text),
                "type" => return Err(fail("must be lowercase letters, digits, - or _")),
                "sensitivity" => {
                    fm.sensitivity = Some(
                        Sensitivity::from_name(&text)
                            .ok_or_else(|| fail("must be public, internal, private or secret"))?,
                    );
                }
                "created" | "updated" => {
                    let t = Timestamp::parse(&text).map_err(|e| fail(&e.to_string()))?;
                    if key == "created" {
                        fm.created = Some(t);
                    } else {
                        fm.updated = Some(t);
                    }
                }
                "locked" => {
                    fm.locked = match text.as_str() {
                        "true" => true,
                        "false" => false,
                        _ => return Err(fail("must be true or false")),
                    };
                }
                _ => unreachable!("all known keys are handled"),
            }
        }
    }
    Ok(())
}

/// Remove a trailing ` # comment` that is outside quotes.
fn strip_comment(raw: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut prev_space = true;
    for (i, c) in raw.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' && prev_space => return raw[..i].trim_end(),
            None => {}
        }
        prev_space = c == ' ' || c == '\t';
    }
    raw.trim_end()
}

/// Parse one scalar. `None` means null (`~`, `null` or nothing).
fn parse_scalar(raw: &str, in_flow: bool) -> Result<Option<String>, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "~" || raw == "null" {
        return Ok(None);
    }
    if let Some(inner) = raw.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = inner.chars();
        loop {
            match chars.next() {
                None => return Err("unterminated double-quoted string".into()),
                Some('"') => break,
                Some('\\') => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    other => {
                        return Err(format!("unsupported escape `\\{}`", other.unwrap_or(' ')));
                    }
                },
                Some(c) => out.push(c),
            }
        }
        if !chars.as_str().trim().is_empty() {
            return Err("unexpected text after a quoted string".into());
        }
        return Ok(Some(out));
    }
    if let Some(inner) = raw.strip_prefix('\'') {
        let mut out = String::new();
        let mut chars = inner.chars().peekable();
        loop {
            match chars.next() {
                None => return Err("unterminated single-quoted string".into()),
                Some('\'') if chars.peek() == Some(&'\'') => {
                    chars.next();
                    out.push('\'');
                }
                Some('\'') => break,
                Some(c) => out.push(c),
            }
        }
        if chars.any(|c| !c.is_whitespace()) {
            return Err("unexpected text after a quoted string".into());
        }
        return Ok(Some(out));
    }
    if raw.starts_with('{') || raw.starts_with('|') || raw.starts_with('>') {
        return Err("maps and block text are not supported for this key".into());
    }
    if in_flow && raw.contains(['[', ']', '{', '}']) {
        return Err("nested lists are not supported".into());
    }
    Ok(Some(raw.to_string()))
}

fn parse_flow_list(raw: &str) -> Result<Vec<String>, String> {
    let Some(inner) = raw.strip_prefix('[').and_then(|r| r.strip_suffix(']')) else {
        return Err("a list must end with ]".into());
    };
    let mut items = Vec::new();
    let mut start = 0;
    let mut quote: Option<char> = None;
    let mut parts = Vec::new();
    for (i, c) in inner.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == ',' => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            None => {}
        }
    }
    parts.push(&inner[start..]);
    if parts.len() == 1 && parts[0].trim().is_empty() {
        return Ok(items);
    }
    for part in parts {
        match parse_scalar(part, true)? {
            Some(s) => items.push(s),
            None => return Err("empty list item".into()),
        }
    }
    Ok(items)
}

/// Words YAML readers may treat as something other than a string.
const RESERVED: [&str; 11] = [
    "true", "false", "yes", "no", "on", "off", "null", "~", "y", "n", "nan",
];

fn needs_quotes(value: &str, in_flow: bool) -> bool {
    let Some(first) = value.chars().next() else {
        return true;
    };
    value.trim() != value
        || "-?:,[]{}#&*!|>'\"%@`".contains(first)
        || value.contains(": ")
        || value.contains(" #")
        || value.ends_with(':')
        || value.chars().any(char::is_control)
        || RESERVED.iter().any(|r| r.eq_ignore_ascii_case(value))
        || looks_numeric(value)
        || (in_flow && value.contains([',', '[', ']', '{', '}']))
}

fn looks_numeric(value: &str) -> bool {
    let body = value.trim_start_matches(['+', '-']);
    let first = body.chars().next();
    matches!(first, Some(c) if c.is_ascii_digit() || c == '.')
        && body.chars().all(|c| {
            c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '_' | '+' | '-' | 'x' | 'o')
        })
}

fn quote_scalar(value: &str, in_flow: bool) -> String {
    if !needs_quotes(value, in_flow) {
        return value.to_string();
    }
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn flow_list(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|i| quote_scalar(i, true)).collect();
    format!("[{}]", quoted.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const ID: &str = "01JDX6A1B2C3D4E5F6G7H8J9K0";
    const SRC: &str = "01JDX5Z0000000000000000000";

    #[test]
    fn parses_spec_example() {
        let text = format!(
            "---\nid: {ID}   # ULID, stable across renames\ntitle: Example Concept\ntype: concept\nsensitivity: private\ntags: [example]\nsources: [{SRC}]\ncreated: 2026-11-30T19:00:00Z\nupdated: 2026-11-30T19:00:00Z\nlocked: false\n---\n# Example\n"
        );
        let note = WikiNote::parse(&text).unwrap();
        let fm = &note.frontmatter;
        assert_eq!(fm.id.as_deref(), Some(ID));
        assert_eq!(fm.title.as_deref(), Some("Example Concept"));
        assert_eq!(fm.note_type.as_deref(), Some("concept"));
        assert_eq!(fm.sensitivity, Some(Sensitivity::Private));
        assert_eq!(fm.tags, ["example"]);
        assert_eq!(fm.sources, [SRC]);
        assert!(!fm.locked);
        assert_eq!(note.body, "# Example\n");
    }

    #[test]
    fn no_frontmatter_is_all_body() {
        let note = WikiNote::parse("# Just text\n---\n").unwrap();
        assert_eq!(note.frontmatter, Frontmatter::default());
        assert_eq!(note.to_markdown(), "# Just text\n---\n");
        assert_eq!(
            note.frontmatter.effective_sensitivity(),
            Sensitivity::Private
        );
    }

    #[test]
    fn keeps_unknown_keys_comments_and_blank_lines() {
        let text = "---\ntitle: T\n# my note\naliases:\n- One\n- Two\n\ncssclass: wide\nnested:\n  a: 1\n\n  b: 2\n---\nbody";
        let note = WikiNote::parse(text).unwrap();
        assert_eq!(
            note.frontmatter.extra,
            [
                "# my note",
                "aliases:\n- One\n- Two",
                "",
                "cssclass: wide",
                "nested:\n  a: 1\n\n  b: 2"
            ]
        );
        let again = WikiNote::parse(&note.to_markdown()).unwrap();
        assert_eq!(again, note);
    }

    #[test]
    fn block_lists_and_quotes() {
        let text = "---\ntitle: \"Yes: really\"\ntags:\n  - a\n  - 'b c'\n---\n";
        let err = WikiNote::parse(text).unwrap_err();
        assert!(err.message.contains("invalid tag"), "{err}");

        let text = "---\ntitle: 'It''s here'\ntags:\n  - a\n  - \"b/c\"\n---\n";
        let note = WikiNote::parse(text).unwrap();
        assert_eq!(note.frontmatter.title.as_deref(), Some("It's here"));
        assert_eq!(note.frontmatter.tags, ["a", "b/c"]);
    }

    #[test]
    fn crlf_frontmatter_and_body_preserved() {
        let text = "---\r\ntitle: T\r\n---\r\nline\r\n";
        let note = WikiNote::parse(text).unwrap();
        assert_eq!(note.frontmatter.title.as_deref(), Some("T"));
        assert_eq!(note.body, "line\r\n");
    }

    #[test]
    fn quotes_values_that_need_it() {
        let note = WikiNote {
            frontmatter: Frontmatter {
                title: Some("yes".into()),
                tags: vec!["a,b".into(), "plain".into()],
                ..Frontmatter::default()
            },
            body: String::new(),
        };
        let text = note.to_markdown();
        assert_eq!(text, "---\ntitle: \"yes\"\ntags: [\"a,b\", plain]\n---\n");
        assert_eq!(WikiNote::parse(&text).unwrap(), note);
    }

    #[test]
    fn byte_order_mark_and_fence_spaces_are_ignored() {
        for text in [
            "\u{feff}---\nsensitivity: secret\n---\nbody",
            "\u{feff}---\r\nsensitivity: secret\r\n---\r\nbody",
            "--- \nsensitivity: secret\n---\t\nbody",
        ] {
            let note = WikiNote::parse(text).unwrap();
            let label = note.frontmatter.sensitivity;
            assert_eq!(label, Some(Sensitivity::Secret), "{text:?}");
            assert_eq!(note.body, "body", "{text:?}");
        }
        // Without frontmatter the text is kept byte for byte.
        let plain = "\u{feff}# Title\n";
        assert_eq!(WikiNote::parse(plain).unwrap().body, plain);
    }

    #[test]
    fn doubtful_labels_in_a_broken_block() {
        for line in [
            "sensitivity: secret",
            "sensitivity:secret",
            "Sensitivity: Secret",
            "  sensitivity : \"secret\" # mine",
            "\"sensitivity\": secret",
            "- sensitivity: secret",
            "sensitivity: secrt",
            "sensitivity: high",
            "sensitivity: [secret]",
            "sensitivity: \"secret",
            "sensitivity: private secret",
            "sensitivity = secret",
            "sensitivity secret",
            "sensitivity:",
        ] {
            let text = format!("---\ntags: one\n{line}\n---\n");
            assert!(may_be_labelled_secret(&text), "{line:?}");
        }
        for line in [
            "sensitivity: public",
            "sensitivity: 'internal'",
            "sensitivity: Private # fine",
            "sensitivity_note: secret",
            "title: The Secret Garden",
            "tags: one",
        ] {
            let text = format!("---\ntags: one\n{line}\n---\n");
            assert!(!may_be_labelled_secret(&text), "{line:?}");
        }
        // Every label counts, not only the first.
        assert!(may_be_labelled_secret(
            "---\nsensitivity: public\nsensitivity: secret\n---\n"
        ));
        // A block that never ends is searched to the end of the text; text
        // after a closed block, or without one, is not a label.
        assert!(may_be_labelled_secret("---\nx: 1\n\nsensitivity: secret\n"));
        assert!(!may_be_labelled_secret(
            "---\nx: 1\n---\nsensitivity: secret\n"
        ));
        assert!(!may_be_labelled_secret("sensitivity: secret\n"));
    }

    #[test]
    fn errors_name_the_line() {
        let cases = [
            ("---\ntitle: T\n", 1, "never ends"),
            ("---\ntitle: T\ntitle: U\n---\n", 3, "twice"),
            ("---\nid: nope\n---\n", 2, "ULID"),
            ("---\nsensitivity: high\n---\n", 2, "public"),
            ("---\ncreated: yesterday\n---\n", 2, "RFC 3339"),
            ("---\nlocked: maybe\n---\n", 2, "true or false"),
            ("---\ntags: one\n---\n", 2, "list"),
            ("---\ntitle: {a: 1}\n---\n", 2, "not supported"),
            ("---\n  stray\n---\n", 2, "without a key"),
            ("---\nnot a pair\n---\n", 2, "key: value"),
        ];
        for (text, line, needle) in cases {
            let e = WikiNote::parse(text).unwrap_err();
            assert_eq!(e.line, line, "{text:?}: {e}");
            assert!(e.message.contains(needle), "{text:?}: {e}");
        }
    }
}
