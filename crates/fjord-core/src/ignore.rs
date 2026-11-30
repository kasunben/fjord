//! `.fjordignore` rules: gitignore syntax (`SPEC.md` §6.7).
//!
//! Supported: comments (`#`), blank lines, negation (`!`), folder-only rules
//! (trailing `/`), anchoring (a `/` anywhere but the end), `*`, `?`,
//! `[a-z]`/`[!a-z]` classes, `**` (`**/x`, `x/**`, `a/**/b`) and `\` escapes.
//! Paths are vault-relative and `/`-separated.

use alloc::vec::Vec;

/// One parsed rule.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    pattern: Vec<char>,
    negated: bool,
    dir_only: bool,
    anchored: bool,
}

/// A parsed `.fjordignore`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IgnoreRules {
    rules: Vec<Rule>,
}

impl IgnoreRules {
    /// Parse rules from `.fjordignore` text. Lines that cannot match
    /// anything (e.g. a lone `!`) are skipped.
    pub fn parse(text: &str) -> Self {
        let rules = text.lines().filter_map(parse_rule).collect();
        Self { rules }
    }

    /// Whether `path` (vault-relative, `/`-separated) is ignored. A path
    /// inside an ignored folder is ignored too, as in Git.
    pub fn is_ignored(&self, path: &str, is_dir: bool) -> bool {
        let path = path.trim_matches('/');
        if path.is_empty() {
            return false;
        }
        // Any ignored parent folder ignores everything inside it.
        let mut end = 0;
        while let Some(offset) = path[end..].find('/') {
            let parent = &path[..end + offset];
            if self.matches(parent, true) {
                return true;
            }
            end += offset + 1;
        }
        self.matches(path, is_dir)
    }

    /// Last matching rule wins.
    fn matches(&self, path: &str, is_dir: bool) -> bool {
        let full: Vec<char> = path.chars().collect();
        let base: Vec<char> = path.rsplit('/').next().unwrap_or(path).chars().collect();
        let mut ignored = false;
        for rule in &self.rules {
            if rule.dir_only && !is_dir {
                continue;
            }
            let target = if rule.anchored { &full } else { &base };
            if glob(&rule.pattern, target) {
                ignored = !rule.negated;
            }
        }
        ignored
    }
}

fn parse_rule(line: &str) -> Option<Rule> {
    let line = line.trim_end_matches('\r');
    // Trailing spaces are ignored unless escaped.
    let line = if line.ends_with("\\ ") {
        line
    } else {
        line.trim_end_matches(' ')
    };
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (negated, line) = match line.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (
            false,
            line.strip_prefix('\\')
                .filter(|r| r.starts_with(['#', '!']))
                .unwrap_or(line),
        ),
    };
    let (dir_only, line) = match line.strip_suffix('/') {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    let anchored = line.contains('/');
    let line = line.strip_prefix('/').unwrap_or(line);
    if line.is_empty() {
        return None;
    }
    Some(Rule {
        pattern: line.chars().collect(),
        negated,
        dir_only,
        anchored,
    })
}

/// Match a glob against text. `*` and `?` never match `/`.
fn glob(p: &[char], t: &[char]) -> bool {
    match p.first() {
        None => t.is_empty(),
        Some('*') if p.get(1) == Some(&'*') => {
            let rest = &p[2..];
            match rest.first() {
                // `**` at the end matches everything.
                None => true,
                // `**/` matches zero or more whole folders.
                Some('/') => {
                    let after = &rest[1..];
                    if glob(after, t) {
                        return true;
                    }
                    t.iter()
                        .enumerate()
                        .any(|(i, c)| *c == '/' && glob(after, &t[i + 1..]))
                }
                // Otherwise `**` behaves like `*`.
                Some(_) => star(rest, t),
            }
        }
        Some('*') => star(&p[1..], t),
        Some('?') => matches!(t.first(), Some(c) if *c != '/') && glob(&p[1..], &t[1..]),
        Some('[') => match (t.first(), class(&p[1..])) {
            (Some(c), Some((set, len))) if *c != '/' && set.matches(*c) => {
                glob(&p[1 + len..], &t[1..])
            }
            (_, Some(_)) => false,
            // An unclosed `[` is a literal.
            (_, None) => t.first() == Some(&'[') && glob(&p[1..], &t[1..]),
        },
        Some('\\') if p.len() > 1 => t.first() == Some(&p[1]) && glob(&p[2..], &t[1..]),
        Some(c) => t.first() == Some(c) && glob(&p[1..], &t[1..]),
    }
}

/// `*`: zero or more characters other than `/`.
fn star(rest: &[char], t: &[char]) -> bool {
    for i in 0..=t.len() {
        if glob(rest, &t[i..]) {
            return true;
        }
        if t.get(i) == Some(&'/') {
            break;
        }
    }
    false
}

struct Class {
    negated: bool,
    ranges: Vec<(char, char)>,
}

impl Class {
    fn matches(&self, c: char) -> bool {
        self.ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&c)) != self.negated
    }
}

/// Parse a class body after `[`; returns it and the length through `]`.
fn class(p: &[char]) -> Option<(Class, usize)> {
    let mut i = 0;
    let negated = matches!(p.first(), Some('!' | '^'));
    if negated {
        i += 1;
    }
    let mut ranges = Vec::new();
    let mut first = true;
    while i < p.len() {
        let c = p[i];
        if c == ']' && !first {
            return Some((Class { negated, ranges }, i + 1));
        }
        first = false;
        if i + 2 < p.len() && p[i + 1] == '-' && p[i + 2] != ']' {
            ranges.push((c, p[i + 2]));
            i += 3;
        } else {
            ranges.push((c, c));
            i += 1;
        }
    }
    None
}

/// The default `.fjordignore` written by `fjord init`, re-exported for
/// callers that have no file yet.
pub fn default_rules() -> IgnoreRules {
    IgnoreRules::parse(crate::vault::FJORDIGNORE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str) -> IgnoreRules {
        IgnoreRules::parse(text)
    }

    #[test]
    fn basename_patterns_match_anywhere() {
        let r = rules("*.tmp\n.DS_Store\n");
        assert!(r.is_ignored("a.tmp", false));
        assert!(r.is_ignored("raw/cli/a.tmp", false));
        assert!(r.is_ignored("wiki/.DS_Store", false));
        assert!(!r.is_ignored("a.tmp.md", false));
        assert!(!r.is_ignored("raw/cli/note.md", false));
    }

    #[test]
    fn anchored_and_folder_patterns() {
        let r = rules("/build\nraw/scratch/\nlogs/\n");
        assert!(r.is_ignored("build", true));
        assert!(!r.is_ignored("wiki/build", true));
        assert!(r.is_ignored("raw/scratch", true));
        assert!(r.is_ignored("raw/scratch/a.md", false));
        assert!(r.is_ignored("wiki/logs/x.md", false));
        assert!(!r.is_ignored("logs", false), "folder-only rule on a file");
    }

    #[test]
    fn double_star() {
        let r = rules("raw/**/drafts\nout/**\n**/cache/*.bin\n");
        assert!(r.is_ignored("raw/drafts", true));
        assert!(r.is_ignored("raw/a/b/drafts", true));
        assert!(r.is_ignored("out/x.pdf", false));
        assert!(!r.is_ignored("out", true));
        assert!(r.is_ignored("cache/a.bin", false));
        assert!(r.is_ignored("x/y/cache/a.bin", false));
    }

    #[test]
    fn negation_last_rule_wins() {
        let r = rules("*.log\n!keep.log\n");
        assert!(r.is_ignored("a.log", false));
        assert!(!r.is_ignored("keep.log", false));
        // A file inside an ignored folder cannot be re-included.
        let r = rules("tmp/\n!tmp/keep.md\n");
        assert!(r.is_ignored("tmp/keep.md", false));
    }

    #[test]
    fn classes_question_marks_and_escapes() {
        let r = rules("file?.md\n[abc]*.txt\n[!0-9]x\n\\#hash\n\\!bang\n");
        assert!(r.is_ignored("file1.md", false));
        assert!(!r.is_ignored("file10.md", false));
        assert!(r.is_ignored("b-notes.txt", false));
        assert!(!r.is_ignored("d-notes.txt", false));
        assert!(r.is_ignored("ax", false));
        assert!(!r.is_ignored("1x", false));
        assert!(r.is_ignored("#hash", false));
        assert!(r.is_ignored("!bang", false));
    }

    #[test]
    fn comments_blanks_and_crlf() {
        let r = rules("# comment\r\n\r\n*.tmp\r\n");
        assert!(r.is_ignored("a.tmp", false));
        assert!(!r.is_ignored("# comment", false));
    }

    #[test]
    fn default_rules_skip_os_junk() {
        let r = default_rules();
        assert!(r.is_ignored(".DS_Store", false));
        assert!(r.is_ignored("x.tmp", false));
        assert!(r.is_ignored("notes.md~", false));
        assert!(!r.is_ignored("notes.md", false));
    }
}
