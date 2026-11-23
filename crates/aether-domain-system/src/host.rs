//! What a system handler may ask of the process it runs in.
//!
//! The rule: anything reachable through `AdminHostCore` (whose data-layer forwards are the
//! plain reads and writes this family used to spell `state.data()`), `runtime`,
//! [`SystemConfigSource`], [`SecretOpener`] or [`SecretKeyRing`] does not go here.
//! What remains are caches and secrets: `upsert_*` also maintains the app's
//! `system_config_cache` and drops four invalidations; the provider-catalog reads and writes
//! rewrite stale credential envelopes and drop the routing caches; the external-models cache,
//! the S3 backup task and the export/import payloads are shaped by families this crate must not
//! depend on; the cleanup runners live in `crate::maintenance`; `cfg(test)` reads and the
//! self-update gates stay where that `cfg` means the app's test build; the import-lock guard
//! needs an owned `Arc<RuntimeState>`.

use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use aether_admin_api::AdminHostCore;
use aether_domain_values::system::AdminSystemUpdateRelease;
use aether_contracts::ContractError;
use aether_data_contracts::repository::global_models::StoredAdminProviderModel;
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveStateUpdate, StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
    StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::proxy_nodes::{
    ProxyNodeManualCreateMutation, ProxyNodeManualUpdateMutation, StoredProxyNode,
};
use aether_data_contracts::repository::system::StoredSystemConfigEntry;
use aether_data_contracts::repository::usage::UsageCounterHealthSnapshot;
use aether_data_contracts::repository::users::StoredUserAuthRecord;
use aether_runtime_state::{RuntimeLockLease, RuntimeState};
use aether_system_config::{SecretKeyRing, SecretOpener, SystemConfigSource};
use axum::http::StatusCode;
use serde_json::Value;

use crate::cleanup::{ManualUsageCleanupOptions, ManualUsageCleanupPreview};
use crate::export::SystemExportMode;

/// A data-layer failure, in the contract's vocabulary.
///
/// Re-exported from `aether-admin-observability` rather than copied, so every family
/// flattens a `DataLayerError` into `ContractError::Internal` the same way.
pub use aether_admin_observability::host::data_layer_error;

/// A provider's config with its provider-ops credentials opened.
///
/// The app's snapshot type also carries the credential binding, which this crate never
/// reads: the export path only needs the rewritten row and the plaintext credentials.
#[derive(Debug, Clone)]
pub struct ProviderOpsCredentialSnapshot {
    pub provider: StoredProviderCatalogProvider,
    pub credentials: serde_json::Map<String, Value>,
}

/// One manual system-cleanup run, counted per target.
///
/// Field names follow the `cleaned` object the endpoint answers with, so the crate
/// can build the payload and the host only has to run the sweep.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SystemCleanupReport {
    pub audit_logs_deleted: usize,
    pub request_candidates_deleted: usize,
    pub pending_failed: usize,
    pub pending_recovered: usize,
    pub usage_body_cleaned: usize,
    pub usage_header_cleaned: usize,
    pub usage_keys_cleaned: usize,
    pub usage_records_deleted: usize,
}

impl SystemCleanupReport {
    /// The `cleaned` object both the response and the run record carry.
    pub fn cleaned_payload(self) -> Value {
        serde_json::json!({
            "audit_logs": self.audit_logs_deleted,
            "request_candidates": self.request_candidates_deleted,
            "pending_failed": self.pending_failed,
            "pending_recovered": self.pending_recovered,
            "usage_body_cleaned": self.usage_body_cleaned,
            "usage_header_cleaned": self.usage_header_cleaned,
            "usage_keys_cleaned": self.usage_keys_cleaned,
            "usage_records_deleted": self.usage_records_deleted,
        })
    }

    /// How many items the run touched, for the operator-facing message.
    pub fn total(self) -> usize {
        self.audit_logs_deleted
            .saturating_add(self.request_candidates_deleted)
            .saturating_add(self.pending_failed)
            .saturating_add(self.pending_recovered)
            .saturating_add(self.usage_body_cleaned)
            .saturating_add(self.usage_header_cleaned)
            .saturating_add(self.usage_keys_cleaned)
            .saturating_add(self.usage_records_deleted)
    }
}

/// Which purge a `purge_*` route starts.
///
/// The app's `AdminCleanupTaskKind` also names the run record and the lease key, which
/// are the maintenance subsystem's business, so the host maps this to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemPurgeTaskKind {
    Config,
    Users,
    RequestBodies,
    Usage,
    AuditLogs,
    Stats,
}

/// A started purge, as the endpoint reports it.
#[derive(Debug, Clone)]
pub struct PurgeTaskStarted {
    pub message: String,
    /// The run record, already serialized for the wire.
    pub task: Value,
}

/// A started manual usage cleanup, as the endpoint reports it.
#[derive(Debug, Clone)]
pub struct ManualUsageCleanupStarted {
    pub message: String,
    /// The run record, already serialized for the wire.
    pub task: Value,
}

/// Why a manual usage cleanup could not start.
#[derive(Debug)]
pub enum ManualUsageCleanupStartError {
    /// Another cleanup holds the run lease; the endpoint answers `409`.
    AlreadyRunning,
    /// The run failed before it could be scheduled.
    Backend(ContractError),
}

/// What a system handler may ask of the process it runs in.
///
/// The four supertraits are ports the app already answers on `AppState`, so one bound
/// (`H: SystemHost`) implies everything the family asks of the process.
pub trait SystemHost: AdminHostCore + SystemConfigSource + SecretOpener + SecretKeyRing {
    // ---------------------------------------------------------------------
    // 1. Cache-backed system-config writes
    // ---------------------------------------------------------------------

    /// Write one system-config value and keep the host's config cache coherent.
    fn upsert_system_config_json_value<'a>(
        &'a self,
        key: &'a str,
        value: &'a Value,
        description: Option<&'a str>,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send + 'a;

    /// Write one system-config value and return the full stored entry.
    fn upsert_system_config_entry<'a>(
        &'a self,
        key: &'a str,
        value: &'a Value,
        description: Option<&'a str>,
    ) -> impl Future<Output = Result<StoredSystemConfigEntry, ContractError>> + Send + 'a;

    /// Delete one system-config value and drop everything it affects.
    fn delete_system_config_value<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Write the referral/email-verification keys as one settings update.
    ///
    /// One method rather than N config writes: the app applies them through
    /// `update_referral_settings`, which validates the combination before persisting.
    fn update_referral_settings(
        &self,
        values: serde_json::Map<String, Value>,
    ) -> impl Future<Output = Result<(), ContractError>> + Send;

    // ---------------------------------------------------------------------
    // 2. Provider catalog: credential-projecting reads, cache-dropping writes
    // ---------------------------------------------------------------------

    fn list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    fn list_provider_catalog_endpoints_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    fn list_provider_catalog_keys_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    fn read_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    fn update_provider_catalog_provider<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    fn update_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint: &'a StoredProviderCatalogEndpoint,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    fn update_provider_catalog_key<'a>(
        &'a self,
        key: &'a StoredProviderCatalogKey,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// Compare-and-swap one key's learned adaptive state; `false` means the row moved.
    fn compare_and_update_provider_catalog_key_adaptive_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyAdaptiveStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Every model of one provider, paged for a config transfer.
    fn list_all_admin_provider_models_for_system_transfer<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredAdminProviderModel>, ContractError>> + Send + 'a;

    /// One provider with its provider-ops credentials opened, migrating stale envelopes.
    fn admin_provider_ops_credential_snapshot<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<ProviderOpsCredentialSnapshot, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Secrets
    // ---------------------------------------------------------------------

    fn decrypt_provider_catalog_key_api_key(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Option<String>;

    fn decrypt_provider_catalog_key_auth_config(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Option<String>;

    fn decrypt_proxy_node_password<'a>(
        &'a self,
        node_id: &'a str,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 4. Proxy-node writes that seal a password
    // ---------------------------------------------------------------------

    fn create_manual_proxy_node<'a>(
        &'a self,
        mutation: &'a ProxyNodeManualCreateMutation,
    ) -> impl Future<Output = Result<Option<StoredProxyNode>, ContractError>> + Send + 'a;

    fn update_manual_proxy_node<'a>(
        &'a self,
        mutation: &'a ProxyNodeManualUpdateMutation,
    ) -> impl Future<Output = Result<Option<StoredProxyNode>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 5. Shaping owned by another subsystem
    // ---------------------------------------------------------------------

    /// Drop the external-models catalog cache; returns the endpoint's payload.
    fn clear_admin_external_models_cache(
        &self,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send;

    /// Take the external-models config mutation lease.
    fn acquire_admin_external_models_config_mutation_lock(
        &self,
    ) -> impl Future<Output = Result<RuntimeLockLease, (StatusCode, Value)>> + Send;

    /// Release the external-models config mutation lease.
    fn release_admin_external_models_config_mutation_lock(
        &self,
        lease: &RuntimeLockLease,
    ) -> impl Future<Output = ()> + Send;

    /// Submit a manual S3 backup task; `Err` carries the app's status and detail.
    fn start_s3_backup_task(
        &self,
        created_by: Option<String>,
    ) -> impl Future<Output = Result<Value, (StatusCode, Value)>> + Send;

    fn build_admin_system_config_export_payload(
        &self,
        mode: SystemExportMode,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send;

    fn build_admin_system_users_export_payload(
        &self,
        mode: SystemExportMode,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send;

    fn build_admin_system_data_export_payload(
        &self,
        mode: SystemExportMode,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send;

    fn import_admin_system_config(
        &self,
        request_body: &axum::body::Bytes,
    ) -> impl Future<Output = Result<Result<Value, (StatusCode, Value)>, ContractError>> + Send;

    fn import_admin_system_users<'a>(
        &'a self,
        request_body: &'a axum::body::Bytes,
        actor_user_id: Option<&'a str>,
    ) -> impl Future<Output = Result<Result<Value, (StatusCode, Value)>, ContractError>> + Send + 'a;

    fn import_admin_system_data<'a>(
        &'a self,
        request_body: &'a axum::body::Bytes,
        actor_user_id: Option<&'a str>,
    ) -> impl Future<Output = Result<Result<Value, (StatusCode, Value)>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 6. Maintenance tasks
    // ---------------------------------------------------------------------

    /// Run one manual system cleanup and report what it touched.
    fn run_admin_system_cleanup(
        &self,
    ) -> impl Future<Output = Result<SystemCleanupReport, ContractError>> + Send;

    /// Append the completed run to the cleanup history.
    ///
    /// The record shape, the history key and the retention are the maintenance
    /// subsystem's, so the crate hands over the payload it built.
    fn record_completed_system_cleanup(
        &self,
        cleaned: Value,
        message: String,
        started_at_unix_secs: u64,
        started_at: Instant,
    ) -> impl Future<Output = ()> + Send;

    /// The cleanup run history, already serialized for the wire.
    fn list_admin_cleanup_run_records(
        &self,
    ) -> impl Future<Output = Result<Vec<Value>, ContractError>> + Send;

    /// Start one purge task.
    fn start_admin_system_purge_task(
        &self,
        kind: SystemPurgeTaskKind,
    ) -> impl Future<Output = Result<PurgeTaskStarted, ContractError>> + Send;

    /// Start one manual usage cleanup.
    fn start_manual_usage_cleanup_task(
        &self,
        options: ManualUsageCleanupOptions,
        actor_user_id: Option<String>,
    ) -> impl Future<Output = Result<ManualUsageCleanupStarted, ManualUsageCleanupStartError>> + Send;

    /// Preview what one manual usage cleanup would delete.
    fn preview_manual_usage_cleanup(
        &self,
        options: ManualUsageCleanupOptions,
    ) -> impl Future<Output = Result<ManualUsageCleanupPreview, ContractError>> + Send;

    // ---------------------------------------------------------------------
    // 7. Reads the host answers with `cfg(test)` behaviour or a host-local cache
    // ---------------------------------------------------------------------

    /// Not a plain `find_user_auth_by_id(..)` forward: in test builds the host also answers
    /// from its in-process auth user store.
    fn find_user_auth_by_id<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    /// The cached usage-counter outbox health reading.
    fn read_cached_usage_counter_health(
        &self,
    ) -> impl Future<Output = Result<UsageCounterHealthSnapshot, ContractError>> + Send;

    /// Whether the S3 backup module has a usable configuration.
    ///
    /// Needs `S3BackupConfig`'s parser (`aether_gateway_backup::config`), which owns the
    /// required-field policy; answering here would put a second copy of that policy in this
    /// crate. That crate depends on this one (`SystemHost`), so the call cannot go the other
    /// way: the answer stays a port method the host satisfies from the backup module.
    fn s3_backup_configured(&self) -> impl Future<Output = Result<bool, ContractError>> + Send;

    // ---------------------------------------------------------------------
    // 8. Self-update gating: both used to branch on `#[cfg(test)]` inside the family. The
    // app restores its test answer with `cfg!(test)` at the `impl`, where that is its build.
    // ---------------------------------------------------------------------

    /// Whether this process may update itself in place.
    fn self_update_supported(&self) -> bool;

    /// Why it may not, or `"一键更新可用"` when it may.
    fn current_self_update_blocker(&self) -> &'static str;

    /// The GitHub release list, cached for [`crate::settings::RELEASE_CACHE_TTL`].
    fn fetch_admin_system_releases(
        &self,
        force: bool,
    ) -> impl Future<Output = (Vec<AdminSystemUpdateRelease>, Option<String>)> + Send;

    /// The newest GitHub release, cached with the list above.
    fn fetch_latest_admin_system_release(
        &self,
        force: bool,
    ) -> impl Future<Output = (Option<AdminSystemUpdateRelease>, Option<String>)> + Send;

    // ---------------------------------------------------------------------
    // 9. Import-lock support
    // ---------------------------------------------------------------------

    /// An owned handle to the runtime state.
    ///
    /// `runtime()` hands out a borrow, and the lease guard's `Drop` has to own one
    /// to release the lease from a spawned task when the request is cancelled.
    fn runtime_state_handle(&self) -> Arc<RuntimeState>;

    /// The name this process writes into lock leases.
    fn local_instance_id(&self) -> &str;
}
