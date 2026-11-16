//! What the observability handler family needs from the process it runs in.
//!
//! # Why this file is longer than `AdminHostCore`
//!
//! The rule for this crate is "anything a handler can reach through
//! [`AdminHostCore::data`] or [`AdminHostCore::runtime`] does **not** go on
//! this trait". Applied to the 12,598 lines of `handlers/admin/observability`,
//! that rule deletes ~45 of the ~76 `state.*` methods the family used to call:
//! every `has_*_data_reader`, every `list_*`/`summarize_*`/`count_*` whose app
//! body was one `self.data.<same name>(..).await.map_err(..)` line. Those are
//! now `host.data().<x>()` and the trait never learns their names.
//!
//! What remains here is what `data()` cannot express, in six groups:
//!
//! 1. **Host-local caches.** The scheduler-affinity cache, its epoch counter and
//!    the "invalidate everything" primitive live on `AppState`, not on
//!    `GatewayDataState`. `start`/`testkit`-only seams also live here because
//!    they are process memory, not a repository.
//! 2. **Process counters and snapshots.** The error-stats reset watermark, the
//!    request-activity concurrency history, the metric snapshot handle, the
//!    execution-activity ring buffer, the overview-total single-flight cache and
//!    the cached usage-counter health reading are all in-process state.
//! 3. **Audit attach.** `attach_admin_audit_response` inserts the app's own
//!    `AdminAuditEvent` into the response extensions; the type never leaves the
//!    binary, so the operation has to.
//! 4. **Secrets.** Opening an API-key secret, decrypting a catalog credential and
//!    parsing a catalog auth config all need the host's key ring.
//! 5. **Catalog reads that project credentials or proxy config.** Six accessors
//!    read from the data layer and then *rewrite* the row when the stored
//!    envelope is stale — `open_provider_catalog_key_credentials_once` does a
//!    compare-and-swap. That is a host transaction, not a read; `data()` alone
//!    would silently return ciphertext where the caller expects plaintext.
//! 6. **Reads the host answers with `cfg(test)` behaviour.** `AppState`
//!    short-circuits `auth_user_store` in test builds — `has_auth_user_data_reader`
//!    is `true` for a fresh `AppState::new()` because the store exists, while
//!    `data().has_user_reader()` is `false`. Routing that through `data()` would
//!    flip ten handler decisions in the app's own test suite, so it stays here
//!    (same for the user/auth lookups that consult the store).
//!
//! Two members exist only so the *shape* stays honest rather than to hide
//! behaviour: `data_state()` hands out an `Arc<GatewayDataState>` because the
//! dashboard-total refresh spawns a task that outlives the request, and
//! `query_usage_analytics` stays because its app body maps `DataLayerError::InvalidInput`
//! to a `Client { status }` contract error instead of flattening it.
//!
//! # Cost
//!
//! 36 methods: 32 host capabilities and 4 testkit seams. Each one is another
//! method every host — including a crate-side test host — has to answer. That is
//! the measured price of moving this family below the app; see the pilot report.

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
use axum::body::Body;
use axum::response::Response;
use chrono::{DateTime, Utc};

/// What an observability handler may ask of the process it runs in.
///
/// `AdminHostCore` is a supertrait: the family holds
/// `AdminAppState<'a, H>` everywhere, and that type is only well-formed for
/// `H: AdminHostCore`. Making the relationship explicit means one bound
/// (`H: ObservabilityHost`) implies both, instead of two bounds that can drift.
///
/// Errors are [`ContractError`]. The app converts once, at its `impl`, with
/// `ContractError::into_contract_error` — the variant is preserved, so a
/// `Client { status }` the app produced never comes back as a 500.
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
    /// One method rather than "trigger a refresh" + "read the handle": the pair
    /// is always used together, and the handle's type spells out two locks that
    /// no caller outside the host should name.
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

    /// Tag `response` with an admin audit event the middleware drains later.
    ///
    /// The event type is the app's, so this cannot be a value the crate builds.
    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body>;

    // ---------------------------------------------------------------------
    // 4. Secrets
    // ---------------------------------------------------------------------

    /// The host's encryption-key ring.
    ///
    /// One method rather than three "open this" methods: the crate already
    /// depends on the leaf helpers that take a `&dyn SecretKeyRing`
    /// (`parse_catalog_auth_config_json`, `open_auth_api_key_secret`,
    /// `masked_secret_display`), so exposing the ring keeps the decryption
    /// policy in one crate instead of forwarding it through the host.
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
    /// Not `data().has_user_reader()`: in test builds the host also answers from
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
    /// dashboard-charts view to a `400`, which `data()` would flatten to a 500.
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
    // testkit seams
    //
    // Declared unconditionally on purpose. The *call sites* are what is gated
    // (`#[cfg(any(test, feature = "testkit"))]` in `monitoring/cache_store.rs`
    // and `monitoring/cache_affinity.rs`), because that is where the feature has
    // to be consistent with the host's own test kit. Gating the declaration too
    // would make the trait's method set depend on which of the two crates was
    // compiled with the feature, and the app's `impl` would then have to guess.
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
/// The app used to write `ContractError::Internal(err.to_string())` at each of
/// these call sites, and `ContractError::into_contract_error` renders that as
/// `ContractError::Internal` with the same text. Reproducing the text here —
/// rather than inventing a `From<DataLayerError>` that re-classifies
/// `InvalidInput` as a `400` — keeps this move behaviour-preserving; changing
/// the status an invalid data query returns is a product decision, not a
/// refactor. The one place where the app *did* classify a data error is
/// [`ObservabilityHost::query_usage_analytics`], so that one stays on the trait.

pub fn data_layer_error(err: aether_data_contracts::DataLayerError) -> ContractError {
    ContractError::Internal(err.to_string())
}
