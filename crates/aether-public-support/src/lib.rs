//! Public support surfaces: announcements, the user's audit log and rate-limit status,
//! and the model connection probe.
//!
//! Three blocks that share nothing but their front door: the announcement reads plus
//! the three admin mutations; `GET /api/monitoring/my-audit-logs` and
//! `GET /api/monitoring/rate-limit-status`; and `GET /v1/test-connection`, which POSTs
//! a one-message health check for one catalogue provider/endpoint/key.
//!
//! The host is a generic (`state: &H where H: SupportHost`) and errors are
//! [`aether_contracts::ContractError`], narrowed once at the app's host impl.
//! `validate_execution_upstream_url` stays in the app, which still has two call sites,
//! so [`test_connection::target`] copies its six checks.

#![recursion_limit = "256"]

pub mod announcements;
pub mod frontdoor_user_rpm;
pub mod host;
pub mod monitoring;
pub mod test_connection;

#[cfg(test)]
mod test_support;

pub use self::frontdoor_user_rpm::FrontdoorUserRpmStatus;
pub use self::host::SupportHost;
