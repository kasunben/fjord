//! Keyword search over the FTS5 table (`SPEC.md` §9.3).

use fjord_core::zone::Zone;
use rusqlite::params_from_iter;

use crate::{Index, IndexError, zone_from};

/// Column weights for BM25: path (not searched), title, tags, body.
const WEIGHTS: &str = "0.0, 10.0, 5.0, 1.0";

/// Options for [`Index::search`].
#[derive(Debug, Clone)]
pub struct SearchOptions {
    /// Zones to search; empty means all.
    pub zones: Vec<Zone>,
    /// Most hits to return.
    pub limit: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            zones: Vec::new(),
            limit: 20,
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
        let zones: Vec<&str> = options.zones.iter().map(|z| z.as_str()).collect();
        let zone_filter = if zones.is_empty() {
            String::new()
        } else {
            let marks = vec!["?"; zones.len()].join(", ");
            format!("AND d.zone IN ({marks})")
        };
        let sql = format!(
            "SELECT f.path, d.zone, COALESCE(d.title, f.path),
                    snippet(fts, -1, '[', ']', '…', 12), bm25(fts, {WEIGHTS}) AS rank
             FROM fts f JOIN documents d ON d.path = f.path
             WHERE fts MATCH ? AND d.searchable = 1 {zone_filter}
             ORDER BY rank, f.path
             LIMIT ?"
        );
        let mut args: Vec<rusqlite::types::Value> = vec![query.into()];
        args.extend(zones.iter().map(|z| (*z).to_string().into()));
        args.push(i64::try_from(options.limit).unwrap_or(i64::MAX).into());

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
