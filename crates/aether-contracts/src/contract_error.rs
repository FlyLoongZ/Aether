//! Error contract shared by crates extracted from the gateway.
//!
//! An extracted crate cannot return `GatewayError`: the app depends on the
//! crate, so the crate must not name an app type, and one error enum per
//! crate would force every caller to keep its own mapping.
//!
//! `ContractError` carries only the outcomes that cross a crate boundary:
//! "reject this request with a status and a message" and "the gateway broke".
//! Richer outcomes (plan quotas, admin last-active guards, upstream retry hints)
//! stay in the app and are composed there. The app keeps `GatewayError` and
//! converts once per boundary with `impl From<ContractError> for GatewayError`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The part of a gateway error that is meaningful outside the gateway.
///
/// Adding a variant means another outcome now crosses a crate boundary; extend
/// the app-side `From` impl in the same change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ContractError {
    /// The caller's request was rejected. `status` is the HTTP status the
    /// gateway would send. Use `bad_request()` to build it.
    Client { status: u16, message: String },
    /// The gateway failed to handle a valid request.
    Internal(String),
}

impl ContractError {
    /// A `400 Bad Request` rejection with a fixed message.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::Client {
            status: 400,
            message: message.into(),
        }
    }

    /// The status the gateway would answer with, if this error reaches HTTP.
    pub fn status(&self) -> u16 {
        match self {
            Self::Client { status, .. } => *status,
            Self::Internal(_) => 500,
        }
    }

    /// The message that may be shown to a client.
    ///
    /// `Internal` carries an operator-facing message that must not leak, so it
    /// maps to a fixed string. The app's HTTP layer decides the final text.
    pub fn public_message(&self) -> &str {
        match self {
            Self::Client { message, .. } => message,
            Self::Internal(_) => "internal error",
        }
    }
}

impl fmt::Display for ContractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Client { message, .. } => f.write_str(message),
            Self::Internal(_) => f.write_str("internal error"),
        }
    }
}

impl std::error::Error for ContractError {}

#[cfg(test)]
mod tests {
    use super::ContractError;

    #[test]
    fn client_errors_keep_their_status_and_message() {
        let error = ContractError::bad_request("invalid routing mutation");
        assert_eq!(error.status(), 400);
        assert_eq!(error.public_message(), "invalid routing mutation");
        assert_eq!(error.to_string(), "invalid routing mutation");
    }

    #[test]
    fn internal_errors_do_not_leak_their_detail() {
        let error = ContractError::Internal("database password rejected".to_string());
        assert_eq!(error.status(), 500);
        assert_eq!(error.public_message(), "internal error");
        assert_eq!(error.to_string(), "internal error");
    }
}
