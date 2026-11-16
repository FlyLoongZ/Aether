//! `impl RoutingHost for AppState`: the single place that says "this process is
//! the routing-profile host".
//!
//! Three delegations, each one line plus one `map_err`:
//!
//! * `update_routing_group` — [`AppState::update_routing_group`] is the write,
//!   the routing-cache invalidation and the `409` version-conflict
//!   classification. [`GatewayError::into_contract_error`] is the only
//!   conversion that keeps `Client { status }`, so the `409` survives the
//!   boundary and the app's `From<ContractError>` turns it back into the same
//!   `GatewayError` on the way out.
//! * `invalidate_provider_routing_caches` — [`AppState`]'s ten-cache clear; it
//!   is the step the crate's `state.data()` writes cannot express.
//! * `attach_admin_audit_response` — the audit event type never leaves the
//!   binary, so the crate names the operation and the app inserts its own
//!   `AdminAuditEvent`.
//!
//! The other twelve `state.*` methods this family used to call are reached
//! through `data()` now; see `aether_admin_routing::host` for the table.

use std::future::Future;

use aether_admin_routing::RoutingHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::routing_profiles::{
    StoredRoutingGroup, UpdateRoutingGroupRecord,
};
use axum::body::Body;
use axum::response::Response;

use crate::{AppState, GatewayError};

impl RoutingHost for AppState {
    fn update_routing_group<'a>(
        &'a self,
        id: &'a str,
        patch: UpdateRoutingGroupRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroup>, ContractError>> + Send + 'a {
        async move {
            AppState::update_routing_group(self, id, patch)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn invalidate_provider_routing_caches(&self) {
        AppState::invalidate_provider_routing_caches(self)
    }

    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body> {
        crate::handlers::shared::attach_admin_audit_response(
            response,
            event_name,
            action,
            target_type,
            target_id,
        )
    }
}
