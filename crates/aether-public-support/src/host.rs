//! The capabilities this family needs from the process it runs in.
//!
//! `H` is a generic: the only implementor is the gateway's `AppState`, whose impl
//! lives in the app. Anything reachable through `AdminDataAccess` (`state.data()`),
//! `runtime`, `PublicAuthHost` or `ProviderHost` stays off this trait: the announcement
//! reads and writes are `state.data()` calls narrowed with `data_layer_error`, and the
//! catalogue reads, the OAuth resolve and the auth error body come from supertraits.
//!
//! Two methods remain. [`SupportHost::list_user_audit_logs`] renders each row through
//! the app's six-key projection and converts the page total, so copying it would be a
//! second answer to "what does an audit row look like on the wire".
//! [`SupportHost::frontdoor_user_rpm`] hands over the process's limiter.

use std::future::Future;

use aether_domain_provider::ProviderHost;
use aether_contracts::ContractError;
use aether_public_auth::PublicAuthHost;
use chrono::{DateTime, Utc};

use crate::frontdoor_user_rpm::FrontdoorUserRpmStatus;

/// What a public support handler may ask of the process it runs in.
/// [`PublicAuthHost`] and [`ProviderHost`] are supertraits, so `H: SupportHost` also
/// gives `state.data()`, the bearer-token guard, the auth error body, the OAuth resolve
/// and the envelope-opening catalogue reads. Errors are [`ContractError`].
pub trait SupportHost: PublicAuthHost + ProviderHost {
    // ---------------------------------------------------------------------
    // 1. The monitoring projection
    // ---------------------------------------------------------------------

    /// One user's audit log, rendered as the `my-audit-logs` payload's rows.
    /// The `Option<&str>` is the `event_type` filter, the two `usize` are `limit` and
    /// `offset`, and `days` arrives as `cutoff_time`. The answer is `(rows, total)`.
    fn list_user_audit_logs<'a>(
        &'a self,
        user_id: &'a str,
        cutoff_time: DateTime<Utc>,
        event_type: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<serde_json::Value>, usize), ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. The process's front-door limiter
    // ---------------------------------------------------------------------

    /// The limiter the front door consumes from, as this view reads it.
    /// A handle, not a snapshot: the view needs one bucket read per API key plus the
    /// system default, and all of them are the instance's own state.
    fn frontdoor_user_rpm(&self) -> Box<dyn FrontdoorUserRpmStatus + '_>;
}
