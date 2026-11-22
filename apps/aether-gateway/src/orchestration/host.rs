//! `AppState` is the orchestration host.
//!
//! This is the only place in the binary that says so. Every method delegates to an existing
//! inherent `AppState` method and narrows the error to [`ContractError`] once, with
//! [`GatewayError::into_contract_error`], which preserves `Client { status, message }` so a
//! client-visible detail never becomes a 500.
//!
//! Calls use `AppState::x(self, …)` rather than `self.x(…)`, so a future inherent method
//! cannot be mistaken for the trait's.
//!
//! `data()`/`runtime()` are fields, not delegations, because `AppState` has no inherent
//! accessors for them; `aether_admin_api::AdminDataAccess` is the same `data()` lane for the
//! public and backup families, and `AdminHostCore` names the admin routes' data-layer
//! operations one method at a time. `cfg(test)` behaviour stays in the inherent methods and
//! may not cross into `aether-gateway-orchestration`.

use std::future::Future;
use std::time::Duration;

use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveStateUpdate, ProviderCatalogKeyHealthStateUpdate,
    ProviderCatalogKeyRuntimeMetadataUpdate, StoredProviderCatalogKey,
    StoredProviderCatalogProvider,
};
use aether_gateway_data::GatewayDataState;
use aether_gateway_orchestration::host::OrchestrationHost;
use aether_provider_transport::GatewayProviderTransportSnapshot;
use aether_runtime_state::RuntimeState;
use aether_scheduler_core::SchedulerAffinityTarget;

use crate::{AppState, GatewayError};

impl OrchestrationHost for AppState {
    // --- the two handles ------------------------------------------------

    fn data(&self) -> &GatewayDataState {
        self.data.as_ref()
    }

    fn runtime(&self) -> &RuntimeState {
        self.runtime_state.as_ref()
    }

    // --- 1. transport snapshot ------------------------------------------

    fn read_provider_transport_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_transport_snapshot(self, provider_id, endpoint_id, key_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- 2. credential fences -------------------------------------------

    fn capture_provider_transport_auth_config_fence<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a {
        async move {
            AppState::capture_provider_transport_auth_config_fence(self, transport)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn mark_provider_transport_oauth_invalid_fenced<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
        invalid_reason: &'a str,
        request_started_at_unix_ms: Option<u64>,
        request_order_id: Option<&'a str>,
        observed_credential_generation: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::mark_provider_transport_oauth_invalid_fenced(
                self,
                transport,
                invalid_reason,
                request_started_at_unix_ms,
                request_order_id,
                observed_credential_generation,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn mark_provider_transport_oauth_success_fenced<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
        request_started_at_unix_ms: Option<u64>,
        request_order_id: Option<&'a str>,
        observed_credential_generation: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::mark_provider_transport_oauth_success_fenced(
                self,
                transport,
                request_started_at_unix_ms,
                request_order_id,
                observed_credential_generation,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    // --- 3. catalog reads that open credentials -------------------------

    fn read_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_catalog_keys_by_ids(self, key_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn read_provider_catalog_providers_by_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_catalog_providers_by_ids(self, provider_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- 4. writes that invalidate host caches --------------------------

    fn compare_and_update_provider_catalog_key_adaptive_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyAdaptiveStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::compare_and_update_provider_catalog_key_adaptive_state(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn compare_and_update_provider_catalog_key_health_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyHealthStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::compare_and_update_provider_catalog_key_health_state(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_key_runtime_metadata<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyRuntimeMetadataUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::update_provider_catalog_key_runtime_metadata(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- the host-local scheduler-affinity cache ------------------------

    fn read_scheduler_affinity_target(
        &self,
        cache_key: &str,
        ttl: Duration,
    ) -> Option<SchedulerAffinityTarget> {
        AppState::read_scheduler_affinity_target(self, cache_key, ttl)
    }

    fn remember_scheduler_affinity_target_for_epoch(
        &self,
        cache_key: &str,
        target: SchedulerAffinityTarget,
        ttl: Duration,
        expected_epoch: Option<u64>,
    ) -> bool {
        AppState::remember_scheduler_affinity_target_for_epoch(
            self,
            cache_key,
            target,
            ttl,
            expected_epoch,
        )
    }

    fn remove_scheduler_affinity_cache_entry(&self, cache_key: &str) -> bool {
        AppState::remove_scheduler_affinity_cache_entry(self, cache_key)
    }
}
