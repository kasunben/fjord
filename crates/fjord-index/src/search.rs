//! Keyword search over the FTS5 table (`SPEC.md` §9.3) and filtered
//! listing.

use fjord_core::zone::Zone;
use rusqlite::{OptionalExtension, params, params_from_iter, types::Value};

use crate::{DOC_COLUMNS, Document, Index, IndexError, row_to_document, zone_from};

/// Column weights for BM25: path (not searched), title, tags, body.
const WEIGHTS: &str = "0.0, 10.0, 5.0, 1.0";

/// Longest body, in characters, that FTS5 makes an excerpt of whole. Its
/// `snippet` takes time that grows with the square of the matches in one
/// note: a second for 15,000 one-letter words. A body of this size holds at
/// most about 2,000 matches (a word and a space take two characters), so an
/// excerpt takes a few hundredths of a second at worst. A longer body is
/// cut into pieces of [`PIECE_BYTES`].
const SNIPPET_MAX_CHARS: i64 = 4 * 1024;

/// Size of the pieces a long body is cut into, in bytes.
const PIECE_BYTES: usize = 4 * 1024;

/// Most pieces of a long body tried for a match: about a megabyte. A piece
/// without a match costs little.
const MAX_PIECES: usize = 256;

/// Shown around a match: tokens before and after it.
const EXCERPT_TOKENS: i64 = 12;

/// FTS5 columns of the `fts` table.
const TITLE_COLUMN: i64 = 1;
const TAGS_COLUMN: i64 = 2;

/// Which documents to consider. Every condition that is set must hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// Zones to include; empty means all.
    pub zones: Vec<Zone>,
    /// Only files inside this vault-relative folder (no trailing `/`).
    pub folder: Option<String>,
    /// Only documents carrying all of these tags.
    pub tags: Vec<String>,
    /// Only pages of this type.
    pub note_type: Option<String>,
    /// Only documents dated at or after this Unix time. Undated documents
    /// never match a date condition.
    pub since: Option<i64>,
    /// Only documents dated at or before this Unix time.
    pub until: Option<i64>,
}

impl Filter {
    /// SQL conditions on the `documents` table aliased `d`, each starting
    /// with `AND`, and their arguments in order.
    fn conditions(&self) -> (String, Vec<Value>) {
        let mut sql = String::new();
        let mut args: Vec<Value> = Vec::new();
        if !self.zones.is_empty() {
            let marks = vec!["?"; self.zones.len()].join(", ");
            sql.push_str(&format!(" AND d.zone IN ({marks})"));
            args.extend(self.zones.iter().map(|z| z.as_str().to_string().into()));
        }
        if let Some(folder) = &self.folder {
            sql.push_str(" AND instr(d.path, ?) = 1");
            args.push(format!("{folder}/").into());
        }
        for tag in &self.tags {
            sql.push_str(" AND EXISTS (SELECT 1 FROM json_each(d.tags) AS t WHERE t.value = ?)");
            args.push(tag.clone().into());
        }
        if let Some(note_type) = &self.note_type {
            sql.push_str(" AND d.note_type = ?");
            args.push(note_type.clone().into());
        }
        if let Some(since) = self.since {
            sql.push_str(" AND d.date_unix >= ?");
            args.push(since.into());
        }
        if let Some(until) = self.until {
            sql.push_str(" AND d.date_unix <= ?");
            args.push(until.into());
        }
        (sql, args)
    }
}

/// Options for [`Index::search`].
#[derive(Debug, Clone)]
pub struct SearchOptions {
    /// Which documents to search.
    pub filter: Filter,
    /// Most hits to return.
    pub limit: usize,
    /// Hits to skip, for later pages.
    pub offset: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            filter: Filter::default(),
            limit: 20,
            offset: 0,
        }
    }
}

/// One search result.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// Vault-relative path.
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

/// Turn free text into a safe FTS5 query: every word must match, each word
/// is quoted so FTS5 syntax in it has no effect, and the last word also
/// matches as a prefix. `None` when there are no words.
pub fn fts_query(text: &str) -> Option<String> {
    joined(text, " ")
}

/// The words of [`fts_query`], of which any one may match. Used to excerpt a
/// long note whose words are in different places.
fn fts_any_query(text: &str) -> Option<String> {
    joined(text, " OR ")
}

fn joined(text: &str, glue: &str) -> Option<String> {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| format!("\"{}\"", w.replace('"', "\"\"")))
        .collect();
    let (last, rest) = words.split_last()?;
    let mut query = rest.join(glue);
    if !query.is_empty() {
        query.push_str(glue);
    }
    query.push_str(last);
    query.push('*');
    Some(query)
}

impl Index {
    /// Search document text, best matches first.
    pub fn search(&self, text: &str, options: &SearchOptions) -> Result<Vec<Hit>, IndexError> {
        let (Some(query), Some(any)) = (fts_query(text), fts_any_query(text)) else {
            return Ok(Vec::new());
        };
        // One snapshot for the ranking and every excerpt, so that a sync by
        // another process in between cannot mix two moments.
        let snapshot = self.conn.unchecked_transaction()?;
        let (conditions, filter_args) = options.filter.conditions();
        // Rank first. Excerpts cost more than ranking, so only this page's hits
        // get one.
        let sql = format!(
            "SELECT f.rowid, f.path, d.zone, COALESCE(d.title, f.path),
                    bm25(fts, {WEIGHTS}) AS rank
             FROM fts f JOIN documents d ON d.path = f.path
             WHERE fts MATCH ? AND d.searchable = 1{conditions}
             ORDER BY rank, f.path
             LIMIT ? OFFSET ?"
        );
        let mut args: Vec<Value> = vec![query.clone().into()];
        args.extend(filter_args);
        args.push(sql_count(options.limit));
        args.push(sql_count(options.offset));

        let mut stmt = self.conn.prepare(&sql)?;
        let ranked: Vec<(i64, Hit)> = stmt
            .query_map(params_from_iter(args), |row| {
                let zone: String = row.get(2)?;
                let hit = Hit {
                    path: row.get(1)?,
                    zone: zone_from(&zone),
                    title: row.get(3)?,
                    snippet: String::new(),
                    score: -row.get::<_, f64>(4)?,
                };
                Ok((row.get(0)?, hit))
            })?
            .collect::<Result<_, _>>()?;
        let hits = ranked
            .into_iter()
            .map(|(rowid, mut hit)| {
                hit.snippet = self.excerpt(&query, &any, rowid)?;
                Ok(hit)
            })
            .collect::<Result<_, IndexError>>()?;
        snapshot.commit()?;
        Ok(hits)
    }

    /// A short excerpt of one matching note, with matches in `[` `]`.
    fn excerpt(&self, query: &str, any: &str, rowid: i64) -> Result<String, IndexError> {
        // FTS5's own choice of excerpt, unless the body is too long for it.
        let whole: Option<(i64, Option<String>)> = self
            .conn
            .query_row(
                "SELECT length(body),
                        CASE WHEN length(body) <= ?1
                             THEN snippet(fts, -1, '[', ']', '…', ?2) END
                 FROM fts WHERE fts MATCH ?3 AND rowid = ?4",
                params![SNIPPET_MAX_CHARS, EXCERPT_TOKENS, query, rowid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match whole {
            None => Ok(String::new()),
            Some((_, Some(snippet))) => Ok(snippet),
            Some((_, None)) => self.long_excerpt(query, any, rowid),
        }
    }

    /// An excerpt of a note whose body is too long for `snippet`: from its
    /// title or tags if they match, and otherwise from the first piece of
    /// its body that matches every word, or failing that the first that
    /// matches any word. When no piece does within [`MAX_PIECES`], the start
    /// of the body, without marks.
    fn long_excerpt(&self, query: &str, any: &str, rowid: i64) -> Result<String, IndexError> {
        // Marks that cannot be mistaken for text, to tell a match from the
        // start of a column that FTS5 returns when nothing matches.
        const OPEN: char = '\u{2}';
        const CLOSE: char = '\u{3}';
        let marked = |text: String| text.replace(OPEN, "[").replace(CLOSE, "]");

        for column in [TITLE_COLUMN, TAGS_COLUMN] {
            let found: Option<String> = self
                .conn
                .query_row(
                    "SELECT snippet(fts, ?1, ?2, ?3, '…', ?4)
                     FROM fts WHERE fts MATCH ?5 AND rowid = ?6",
                    params![
                        column,
                        OPEN.to_string(),
                        CLOSE.to_string(),
                        EXCERPT_TOKENS,
                        query,
                        rowid
                    ],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(text) = found.filter(|t| t.contains(OPEN)) {
                return Ok(marked(text));
            }
        }

        let body: Option<String> = self
            .conn
            .query_row(
                "SELECT body FROM fts WHERE fts MATCH ?1 AND rowid = ?2",
                params![query, rowid],
                |row| row.get(0),
            )
            .optional()?;
        let Some(body) = body else {
            return Ok(String::new());
        };
        // Pieces go through a small table of their own, with the same
        // tokenizer, so that FTS5 still decides what matches. It stays in
        // memory, like every temporary table here.
        self.conn.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS temp.excerpt
               USING fts5(text, tokenize = 'unicode61 remove_diacritics 2')",
        )?;
        let piece_excerpt = |words: &str| -> Result<Option<String>, IndexError> {
            Ok(self
                .conn
                .query_row(
                    "SELECT snippet(excerpt, 0, ?1, ?2, '…', ?3)
                     FROM excerpt WHERE excerpt MATCH ?4",
                    params![OPEN.to_string(), CLOSE.to_string(), EXCERPT_TOKENS, words],
                    |row| row.get(0),
                )
                .optional()?)
        };
        // The first piece with some of the words, kept in case no piece has
        // them all.
        let mut partial = None;
        let mut found = None;
        for piece in pieces(&body, PIECE_BYTES).take(MAX_PIECES) {
            self.conn.execute("DELETE FROM temp.excerpt", [])?;
            self.conn.execute(
                "INSERT INTO temp.excerpt (text) VALUES (?1)",
                params![piece],
            )?;
            found = piece_excerpt(query)?;
            if found.is_some() {
                break;
            }
            if partial.is_none() && any != query {
                partial = piece_excerpt(any)?;
            }
        }
        self.conn.execute("DELETE FROM temp.excerpt", [])?;
        if let Some(text) = found.or(partial) {
            return Ok(marked(text));
        }
        let start: String = body.chars().take(120).collect();
        Ok(format!("{start}…"))
    }

    /// The documents matching `filter`, ordered by path, skipping `offset`
    /// and returning at most `limit`.
    pub fn list(
        &self,
        filter: &Filter,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Document>, IndexError> {
        let (conditions, mut args) = filter.conditions();
        let sql = format!(
            "SELECT {DOC_COLUMNS} FROM documents d WHERE 1 = 1{conditions}
             ORDER BY d.path LIMIT ? OFFSET ?"
        );
        args.push(sql_count(limit));
        args.push(sql_count(offset));
        let mut stmt = self.conn.prepare(&sql)?;
        let documents = stmt
            .query_map(params_from_iter(args), row_to_document)?
            .collect::<Result<_, _>>()?;
        Ok(documents)
    }
}

/// `text` in pieces of about `size` bytes, cut after whitespace where there
/// is any, never inside a character.
fn pieces(text: &str, size: usize) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut end = rest.len().min(size);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        if end < rest.len()
            && let Some(at) = rest[..end].rfind(char::is_whitespace)
            && let Some(space) = rest[at..].chars().next()
        {
            end = at + space.len_utf8();
        }
        let (piece, tail) = rest.split_at(end);
        rest = tail;
        Some(piece)
    })
}

fn sql_count(n: usize) -> Value {
    i64::try_from(n).unwrap_or(i64::MAX).into()
}

#[cfg(test)]
mod tests {
    use super::{fts_query, pieces};

    #[test]
    fn long_text_is_cut_after_whitespace_and_never_inside_a_character() {
        let text = "alpha beta gamma delta";
        let cut: Vec<&str> = pieces(text, 8).collect();
        assert_eq!(cut, ["alpha ", "beta ", "gamma ", "delta"]);
        assert_eq!(cut.concat(), text);

        let squeezed = "é".repeat(10);
        let cut: Vec<&str> = pieces(&squeezed, 5).collect();
        assert_eq!(cut.concat(), squeezed);
        assert!(cut.iter().all(|p| p.len() <= 5 && !p.is_empty()), "{cut:?}");
        assert_eq!(pieces("", 8).count(), 0);
    }

    #[test]
    fn queries_are_quoted() {
        assert_eq!(fts_query("  "), None);
        assert_eq!(fts_query("rust"), Some("\"rust\"*".into()));
        assert_eq!(fts_query("rust own"), Some("\"rust\" \"own\"*".into()));
        assert_eq!(
            fts_query("a\"b OR NEAR(x)"),
            Some("\"a\"\"b\" \"OR\" \"NEAR(x)\"*".into())
        );
    }
}
