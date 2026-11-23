//! The capabilities this family needs from the process it runs in.
//!
//! The only implementor is the gateway's `AppState`, inside the binary. The rule: anything
//! reachable through `AdminHostCore` or `runtime` does not go here, so the `has_*` flags,
//! the lists, the finds and the plain creates are the trait's named forwards. The five writes add an
//! explicit [`RoutingHost::invalidate_provider_routing_caches`], the same split
//! `aether-domain-users` made for `invalidate_auth_context_cache`.
//! One method stays whole: [`RoutingHost::update_routing_group`] also classifies a data-layer
//! `InvalidInput("routing_group_version_conflict")` as a `409`, and re-deriving that would put
//! the status policy in two places. [`RoutingHost::attach_admin_audit_response`] stays because
//! the app's `AdminAuditEvent` never leaves the binary.

use std::future::Future;

use aether_admin_api::AdminHostCore;
use aether_contracts::ContractError;
use aether_data_contracts::repository::routing_profiles::{
    StoredRoutingGroup, UpdateRoutingGroupRecord,
};

/// What `routing` cannot get from `AdminHostCore` or
/// `AdminHostCore::runtime()`.
pub trait RoutingHost: AdminHostCore {
    /// Write one routing-group patch, drop the routing caches, and classify a version
    /// conflict as the app always did. Not a plain `update_routing_group(..)` forward: that would
    /// flatten `InvalidInput("routing_group_version_conflict")` to a `500` and skip the
    /// invalidation. The `PATCH` route and `publish` both go through it.
    fn update_routing_group<'a>(
        &'a self,
        id: &'a str,
        patch: UpdateRoutingGroupRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroup>, ContractError>> + Send + 'a;

    /// Drop every process-local cache a routing-group or binding write makes stale.
    /// Not a data-layer forward: `GatewayDataState` owns three of the ten this clears; the other
    /// seven (routing-group selection, candidate pages, transport snapshots,
    /// response-header rules, request-cost bound, scheduler affinity) live on `AppState`.
    fn invalidate_provider_routing_caches(&self);
}
