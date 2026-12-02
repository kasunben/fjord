//! Naming for captured raw files (`SPEC.md` §6.4).
//!
//! A raw file is stored as
//! `<raw>/<client>/<YYYYMMDDTHHMMSSZ>-<device_id>[-<slug>][-<n>].<ext>`.
//! The counter `-<n>` (from 2) is added only when the name is already
//! taken, so two captures in the same second never overwrite each other.

use alloc::{format, string::String};

use crate::time::Timestamp;

/// Longest slug kept from an original file name.
pub const MAX_SLUG_LEN: usize = 40;

/// Longest file extension kept.
pub const MAX_EXT_LEN: usize = 10;

/// Default client name for captures from the CLI.
pub const CLI_CLIENT: &str = "cli";

/// Client folder for captures over MCP.
pub const MCP_CLIENT: &str = "mcp";

/// Extension for `--text` notes.
pub const TEXT_NOTE_EXT: &str = "md";

/// Extension for standard input that is valid UTF-8.
pub const STDIN_TEXT_EXT: &str = "txt";

/// Extension for anything else without a usable extension.
pub const BINARY_EXT: &str = "bin";

/// `YYYYMMDDTHHMMSSZ` for a Unix time in seconds.
pub fn compact_utc(unix_secs: u64) -> String {
    Timestamp::from_unix_seconds(unix_secs)
        .as_str()
        .chars()
        .filter(|c| *c != '-' && *c != ':')
        .collect()
}

/// Split a file name into stem and extension at the last `.`. A leading
/// dot (as in `.bashrc`) does not start an extension.
pub fn split_name(name: &str) -> (&str, Option<&str>) {
    match name.rfind('.') {
        Some(0) | None => (name, None),
        Some(i) => (&name[..i], Some(&name[i + 1..])),
    }
}

/// A safe, lowercase extension from a file name, if it has a usable one:
/// 1 to [`MAX_EXT_LEN`] ASCII letters or digits.
pub fn extension_of(name: &str) -> Option<String> {
    let (_, ext) = split_name(name);
    let ext = ext?;
    ((1..=MAX_EXT_LEN).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| ext.to_ascii_lowercase())
}

/// A slug from a file name's stem: lowercase ASCII letters and digits with
/// single `-` between words, at most [`MAX_SLUG_LEN`] characters. `None`
/// when nothing usable is left.
pub fn slug_of(name: &str) -> Option<String> {
    let (stem, _) = split_name(name);
    let mut slug = String::new();
    let mut pending_dash = false;
    for c in stem.chars() {
        if c.is_ascii_alphanumeric() {
            let dash = pending_dash && !slug.is_empty();
            if slug.len() + usize::from(dash) + 1 > MAX_SLUG_LEN {
                break;
            }
            if dash {
                slug.push('-');
            }
            pending_dash = false;
            slug.push(c.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    let slug = slug.trim_end_matches('-');
    (!slug.is_empty()).then(|| slug.into())
}

/// The stored file name for a capture. `attempt` 1 has no counter; later
/// attempts add `-<attempt>`.
pub fn raw_file_name(
    unix_secs: u64,
    device_id: &str,
    slug: Option<&str>,
    ext: &str,
    attempt: u32,
) -> String {
    let mut name = format!("{}-{device_id}", compact_utc(unix_secs));
    if let Some(slug) = slug {
        name.push('-');
        name.push_str(slug);
    }
    if attempt > 1 {
        name.push_str(&format!("-{attempt}"));
    }
    name.push('.');
    name.push_str(ext);
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_time() {
        assert_eq!(compact_utc(1_796_065_200), "20261130T190000Z");
    }

    #[test]
    fn extensions() {
        assert_eq!(extension_of("Scan 12.PDF").as_deref(), Some("pdf"));
        assert_eq!(extension_of("archive.tar.gz").as_deref(), Some("gz"));
        assert_eq!(extension_of(".bashrc"), None);
        assert_eq!(extension_of("noext"), None);
        assert_eq!(extension_of("weird.e x"), None);
        assert_eq!(extension_of("long.abcdefghijk"), None);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug_of("Scan 12.pdf").as_deref(), Some("scan-12"));
        assert_eq!(slug_of("  Café — Notes!!.md").as_deref(), Some("caf-notes"));
        assert_eq!(slug_of("日本語.txt"), None);
        assert_eq!(slug_of(".bashrc").as_deref(), Some("bashrc"));
        let long = slug_of(&"a b ".repeat(40)).unwrap();
        assert!(long.len() <= MAX_SLUG_LEN && !long.ends_with('-'));
    }

    #[test]
    fn names() {
        assert_eq!(
            raw_file_name(1_796_065_200, "k7f3ab", Some("scan-12"), "pdf", 1),
            "20261130T190000Z-k7f3ab-scan-12.pdf"
        );
        assert_eq!(
            raw_file_name(1_796_065_200, "k7f3ab", None, "md", 3),
            "20261130T190000Z-k7f3ab-3.md"
        );
    }
}
