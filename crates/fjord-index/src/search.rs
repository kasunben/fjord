//! Keyword search over the FTS5 table (`SPEC.md` §9.3) and filtered
//! listing.

use fjord_core::zone::Zone;
use rusqlite::{params_from_iter, types::Value};

use crate::{DOC_COLUMNS, Document, Index, IndexError, row_to_document, zone_from};

/// Column weights for BM25: path (not searched), title, tags, body.
const WEIGHTS: &str = "0.0, 10.0, 5.0, 1.0";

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
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| format!("\"{}\"", w.replace('"', "\"\"")))
        .collect();
    let (last, rest) = words.split_last()?;
    let mut query = rest.join(" ");
    if !query.is_empty() {
        query.push(' ');
    }
    query.push_str(last);
    query.push('*');
    Some(query)
}

impl Index {
    /// Search document text, best matches first.
    pub fn search(&self, text: &str, options: &SearchOptions) -> Result<Vec<Hit>, IndexError> {
        let Some(query) = fts_query(text) else {
            return Ok(Vec::new());
        };
        let (conditions, filter_args) = options.filter.conditions();
        let sql = format!(
            "SELECT f.path, d.zone, COALESCE(d.title, f.path),
                    snippet(fts, -1, '[', ']', '…', 12), bm25(fts, {WEIGHTS}) AS rank
             FROM fts f JOIN documents d ON d.path = f.path
             WHERE fts MATCH ? AND d.searchable = 1{conditions}
             ORDER BY rank, f.path
             LIMIT ? OFFSET ?"
        );
        let mut args: Vec<Value> = vec![query.into()];
        args.extend(filter_args);
        args.push(sql_count(options.limit));
        args.push(sql_count(options.offset));

        let mut stmt = self.conn.prepare(&sql)?;
        let hits = stmt
            .query_map(params_from_iter(args), |row| {
                let zone: String = row.get(1)?;
                Ok(Hit {
                    path: row.get(0)?,
                    zone: zone_from(&zone),
                    title: row.get(2)?,
                    snippet: row.get(3)?,
                    score: -row.get::<_, f64>(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(hits)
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

fn sql_count(n: usize) -> Value {
    i64::try_from(n).unwrap_or(i64::MAX).into()
}

#[cfg(test)]
mod tests {
    use super::fts_query;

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
