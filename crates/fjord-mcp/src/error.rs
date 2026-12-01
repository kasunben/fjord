//! Fixed tool error codes (`SPEC.md` §13.3).
//!
//! A failed tool call is a tool result with `isError: true` and structured
//! content `{"error": {"code": "...", "message": "..."}}`, so clients can act
//! on the code. "Not allowed" is reported as `not_found` (§8.3).

use std::fmt;

use rmcp::model::CallToolResult;
use serde_json::json;

/// A stable error code clients can rely on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    /// The thing does not exist, or the client may not see it.
    NotFound,
    /// The thing changed since it was read.
    Conflict,
    /// The request or result is over a size limit.
    TooLarge,
    /// Too many requests; try again later.
    RateLimited,
    /// An argument is missing or malformed.
    InvalidArgument,
    /// Something went wrong on the server.
    Internal,
}

impl ErrorCode {
    /// The code as sent to clients.
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::NotFound => "not_found",
            ErrorCode::Conflict => "conflict",
            ErrorCode::TooLarge => "too_large",
            ErrorCode::RateLimited => "rate_limited",
            ErrorCode::InvalidArgument => "invalid_argument",
            ErrorCode::Internal => "internal",
        }
    }
}

/// A tool failure with a code and a plain-language message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    /// The code.
    pub code: ErrorCode,
    /// What went wrong, for people.
    pub message: String,
}

impl ToolError {
    /// A new error.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// An `internal` error.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    /// The generic answer for something missing or not allowed; it never
    /// says which (`SPEC.md` §8.3).
    pub fn not_found(what: &str) -> Self {
        Self::new(ErrorCode::NotFound, format!("{what} not found"))
    }

    /// The tool result sent to the client.
    pub fn into_result(self) -> CallToolResult {
        CallToolResult::structured_error(json!({
            "error": { "code": self.code.as_str(), "message": self.message }
        }))
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for ToolError {}

impl From<fjord_git::Error> for ToolError {
    fn from(e: fjord_git::Error) -> Self {
        match e {
            fjord_git::Error::Lock(lock) => lock.into(),
            other => Self::internal(other.to_string()),
        }
    }
}

impl From<fjord_git::LockError> for ToolError {
    fn from(e: fjord_git::LockError) -> Self {
        match e {
            // Another writer has the vault: worth trying again.
            fjord_git::LockError::Held { .. } => Self::new(ErrorCode::Conflict, e.to_string()),
            fjord_git::LockError::Io(_) => Self::internal(e.to_string()),
        }
    }
}

impl From<fjord_git::VaultError> for ToolError {
    fn from(e: fjord_git::VaultError) -> Self {
        Self::internal(e.to_string())
    }
}

impl From<fjord_git::GitError> for ToolError {
    fn from(e: fjord_git::GitError) -> Self {
        Self::new(git_code(&e), e.to_string())
    }
}

fn git_code(e: &fjord_git::GitError) -> ErrorCode {
    match e {
        // Another writer has Git's index: worth trying again.
        fjord_git::GitError::Busy { .. } => ErrorCode::Conflict,
        _ => ErrorCode::Internal,
    }
}

impl From<fjord_index::IndexError> for ToolError {
    fn from(e: fjord_index::IndexError) -> Self {
        Self::internal(e.to_string())
    }
}

impl From<fjord_git::capture::CaptureError> for ToolError {
    fn from(e: fjord_git::capture::CaptureError) -> Self {
        use fjord_git::capture::CaptureError as E;
        let code = match e {
            E::Lock(lock) => return lock.into(),
            E::Invalid(_) | E::Excluded(_) => ErrorCode::InvalidArgument,
            E::TooLarge { .. } => ErrorCode::TooLarge,
            E::Commit(ref git) => git_code(git),
            E::Vault(_) | E::Io { .. } => ErrorCode::Internal,
        };
        Self::new(code, e.to_string())
    }
}

impl From<fjord_git::wiki::WriteError> for ToolError {
    fn from(e: fjord_git::wiki::WriteError) -> Self {
        use fjord_git::wiki::WriteError as E;
        let code = match e {
            E::Lock(lock) => return lock.into(),
            E::Invalid(_) => ErrorCode::InvalidArgument,
            E::Conflict(_) => ErrorCode::Conflict,
            E::TooLarge => ErrorCode::TooLarge,
            E::Git(ref git) => git_code(git),
            E::Vault(_) | E::Io { .. } => ErrorCode::Internal,
        };
        Self::new(code, e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_results_carry_the_code() {
        let result = ToolError::new(ErrorCode::InvalidArgument, "bad cursor").into_result();
        assert_eq!(result.is_error, Some(true));
        let value = result.structured_content.unwrap();
        assert_eq!(value["error"]["code"], "invalid_argument");
        assert_eq!(value["error"]["message"], "bad cursor");
        assert_eq!(ToolError::not_found("page").message, "page not found");
    }
}
