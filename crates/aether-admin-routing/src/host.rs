//! The capabilities this family needs from the process it runs in.
//!
//! `H` is deliberately a generic: the only implementor is the gateway's
//! `AppState`, and that impl lives in
//! `apps/aether-gateway/src/handlers/admin/routing/host.rs` because only the
//! binary knows what a process is.
//!
//! # The rule, applied
//!
//! "Anything a handler can reach through [`AdminHostCore::data`] or
//! [`AdminHostCore::runtime`] does not go on this trait." The 762 lines of
//! `handlers/admin/routing` touched 13 distinct `state.*` methods — 23 calls —
//! and the rule sends twelve of the 13 to `state.data()`:
//!
//! | moved to `data()` | calls | app body |
//! | --- | --- | --- |
//! | `has_routing_group_data_reader` | 1 | `self.data.has_routing_group_reader()` |
//! | `has_routing_group_data_writer` | 7 | `self.data.has_routing_group_writer()` |
//! | `list_routing_groups` | 1 | one-line forward |
//! | `find_routing_group` | 3 | one-line forward |
//! | `list_routing_group_bindings` | 1 | one-line forward |
//! | `list_routing_group_versions` | 2 | one-line forward |
//! | `create_routing_group` | 1 | write + `invalidate_provider_routing_caches()` |
//! | `delete_routing_group` | 1 | write + `invalidate_provider_routing_caches()` |
//! | `create_routing_group_binding` | 1 | write + `invalidate_provider_routing_caches()` |
//! | `update_routing_group_binding` | 1 | write + `invalidate_provider_routing_caches()` |
//! | `delete_routing_group_binding` | 1 | write + `invalidate_provider_routing_caches()` |
//! | `create_routing_group_version` | 1 | one-line forward (no invalidation) |
//!
//! The five writes are `data() plus an explicit
//! [`RoutingHost::invalidate_provider_routing_caches`]`, which is the split
//! `aether-admin-users` made for `invalidate_auth_context_cache`: the
//! invalidation is the port, the write is not.
//!
//! One method did not fit that split and stays whole:
//! [`RoutingHost::update_routing_group`] — its app body also classifies a
//! data-layer `InvalidInput("routing_group_version_conflict")` as a `409`, and
//! re-deriving that classification in this crate would put the status policy in
//! two places. It is the same call `aether-admin-observability` made for
//! `query_usage_analytics` and `aether-admin-provider` for
//! `create_provider_catalog_provider_in_routing_group`.
//!
//! [`RoutingHost::attach_admin_audit_response`] is the third method for the
//! usual reason: the app's `AdminAuditEvent` never leaves the binary.

use std::future::Future;

use aether_admin_api::AdminHostCore;
use aether_contracts::ContractError;
use aether_data_contracts::repository::routing_profiles::{
    StoredRoutingGroup, UpdateRoutingGroupRecord,
};
use axum::body::Body;
use axum::response::Response;

/// What `routing` cannot get from `AdminHostCore::data()` or
/// `AdminHostCore::runtime()`.
pub trait RoutingHost: AdminHostCore {
    /// Write one routing-group patch, drop the routing caches, and classify a
    /// version conflict as the app always did.
    ///
    /// Not `data().update_routing_group()`: the app's body is the write, then
    /// `invalidate_provider_routing_caches()` when the row changed, and it maps
    /// a data-layer `InvalidInput("routing_group_version_conflict")` to a `409`
    /// with a user-facing message — `data()` would flatten that to a `500` and
    /// skip the invalidation. Two call sites: the `PATCH` route, and `publish`,
    /// which bumps the version through the same expected-version compare, so
    /// both have to answer a conflict identically.
    fn update_routing_group<'a>(
        &'a self,
        id: &'a str,
        patch: UpdateRoutingGroupRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroup>, ContractError>> + Send + 'a;

    /// Drop every process-local cache a routing-group or binding write makes
    /// stale.
    ///
    /// Not `data()`: `GatewayDataState` owns three of the ten caches this
    /// clears (`clear_minimal_candidate_selection_cache`,
    /// `clear_routing_group_cache`, `clear_provider_catalog_cache`); the other
    /// seven — the routing-group selection cache, the two candidate page
    /// caches, the transport snapshots, the endpoint response-header rules, the
    /// auth request-cost bound and the scheduler-affinity cache — live on
    /// `AppState`. Five call sites, each immediately after its write.
    fn invalidate_provider_routing_caches(&self);

    /// Attach this process's audit event to a response.
    ///
    /// The event type never leaves the binary, so the operation has to; same
    /// shape as every other family's `attach_admin_audit_response`. Seven call
    /// sites: group create/update/delete/publish and binding
    /// create/update/delete.
    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body>;
}
