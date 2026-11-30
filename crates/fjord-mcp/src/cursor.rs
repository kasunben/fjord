//! Opaque pagination cursors (`SPEC.md` §13.3).
//!
//! Every list-returning tool takes an optional `cursor` and `limit` and
//! returns `next_cursor` when more items remain. Clients must treat cursors
//! as opaque.

use serde::Serialize;

use crate::error::{ErrorCode, ToolError};

/// Items per page when the client does not say.
pub const DEFAULT_LIMIT: usize = 20;

/// The most items one page may hold.
pub const MAX_LIMIT: usize = 100;

const PREFIX: &str = "c1.";

/// Encode a position as a cursor.
pub fn encode(offset: usize) -> String {
    format!("{PREFIX}{offset}")
}

/// Decode a cursor; `None` means the first page.
pub fn decode(cursor: Option<&str>) -> Result<usize, ToolError> {
    let Some(cursor) = cursor else {
        return Ok(0);
    };
    cursor
        .strip_prefix(PREFIX)
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| {
            ToolError::new(
                ErrorCode::InvalidArgument,
                "the cursor is not valid; start again without one",
            )
        })
}

/// The page size to use: the client's `limit`, defaulted and capped.
pub fn limit(requested: Option<usize>) -> Result<usize, ToolError> {
    match requested {
        None => Ok(DEFAULT_LIMIT),
        Some(0) => Err(ToolError::new(
            ErrorCode::InvalidArgument,
            "limit must be at least 1",
        )),
        Some(n) => Ok(n.min(MAX_LIMIT)),
    }
}

/// One page of results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Page<T> {
    /// The items on this page.
    pub items: Vec<T>,
    /// Pass this as `cursor` to get the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// Cut one page out of `items`.
pub fn paginate<T>(
    items: Vec<T>,
    cursor: Option<&str>,
    limit: usize,
) -> Result<Page<T>, ToolError> {
    let start = decode(cursor)?;
    let total = items.len();
    let page: Vec<T> = items.into_iter().skip(start).take(limit).collect();
    let end = start + page.len();
    Ok(Page {
        items: page,
        next_cursor: (end < total).then(|| encode(end)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_through_everything_once() {
        let items: Vec<u32> = (0..45).collect();
        let mut seen = Vec::new();
        let mut cursor = None;
        loop {
            let page = paginate(items.clone(), cursor.as_deref(), 20).unwrap();
            seen.extend(page.items);
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(seen, items);
    }

    #[test]
    fn bad_cursors_and_limits_are_invalid_arguments() {
        for bad in ["", "c1.", "c1.x", "42", "c2.1"] {
            assert_eq!(
                decode(Some(bad)).unwrap_err().code,
                ErrorCode::InvalidArgument,
                "{bad}"
            );
        }
        assert_eq!(limit(Some(0)).unwrap_err().code, ErrorCode::InvalidArgument);
        assert_eq!(limit(None).unwrap(), DEFAULT_LIMIT);
        assert_eq!(limit(Some(1000)).unwrap(), MAX_LIMIT);
    }

    #[test]
    fn last_page_has_no_cursor() {
        let page = paginate(vec![1, 2], None, 20).unwrap();
        assert_eq!(page.next_cursor, None);
        let page = paginate(vec![1, 2, 3], Some(&encode(2)), 20).unwrap();
        assert_eq!(page.items, [3]);
    }
}
