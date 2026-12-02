//! Text extraction for indexing (`SPEC.md` §6.4, §9.3).
//!
//! Pure: callers pass file bytes in. Markdown, plain text and JSON are
//! supported now; PDF, images and Office files arrive with milestone M3.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use serde_json::Value;

use crate::{
    access::Sensitivity,
    capture::split_name,
    note::{Frontmatter, WikiNote, may_be_labelled_secret},
    sidecar::Sidecar,
    time::Timestamp,
};

/// Longest title taken from a file's first line.
const MAX_TITLE_CHARS: usize = 80;

/// What the index stores about a file's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    /// A human title.
    pub title: String,
    /// Searchable text.
    pub body: String,
    /// Tags from frontmatter or the raw sidecar.
    pub tags: Vec<String>,
    /// Sensitivity from frontmatter or the raw sidecar (`private` if none).
    /// For a raw file with both, the stricter label. `secret` when the
    /// sidecar cannot be read, or when a Markdown file has a label that cannot
    /// be read and may say so.
    pub sensitivity: Sensitivity,
    /// Id from the raw sidecar, else from frontmatter.
    pub id: Option<String>,
    /// Page type from frontmatter.
    pub note_type: Option<String>,
    /// The note's date: when a raw file was captured, else a page's
    /// `updated` (or `created`) time.
    pub date: Option<Timestamp>,
}

/// The kinds of file this module can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `.md`, `.markdown`
    Markdown,
    /// `.txt`, `.text`
    Text,
    /// `.json`
    Json,
}

/// The kind of a file from its name, or `None` if it is not supported yet.
pub fn kind_of(file_name: &str) -> Option<Kind> {
    let (_, ext) = split_name(file_name);
    match ext?.to_ascii_lowercase().as_str() {
        "md" | "markdown" => Some(Kind::Markdown),
        "txt" | "text" => Some(Kind::Text),
        "json" => Some(Kind::Json),
        _ => None,
    }
}

/// Why a file counts as `secret` although no label that was read says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelProblem {
    /// The raw file's sidecar cannot be read.
    Sidecar,
    /// Markdown frontmatter that cannot be read and may say `secret`.
    Frontmatter {
        /// The line where reading failed.
        line: usize,
    },
    /// A `sensitivity` key in another spelling that may say `secret`.
    Key,
    /// Markdown saved as UTF-16.
    Utf16,
}

/// Why a file's label cannot be read, if that makes it count as `secret`.
/// `None` for a file whose sidecar already says `secret`. Only Markdown files
/// carry a label of their own, so `bytes` matter for no other kind.
pub fn label_problem(file_name: &str, bytes: &[u8], sidecar: &Sidecar) -> Option<LabelProblem> {
    match sidecar {
        Sidecar::Unreadable => return Some(LabelProblem::Sidecar),
        Sidecar::Read(m) if m.effective_sensitivity() == Sensitivity::Secret => return None,
        Sidecar::Read(_) | Sidecar::Absent => {}
    }
    if kind_of(file_name) != Some(Kind::Markdown) {
        return None;
    }
    if is_utf16(bytes) {
        return Some(LabelProblem::Utf16);
    }
    let text = String::from_utf8_lossy(bytes);
    match WikiNote::parse(&text) {
        Ok(note) => {
            let front = note.frontmatter;
            (front.has_unread_secret_label() && front.sensitivity != Some(Sensitivity::Secret))
                .then_some(LabelProblem::Key)
        }
        Err(err) => {
            may_be_labelled_secret(&text).then_some(LabelProblem::Frontmatter { line: err.line })
        }
    }
}

/// The sensitivity to enforce on a file, given what [`extract`] returned for
/// it. A file whose text cannot be extracted has only its sidecar's level.
pub fn sensitivity_of(extracted: Option<&Extracted>, sidecar: &Sidecar) -> Sensitivity {
    extracted
        .map(|e| e.sensitivity)
        .or_else(|| sidecar.sensitivity())
        .unwrap_or_default()
}

/// Extract text from a file. `sidecar` is what a raw file has beside it, and
/// [`Sidecar::Absent`] for other files. Returns `None` for unsupported file
/// types.
pub fn extract(file_name: &str, bytes: &[u8], sidecar: &Sidecar) -> Option<Extracted> {
    let kind = kind_of(file_name)?;
    let text = String::from_utf8_lossy(bytes);
    let (stem, _) = split_name(file_name);

    let mut front = Frontmatter::default();
    let (mut title, body, mut tags, mut sensitivity) = match kind {
        Kind::Markdown => match WikiNote::parse(&text) {
            Ok(note) => {
                front = note.frontmatter;
                let title = front.title.take().or_else(|| first_heading(&note.body));
                let tags = core::mem::take(&mut front.tags);
                (title, note.body, tags, front.sensitivity)
            }
            // A page with broken frontmatter is still read as text.
            Err(_) => (first_heading(&text), text.to_string(), Vec::new(), None),
        },
        Kind::Text => (None, text.to_string(), Vec::new(), None),
        Kind::Json => (
            json_title(&text).or_else(|| Some(stem.to_string())),
            flatten_json(&text),
            Vec::new(),
            None,
        ),
    };

    let metadata = sidecar.metadata();
    if let Some(meta) = metadata {
        if title.is_none() {
            title = meta
                .original_name
                .as_deref()
                .map(|n| split_name(n).0.to_string());
        }
        for tag in &meta.tags {
            if !tags.contains(tag) {
                tags.push(tag.clone());
            }
        }
    }
    // Raw content is data: a label inside it can raise the sensitivity
    // chosen at capture, never lower it.
    if let Some(captured) = sidecar.sensitivity() {
        sensitivity = Some(sensitivity.map_or(captured, |own| own.max(captured)));
    }
    // A label that may say `secret` and cannot be read counts as one.
    if label_problem(file_name, bytes, sidecar).is_some() {
        sensitivity = Some(Sensitivity::Secret);
    }
    let title = title
        .or_else(|| first_line(&body))
        .unwrap_or_else(|| stem.to_string());

    Some(Extracted {
        title,
        body,
        tags,
        sensitivity: sensitivity.unwrap_or_default(),
        id: metadata.map(|s| s.id.clone()).or(front.id),
        note_type: front.note_type,
        date: metadata
            .map(|s| s.captured_at.clone())
            .or(front.updated)
            .or(front.created),
    })
}

/// Whether the bytes start with a UTF-16 byte order mark.
fn is_utf16(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff])
}

fn first_heading(markdown: &str) -> Option<String> {
    markdown.lines().find_map(|line| {
        let heading = line.strip_prefix("# ")?.trim();
        (!heading.is_empty()).then(|| heading.to_string())
    })
}

fn first_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().take(MAX_TITLE_CHARS).collect())
}

/// A JSON file's top-level `title` or `name` string, if it has one.
fn json_title(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    ["title", "name"].iter().find_map(|key| {
        value
            .get(*key)?
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(MAX_TITLE_CHARS).collect())
    })
}

/// JSON as `key.path: value` lines, so names and values are both searchable.
/// Text that is not valid JSON is indexed as-is.
fn flatten_json(text: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return text.to_string();
    };
    let mut lines = Vec::new();
    walk(&value, "", &mut lines);
    lines.join("\n")
}

fn walk(value: &Value, path: &str, lines: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                let child = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                walk(v, &child, lines);
            }
        }
        Value::Array(items) => {
            for v in items {
                walk(v, path, lines);
            }
        }
        Value::Null => {}
        Value::String(s) => lines.push(label(path, s)),
        other => lines.push(label(path, &other.to_string())),
    }
}

fn label(path: &str, value: &str) -> String {
    if path.is_empty() {
        value.to_string()
    } else {
        format!("{path}: {value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sidecar::RawSidecar, time::Timestamp};
    use alloc::vec;

    #[test]
    fn kinds() {
        assert_eq!(kind_of("a.MD"), Some(Kind::Markdown));
        assert_eq!(kind_of("a.txt"), Some(Kind::Text));
        assert_eq!(kind_of("a.json"), Some(Kind::Json));
        assert_eq!(kind_of("a.pdf"), None);
        assert_eq!(kind_of("README"), None);
        assert!(extract("scan.pdf", b"%PDF", &Sidecar::Absent).is_none());
    }

    #[test]
    fn markdown_with_frontmatter() {
        let page = "---\ntitle: Rust Ownership\ntags: [rust]\nsensitivity: internal\n---\n# Heading\nBorrowing rules.\n";
        let e = extract("ownership.md", page.as_bytes(), &Sidecar::Absent).unwrap();
        assert_eq!(e.title, "Rust Ownership");
        assert_eq!(e.body, "# Heading\nBorrowing rules.\n");
        assert_eq!(e.tags, ["rust"]);
        assert_eq!(e.sensitivity, Sensitivity::Internal);
    }

    #[test]
    fn markdown_titles_fall_back() {
        let e = extract("x.md", b"intro\n# The Heading\n", &Sidecar::Absent).unwrap();
        assert_eq!(e.title, "The Heading");
        let e = extract("x.md", b"just a line\n", &Sidecar::Absent).unwrap();
        assert_eq!(e.title, "just a line");
        let e = extract("my-note.md", b"", &Sidecar::Absent).unwrap();
        assert_eq!(e.title, "my-note");
        assert_eq!(e.sensitivity, Sensitivity::Private);
    }

    #[test]
    fn broken_frontmatter_is_still_text() {
        let e = extract(
            "x.md",
            b"---\ncreated: 2024-01-01\n---\n# Kept\n",
            &Sidecar::Absent,
        )
        .unwrap();
        assert!(e.body.contains("# Kept"));
        assert_eq!(e.title, "Kept");
        assert_eq!(e.sensitivity, Sensitivity::Private);
    }

    #[test]
    fn unreadable_secret_labels_stay_secret() {
        for page in [
            "\u{feff}---\nsensitivity: secret\n---\n# Bank\n",
            "---\ncreated: 2024-01-01\nsensitivity: secret\n---\n# Bank\n",
            "---\nsensitivity: secrt\n---\n# Bank\n",
            "---\nsensitivity: secret\n# Bank\n",
        ] {
            let e = extract("x.md", page.as_bytes(), &Sidecar::Absent).unwrap();
            assert_eq!(e.sensitivity, Sensitivity::Secret, "{page:?}");
        }
        // A broken page is never less than private, whatever it says.
        let page = b"---\ntags: one\nsensitivity: public\n---\n";
        let e = extract("x.md", page, &Sidecar::Absent).unwrap();
        assert_eq!(e.sensitivity, Sensitivity::Private);
        for mark in [[0xff, 0xfe], [0xfe, 0xff]] {
            let e = extract("x.md", &[mark[0], mark[1], b'x', 0], &Sidecar::Absent).unwrap();
            assert_eq!(e.sensitivity, Sensitivity::Secret);
        }
    }

    #[test]
    fn json_is_flattened() {
        let e = extract(
            "data.json",
            br#"{"city":"Oslo","trip":{"days":3,"tags":["fjord","hike"]}}"#,
            &Sidecar::Absent,
        )
        .unwrap();
        assert_eq!(
            e.body,
            "city: Oslo\ntrip.days: 3\ntrip.tags: fjord\ntrip.tags: hike"
        );
        assert_eq!(e.title, "data");
        let e = extract("trip.json", br#"{"name":"Oslo weekend"}"#, &Sidecar::Absent).unwrap();
        assert_eq!(e.title, "Oslo weekend");
        let e = extract("bad.json", b"{not json", &Sidecar::Absent).unwrap();
        assert_eq!(e.body, "{not json");
        assert_eq!(e.title, "bad");
    }

    #[test]
    fn raw_sidecar_adds_title_tags_and_sensitivity() {
        let meta = RawSidecar {
            id: "01JDX5Z0000000000000000000".into(),
            client: "cli".into(),
            device_id: "k7f3".into(),
            captured_at: Timestamp::parse("2026-11-30T19:00:00Z").unwrap(),
            original_name: Some("Shopping List.txt".into()),
            sensitivity: Some(Sensitivity::Secret),
            tags: vec!["errands".into()],
        };
        let e = extract(
            "20261130T190000Z-k7f3.txt",
            b"milk\neggs",
            &Sidecar::Read(meta.clone()),
        )
        .unwrap();
        assert_eq!(e.title, "Shopping List");
        assert_eq!(e.tags, ["errands"]);
        assert_eq!(e.sensitivity, Sensitivity::Secret);
    }

    #[test]
    fn secret_labels_under_other_spellings_stay_secret() {
        for front in [
            "Sensitivity: secret",
            "SENSITIVITY: secret",
            "\"sensitivity\": secret",
            "Sensitivity: secrt",
            "sensitivity: public\nSensitivity: secret",
        ] {
            let page = format!("---\n{front}\n---\n");
            let e = extract("x.md", page.as_bytes(), &Sidecar::Absent).unwrap();
            assert_eq!(e.sensitivity, Sensitivity::Secret, "{front:?}");
        }
        for (front, level) in [
            ("nested:\n  sensitivity: secret", Sensitivity::Private),
            ("# Sensitivity: secret", Sensitivity::Private),
            ("sensitivity:", Sensitivity::Private),
            (
                "sensitivity: internal\nSensitivity: public",
                Sensitivity::Internal,
            ),
        ] {
            let page = format!("---\n{front}\n---\n");
            let e = extract("x.md", page.as_bytes(), &Sidecar::Absent).unwrap();
            assert_eq!(e.sensitivity, level, "{front:?}");
        }
    }

    #[test]
    fn frontmatter_gives_id_type_and_date() {
        let page = "---\nid: 01JDX6A1B2C3D4E5F6G7H8J9K0\ntype: concept\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-02-01T00:00:00Z\n---\nx";
        let e = extract("x.md", page.as_bytes(), &Sidecar::Absent).unwrap();
        assert_eq!(e.id.as_deref(), Some("01JDX6A1B2C3D4E5F6G7H8J9K0"));
        assert_eq!(e.note_type.as_deref(), Some("concept"));
        assert_eq!(e.date.unwrap().as_str(), "2026-02-01T00:00:00Z");
        let e = extract("x.md", b"no frontmatter", &Sidecar::Absent).unwrap();
        assert_eq!((e.id, e.note_type, e.date), (None, None, None));
    }

    #[test]
    fn label_problems_are_what_make_a_file_secret_without_a_label() {
        let meta = |level| {
            Sidecar::Read(RawSidecar {
                id: "01JDX5Z0000000000000000000".into(),
                client: "cli".into(),
                device_id: "k7f3".into(),
                captured_at: Timestamp::parse("2026-11-30T19:00:00Z").unwrap(),
                original_name: None,
                sensitivity: Some(level),
                tags: vec![],
            })
        };
        let (absent, unreadable) = (Sidecar::Absent, Sidecar::Unreadable);
        let private = meta(Sensitivity::Private);
        let secret = meta(Sensitivity::Secret);
        let broken = "---\ntags: one\nsensitivity: secret\n---\n";
        let key = "---\nSensitivity: secret\n---\n";
        let frontmatter = Some(LabelProblem::Frontmatter { line: 2 });
        let cases: [(&str, &[u8], &Sidecar, Option<LabelProblem>); 14] = [
            ("a.pdf", b"x", &unreadable, Some(LabelProblem::Sidecar)),
            (
                "a.md",
                broken.as_bytes(),
                &unreadable,
                Some(LabelProblem::Sidecar),
            ),
            ("a.md", broken.as_bytes(), &absent, frontmatter),
            ("a.markdown", broken.as_bytes(), &private, frontmatter),
            ("a.md", key.as_bytes(), &absent, Some(LabelProblem::Key)),
            ("a.md", b"\xff\xfex\0", &absent, Some(LabelProblem::Utf16)),
            // Secret by a label that was read.
            ("a.md", broken.as_bytes(), &secret, None),
            ("a.md", b"---\nsensitivity: secret\n---\n", &absent, None),
            (
                "a.md",
                b"---\nsensitivity: secret\nSensitivity: secret\n---\n",
                &absent,
                None,
            ),
            // Not secret at all.
            ("a.md", b"---\ntags: one\n---\n", &absent, None),
            ("a.md", b"text", &private, None),
            ("a.txt", broken.as_bytes(), &absent, None),
            ("a.pdf", b"x", &absent, None),
            ("a.pdf", b"x", &private, None),
        ];
        for (name, bytes, sidecar, expected) in cases {
            let problem = label_problem(name, bytes, sidecar);
            assert_eq!(problem, expected, "{name} {bytes:?} {sidecar:?}");
            let e = extract(name, bytes, sidecar);
            let level = sensitivity_of(e.as_ref(), sidecar);
            if problem.is_some() {
                assert_eq!(level, Sensitivity::Secret, "{name} {bytes:?}");
            }
        }
    }

    #[test]
    fn an_unreadable_sidecar_makes_any_raw_file_secret() {
        let unreadable = Sidecar::Unreadable;
        let page = b"---\nsensitivity: public\n---\nx";
        for (name, bytes) in [("a.md", &page[..]), ("a.txt", b"x"), ("a.json", b"{}")] {
            let e = extract(name, bytes, &unreadable).unwrap();
            assert_eq!(e.sensitivity, Sensitivity::Secret, "{name}");
            assert_eq!(sensitivity_of(Some(&e), &unreadable), Sensitivity::Secret);
        }
        // So for a file whose text cannot be read at all.
        assert_eq!(sensitivity_of(None, &unreadable), Sensitivity::Secret);
        assert_eq!(sensitivity_of(None, &Sidecar::Absent), Sensitivity::Private);
    }

    #[test]
    fn raw_content_cannot_lower_its_captured_sensitivity() {
        let mut meta = RawSidecar {
            id: "01JDX5Z0000000000000000000".into(),
            client: "cli".into(),
            device_id: "k7f3".into(),
            captured_at: Timestamp::parse("2026-11-30T19:00:00Z").unwrap(),
            original_name: None,
            sensitivity: Some(Sensitivity::Secret),
            tags: vec![],
        };
        let page = b"---\nid: 01JDX6A1B2C3D4E5F6G7H8J9K0\nsensitivity: public\n---\nx";
        let e = extract("a.md", page, &Sidecar::Read(meta.clone())).unwrap();
        assert_eq!(e.sensitivity, Sensitivity::Secret);
        assert_eq!(e.id.as_deref(), Some("01JDX5Z0000000000000000000"));
        assert_eq!(e.date.unwrap().as_str(), "2026-11-30T19:00:00Z");

        // An unlabelled capture is private; content may only be stricter.
        meta.sensitivity = None;
        let e = extract("a.md", page, &Sidecar::Read(meta.clone())).unwrap();
        assert_eq!(e.sensitivity, Sensitivity::Private);
        let e = extract(
            "a.md",
            b"---\nsensitivity: secret\n---\n",
            &Sidecar::Read(meta.clone()),
        )
        .unwrap();
        assert_eq!(e.sensitivity, Sensitivity::Secret);
        let e = extract(
            "a.md",
            b"---\nsensitivity: secrt\n---\n",
            &Sidecar::Read(meta.clone()),
        )
        .unwrap();
        assert_eq!(e.sensitivity, Sensitivity::Secret);

        // Broken content cannot lower a secret capture either.
        meta.sensitivity = Some(Sensitivity::Secret);
        let broken = b"---\ntags: one\nsensitivity: public\n---\n";
        let e = extract("a.md", broken, &Sidecar::Read(meta.clone())).unwrap();
        assert_eq!(e.sensitivity, Sensitivity::Secret);
    }
}
