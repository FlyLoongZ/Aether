//! The observability family: a thin shim over `aether-admin-observability`.
//!
//! Everything this module used to own — 9,462 lines of route dispatch, payload
//! shaping and cache introspection — now lives in
//! [`aether_admin_observability`]. What is left here is the only part that has
//! to know about this process:
//!
//! * the re-exports, so `crate::handlers::admin::observability::…` call sites
//!   did not move;
//! * `impl ObservabilityHost for AppState`, the single place that says "this
//!   process is the observability host";
//! * the family's integration tests, which construct `AppState` and drive it
//!   through the process's in-memory test stores.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::usage::{
    StoredUsageAnalytics, UsageAnalyticsQuery, UsageCounterHealthSnapshot,
};
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSummary};
use aether_gateway_cache::overview_total::OverviewTotalCache;
use aether_gateway_cache::scheduler_affinity::SchedulerAffinitySnapshotEntry;
use aether_gateway_data::GatewayDataState;
use aether_scheduler_core::SchedulerOrderingConfig;
use aether_system_config::ports::SecretKeyRing;
use axum::body::Body;
use axum::response::Response;
use chrono::{DateTime, Utc};

use crate::{AppState, GatewayError};

// The values the rest of the app reaches through this path. Everything else the
// family used to export was internal and stayed internal.
pub(crate) use aether_admin_observability::maybe_build_local_admin_observability_response;
pub(crate) use aether_admin_values::observability::stats::{
    admin_stats_bad_request_response, parse_bounded_u32, round_to, AdminStatsTimeRange,
};

/// The usage route entry point, kept at its old path for the control tests.
pub(crate) mod usage {
    #[cfg(test)]
    pub(crate) use aether_admin_observability::usage::maybe_build_local_admin_usage_response;
}

#[cfg(test)]
mod tests;

/// `AppState` is the observability host.
///
/// Every method delegates to an inherent `AppState` method and narrows the error
/// to the cross-crate contract exactly once, with
/// [`GatewayError::into_contract_error`] — which preserves `Client { status }`.
/// Reach for `AppState::x(self, …)` rather than `self.x(…)` on purpose: the
/// fully-qualified form keeps each delegation a single readable line and stops a
/// future inherent method from being mistaken for the trait's.
impl aether_admin_observability::ObservabilityHost for AppState {
    // --- host-local caches ------------------------------------------------

    fn scheduler_affinity_epoch(&self) -> u64 {
        AppState::scheduler_affinity_epoch(self)
    }

    fn invalidate_scheduler_affinity_cache(&self) -> u64 {
        AppState::invalidate_scheduler_affinity_cache(self)
    }

    fn remove_scheduler_affinity_cache_entry(&self, cache_key: &str) -> bool {
        AppState::remove_scheduler_affinity_cache_entry(self, cache_key)
    }

    fn list_scheduler_affinity_entries(
        &self,
        ttl: Duration,
    ) -> Vec<SchedulerAffinitySnapshotEntry> {
        AppState::list_scheduler_affinity_entries(self, ttl)
    }

    // --- process counters and snapshots -----------------------------------

    fn admin_monitoring_error_stats_reset_at(&self) -> Option<u64> {
        AppState::admin_monitoring_error_stats_reset_at(self)
    }

    fn mark_admin_monitoring_error_stats_reset(&self, now_unix_secs: u64) {
        AppState::mark_admin_monitoring_error_stats_reset(self, now_unix_secs);
    }

    fn today_concurrency(&self, timezone: &str) -> Result<serde_json::Value, ContractError> {
        // `today_concurrency` reports a malformed timezone as a `String`; the
        // crate's callers surfaced that as a 500 before the move and still do.
        AppState::today_concurrency(self, timezone).map_err(ContractError::Internal)
    }

    fn node_metric_snapshot<'a>(
        &'a self,
    ) -> impl Future<Output = Option<(Instant, Vec<aether_runtime::MetricSample>)>> + Send + 'a
    {
        async move {
            // `metric_samples` is what schedules the refresh; the value the
            // payload renders is whatever the handle holds afterwards.
            let _ = AppState::metric_samples(self).await;
            self.metric_snapshot.read().await.clone()
        }
    }

    fn execution_activity_snapshot(&self) -> serde_json::Value {
        self.execution_activity.snapshot()
    }

    fn overview_total_cache(&self) -> &Arc<OverviewTotalCache> {
        &self.overview_total_cache
    }

    fn data_state(&self) -> Arc<GatewayDataState> {
        Arc::clone(&self.data)
    }

    fn read_cached_usage_counter_health<'a>(
        &'a self,
    ) -> impl Future<Output = Result<UsageCounterHealthSnapshot, ContractError>> + Send + 'a {
        async move {
            AppState::read_cached_usage_counter_health(self)
                .await
                .map_err(aether_admin_observability::host::data_layer_error)
        }
    }

    // --- audit attach -----------------------------------------------------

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

    // --- secrets ----------------------------------------------------------

    fn secret_key_ring(&self) -> &dyn SecretKeyRing {
        self
    }

    fn decrypt_provider_catalog_key_api_key(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Option<String> {
        AppState::decrypt_provider_catalog_key_api_key(self, key)
            .ok()
            .flatten()
    }

    fn decrypt_provider_catalog_key_auth_config(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Option<String> {
        AppState::decrypt_provider_catalog_key_auth_config(self, key)
            .ok()
            .flatten()
    }

    // --- catalog reads that project credentials or proxy config -----------

    fn list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_provider_catalog_providers(self, active_only)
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

    fn read_provider_catalog_endpoints_by_ids<'a>(
        &'a self,
        endpoint_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_catalog_endpoints_by_ids(self, endpoint_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_provider_catalog_keys_by_ids(self, key_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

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

    // --- reads the host answers with `cfg(test)` behaviour ----------------

    fn has_auth_user_data_reader(&self) -> bool {
        AppState::has_auth_user_data_reader(self)
    }

    fn find_user_auth_by_id<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::find_user_auth_by_id(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn find_user_auth_by_identifier<'a>(
        &'a self,
        identifier: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::find_user_auth_by_identifier(self, identifier)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn resolve_auth_user_summaries_by_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<
        Output = Result<std::collections::BTreeMap<String, StoredUserSummary>, ContractError>,
    > + Send
           + 'a {
        async move {
            AppState::resolve_auth_user_summaries_by_ids(self, user_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn search_auth_user_summaries_by_username<'a>(
        &'a self,
        username_search: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredUserSummary>, ContractError>> + Send + 'a {
        async move {
            AppState::search_auth_user_summaries_by_username(self, username_search)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn resolve_auth_api_key_names_by_ids<'a>(
        &'a self,
        api_key_ids: &'a [String],
    ) -> impl Future<Output = Result<std::collections::BTreeMap<String, String>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::resolve_auth_api_key_names_by_ids(self, api_key_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- usage analytics and the audit family's reads ---------------------

    fn query_usage_analytics<'a>(
        &'a self,
        query: &'a UsageAnalyticsQuery,
    ) -> impl Future<Output = Result<StoredUsageAnalytics, ContractError>> + Send + 'a {
        async move {
            AppState::query_usage_analytics(self, query)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_audit_logs<'a>(
        &'a self,
        cutoff_time: DateTime<Utc>,
        username_pattern: Option<&'a str>,
        event_type: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<serde_json::Value>, usize), ContractError>> + Send + 'a
    {
        async move {
            AppState::list_admin_audit_logs(
                self,
                cutoff_time,
                username_pattern,
                event_type,
                limit,
                offset,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_suspicious_activities<'a>(
        &'a self,
        cutoff_time: DateTime<Utc>,
    ) -> impl Future<Output = Result<Vec<serde_json::Value>, ContractError>> + Send + 'a {
        async move {
            AppState::list_admin_suspicious_activities(self, cutoff_time)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn system_default_routing_ordering_config<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Option<SchedulerOrderingConfig>, ContractError>> + Send + 'a
    {
        async move {
            crate::scheduler::config::read_system_default_routing_ordering_config(self)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- testkit seams ----------------------------------------------------

    #[cfg(test)]
    fn list_admin_monitoring_cache_affinity_entries_for_tests(&self) -> Vec<(String, String)> {
        AppState::list_admin_monitoring_cache_affinity_entries_for_tests(self)
    }

    #[cfg(not(test))]
    fn list_admin_monitoring_cache_affinity_entries_for_tests(&self) -> Vec<(String, String)> {
        // The process keeps no such store outside test builds; nothing in the
        // family asks for it there either.
        Vec::new()
    }

    #[cfg(test)]
    fn list_admin_monitoring_redis_keys_for_tests(&self) -> Vec<String> {
        AppState::list_admin_monitoring_redis_keys_for_tests(self)
    }

    #[cfg(not(test))]
    fn list_admin_monitoring_redis_keys_for_tests(&self) -> Vec<String> {
        Vec::new()
    }

    #[cfg(test)]
    fn remove_admin_monitoring_cache_affinity_entries_for_tests(
        &self,
        raw_keys: &[String],
    ) -> usize {
        AppState::remove_admin_monitoring_cache_affinity_entries_for_tests(self, raw_keys)
    }

    #[cfg(not(test))]
    fn remove_admin_monitoring_cache_affinity_entries_for_tests(
        &self,
        _raw_keys: &[String],
    ) -> usize {
        0
    }

    #[cfg(test)]
    fn remove_admin_monitoring_redis_keys_for_tests(&self, raw_keys: &[String]) -> usize {
        AppState::remove_admin_monitoring_redis_keys_for_tests(self, raw_keys)
    }

    #[cfg(not(test))]
    fn remove_admin_monitoring_redis_keys_for_tests(&self, _raw_keys: &[String]) -> usize {
        0
    }
}
