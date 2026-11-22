//! `impl RoutingHost for AppState`: the single place that says this process is the
//! routing-profile host.
//!
//! `update_routing_group` is the write, the routing-cache invalidation and the
//! `409` version-conflict classification. [`GatewayError::into_contract_error`] is
//! the only conversion that keeps `Client { status }`, so the `409` survives the
//! boundary. `invalidate_provider_routing_caches` is [`AppState`]'s ten-cache clear,
//! the step the crate's plain data-layer writes cannot express.
//! `attach_admin_audit_response` exists because the audit event type never leaves the
//! binary: the crate names the operation, the app inserts its own `AdminAuditEvent`.
//!
//! The other `state.*` methods this family calls are `AdminHostCore` forwards; see
//! `aether_admin_routing::host`.

use std::future::Future;

use aether_admin_routing::RoutingHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::routing_profiles::{
    StoredRoutingGroup, UpdateRoutingGroupRecord,
};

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
}
