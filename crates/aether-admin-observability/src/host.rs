//! What the observability handler family needs from the process it runs in.
//!
//! The rule: anything reachable through [`AdminHostCore`] or `runtime` does not go on this
//! trait, so the `has_*` flags and the one-line forwards are [`AdminHostCore`]'s own methods.
//! What remains is what a data-layer forward cannot express: host-local caches and the affinity
//! epoch, in-process counters and ring buffers, the audit attach (its type never leaves the
//! binary), the key ring, the six catalogue accessors that rewrite a stale envelope (a host
//! transaction, not a read), and `cfg(test)` short-circuits such as `auth_user_store`, which is
//! invisible across a crate boundary.
//! `data_state()` hands out an `Arc<GatewayDataState>` because a refresh task outlives
//! the request; `query_usage_analytics` stays because it maps
//! `DataLayerError::InvalidInput` to a `Client { status }` instead of flattening it.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aether_admin_api::AdminHostCore;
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
use chrono::{DateTime, Utc};

/// What an observability handler may ask of the process it runs in.
///
/// `AdminHostCore` is a supertrait, so one bound (`H: ObservabilityHost`) implies both.
/// Errors are [`ContractError`], converted once at the app's `impl`.
pub trait ObservabilityHost: AdminHostCore {
    // ---------------------------------------------------------------------
    // 1. Host-local caches
    // ---------------------------------------------------------------------

    /// The current scheduler-affinity epoch. Entries written under a different
    /// epoch are stale by construction.
    fn scheduler_affinity_epoch(&self) -> u64;

    /// Bump the epoch and drop every cache that depends on it; returns the new one.
    fn invalidate_scheduler_affinity_cache(&self) -> u64;

    /// Drop one scheduler-affinity entry; `true` when it was present.
    fn remove_scheduler_affinity_cache_entry(&self, cache_key: &str) -> bool;

    /// Every fresh scheduler-affinity entry, for the monitoring views.
    fn list_scheduler_affinity_entries(&self, ttl: Duration)
        -> Vec<SchedulerAffinitySnapshotEntry>;

    // ---------------------------------------------------------------------
    // 2. Process counters and snapshots
    // ---------------------------------------------------------------------

    /// When an administrator last reset the monitoring error statistics.
    fn admin_monitoring_error_stats_reset_at(&self) -> Option<u64>;

    /// Record that an administrator reset the monitoring error statistics.
    fn mark_admin_monitoring_error_stats_reset(&self, now_unix_secs: u64);

    /// Today's concurrency history for `timezone`, already shaped for the wire.
    fn today_concurrency(&self, timezone: &str) -> Result<serde_json::Value, ContractError>;

    /// The captured process-metric snapshot, refreshing it on the way out.
    ///
    /// One method rather than "trigger a refresh" plus "read the handle": the pair is
    /// always used together, and the handle's type names two locks no caller should see.
    fn node_metric_snapshot<'a>(
        &'a self,
    ) -> impl Future<Output = Option<(Instant, Vec<aether_runtime::MetricSample>)>> + Send + 'a;

    /// The execution-activity ring buffer, already shaped for the wire.
    fn execution_activity_snapshot(&self) -> serde_json::Value;

    /// The single-flight cache behind `dashboard_total`.
    fn overview_total_cache(&self) -> &Arc<OverviewTotalCache>;

    /// An owned handle to the data state, for tasks that outlive the request.
    fn data_state(&self) -> Arc<GatewayDataState>;

    /// The cached usage-counter outbox health reading.
    fn read_cached_usage_counter_health<'a>(
        &'a self,
    ) -> impl Future<Output = Result<UsageCounterHealthSnapshot, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Audit attach
    // ---------------------------------------------------------------------

    // ---------------------------------------------------------------------
    // 4. Secrets
    // ---------------------------------------------------------------------

    /// The host's encryption-key ring. One method rather than three "open this" methods:
    /// the crate already depends on the leaf helpers taking a `&dyn SecretKeyRing`, so the
    /// decryption policy stays in one crate.
    fn secret_key_ring(&self) -> &dyn SecretKeyRing;

    /// Decrypt one catalog key's API-key credential, migrating it if needed.
    fn decrypt_provider_catalog_key_api_key(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Option<String>;

    /// Decrypt one catalog key's auth-config credential, migrating it if needed.
    fn decrypt_provider_catalog_key_auth_config(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Option<String>;

    // ---------------------------------------------------------------------
    // 5. Catalog reads that project credentials or proxy config
    // ---------------------------------------------------------------------

    fn list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    fn read_provider_catalog_providers_by_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    fn list_provider_catalog_endpoints_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    fn read_provider_catalog_endpoints_by_ids<'a>(
        &'a self,
        endpoint_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    fn list_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    fn read_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 6. Reads the host answers with `cfg(test)` behaviour
    // ---------------------------------------------------------------------

    /// Whether the user/auth surface is readable in this process.
    ///
    /// Not `has_user_reader()`: in test builds the host also answers from
    /// its in-process auth user store.
    fn has_auth_user_data_reader(&self) -> bool;

    fn find_user_auth_by_id<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    fn find_user_auth_by_identifier<'a>(
        &'a self,
        identifier: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    fn resolve_auth_user_summaries_by_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<BTreeMap<String, StoredUserSummary>, ContractError>> + Send + 'a;

    fn search_auth_user_summaries_by_username<'a>(
        &'a self,
        username_search: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredUserSummary>, ContractError>> + Send + 'a;

    fn resolve_auth_api_key_names_by_ids<'a>(
        &'a self,
        api_key_ids: &'a [String],
    ) -> impl Future<Output = Result<BTreeMap<String, String>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // Usage analytics, and the audit family's reads
    // ---------------------------------------------------------------------

    /// The usage analytics snapshot.
    ///
    /// Stays on the trait because the app maps a data-layer `InvalidInput` on the
    /// dashboard-charts view to a `400`, which the plain data-layer forward would flatten to a 500.
    fn query_usage_analytics<'a>(
        &'a self,
        query: &'a UsageAnalyticsQuery,
    ) -> impl Future<Output = Result<StoredUsageAnalytics, ContractError>> + Send + 'a;

    /// Audit log page, already shaped for the wire.
    ///
    /// Shared with the `admin/audit` family, so the shaping is not this crate's
    /// to own.
    fn list_admin_audit_logs<'a>(
        &'a self,
        cutoff_time: DateTime<Utc>,
        username_pattern: Option<&'a str>,
        event_type: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<serde_json::Value>, usize), ContractError>> + Send + 'a;

    /// Suspicious-activity page, already shaped for the wire. Shared, as above.
    fn list_admin_suspicious_activities<'a>(
        &'a self,
        cutoff_time: DateTime<Utc>,
    ) -> impl Future<Output = Result<Vec<serde_json::Value>, ContractError>> + Send + 'a;

    /// The ordering config of the enabled system-default routing group.
    fn system_default_routing_ordering_config<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Option<SchedulerOrderingConfig>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // testkit seams: declared unconditionally; the call sites are gated, so the method
    // set stays fixed. See `#[cfg(any(test, feature = "testkit"))]`.
    // ---------------------------------------------------------------------

    /// The test-only in-memory affinity store, as `(raw_key, raw_value)` pairs.
    fn list_admin_monitoring_cache_affinity_entries_for_tests(&self) -> Vec<(String, String)>;

    /// The test-only in-memory redis keyspace.
    fn list_admin_monitoring_redis_keys_for_tests(&self) -> Vec<String>;

    /// Remove keys from the test-only affinity store; returns how many went.
    fn remove_admin_monitoring_cache_affinity_entries_for_tests(
        &self,
        raw_keys: &[String],
    ) -> usize;

    /// Remove keys from the test-only redis keyspace; returns how many went.
    fn remove_admin_monitoring_redis_keys_for_tests(&self, raw_keys: &[String]) -> usize;
}

/// A data-layer failure, in the contract's vocabulary.
///
/// This is the named alias over the blanket `From<DataLayerError> for ContractError` that
/// `aether-data-contracts` already provides (`crates/aether-data/contracts/src/error.rs`). That
/// conversion is deliberately non-classifying — every variant becomes `ContractError::Internal`
/// with the layer's own text — so an `InvalidInput` stays a `500`, which is what the app always
/// answered. Kept under this name because the call sites spell it `.map_err(data_layer_error)`.
pub fn data_layer_error(err: aether_data_contracts::DataLayerError) -> ContractError {
    err.into()
}
