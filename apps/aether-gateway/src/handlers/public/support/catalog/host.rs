//! `impl CatalogHost for AppState`, the public catalogue host.
//!
//! The supertraits are answered elsewhere: `PublicWalletHost` in
//! `support/wallet/host.rs`, which brings `PublicAuthHost` → `UsersHost` →
//! `AdminDataAccess` and `BillingHost` with it, and `CodexCatalogRuntime` in
//! `state/integrations.rs`.
//!
//! `has_auth_user_data_reader` forwards to the inherent method, which is
//! `cfg(test)`-aware: its test build also counts the in-memory `auth_user_store`,
//! and that escape has to stay here because `cfg(test)` is invisible in the crate.
//! `spawn_codex_catalog_refresh` is the family's one `tokio::spawn`, and the future
//! must own the host, so the clone happens where `AppState` is nameable.

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
};
use aether_gateway_cache::DashboardResponseCache;
use aether_gateway_control::GatewayControlDecision;
use aether_model_fetch::{CodexCatalogTarget, NormalizedCodexClientVersion};
use aether_public_catalog::CatalogHost;
use axum::body::Body;
use axum::http::Response;

use crate::{AppState, GatewayError};

impl CatalogHost for AppState {
    /// `cfg(test)` is correct **here**: this crate is the one under test. The catalogue
    /// crate cannot do it itself — it is a dependency, always compiled without
    /// `cfg(test)` — which is why the deadline is injected rather than gated.
    fn models_route_timings(&self) -> aether_public_catalog::models::ModelsRouteTimings {
        #[cfg(any(test, feature = "testkit"))]
        if let Some(timings) = self.models_route_timings_override {
            return timings;
        }
        #[cfg(test)]
        {
            aether_public_catalog::models::ModelsRouteTimings::for_tests()
        }
        #[cfg(not(test))]
        {
            aether_public_catalog::models::ModelsRouteTimings::default()
        }
    }

    fn has_auth_user_data_reader(&self) -> bool {
        AppState::has_auth_user_data_reader(self)
    }

    fn dashboard_response_cache(&self) -> &DashboardResponseCache {
        self.dashboard_response_cache.as_ref()
    }

    fn spawn_codex_catalog_refresh(
        &self,
        target: CodexCatalogTarget,
        client_version: NormalizedCodexClientVersion,
    ) {
        let state = self.clone();
        tokio::spawn(async move {
            aether_model_fetch::refresh_codex_catalog_target(&state, &target, &client_version)
                .await;
        });
    }

    fn list_provider_catalog_endpoints_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_provider_catalog_endpoints_by_provider_ids(self, provider_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_provider_catalog_keys_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_provider_catalog_keys_by_provider_ids(self, provider_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn api_format_local_path(&self, api_format: &str) -> &'static str {
        crate::api::ai::public_api_format_local_path(api_format)
    }

    fn local_http_error_response(
        &self,
        trace_id: &str,
        control_decision: Option<&GatewayControlDecision>,
        status_code: http::StatusCode,
        message: &str,
    ) -> Option<Response<Body>> {
        crate::api::response::build_local_http_error_response(
            trace_id,
            control_decision,
            status_code,
            message,
        )
        .ok()
    }
}
