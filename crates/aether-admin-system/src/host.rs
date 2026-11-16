//! What a system handler may ask of the process it runs in.
//!
//! # The rule this file applies
//!
//! "Anything a handler can reach through [`AdminHostCore::data`], [`AdminHostCore::runtime`],
//! [`SystemConfigSource`], [`SecretOpener`] or [`SecretKeyRing`] does **not** go on this trait."
//! Applied to the 9,087 lines of `handlers/admin/system`, that rule deletes every
//! `state.*` call whose app-side body was one `self.data.<same name>(..).await.map_err(..)`
//! line:
//!
//! * the twelve management-token data calls (`list_management_tokens`,
//!   `get_management_token_with_user`, `create/update/delete_management_token`,
//!   `set_management_token_active`, `regenerate_management_token_secret`, and the
//!   reader/writer predicates);
//! * the proxy-node data calls (`find_proxy_node`, `list_proxy_nodes`,
//!   `delete_proxy_node`, `has_proxy_node_reader/writer`);
//! * the system-config data calls (`list_system_config_entries`,
//!   `read_system_config_json_value_strong`);
//! * the provider-catalog summary read and the two `has_provider_catalog_data_*`
//!   predicates;
//! * the LDAP / OAuth-module reads and the admin system stats read.
//!
//! Those are now `host.data().<x>()`. Everything the crate reads through
//! [`SystemConfigSource`] used to be `state.read_system_config_json_value(..)`
//! (20 call sites) — the app's implementation of that port *is* the cached read,
//! so the crate calls the port.
//!
//! # What remains, in nine groups
//!
//! 1. **Cache-backed system-config writes.** `upsert_*`/`delete_system_config_value`
//!    are a data write plus the app's `system_config_cache` maintenance and its
//!    four routing/auth/privacy invalidations. `data()` would silently leave
//!    stale cache entries behind.
//! 2. **Provider-catalog reads and writes that project credentials.**
//!    `list_provider_catalog_providers` / `..._endpoints_by_provider_ids` /
//!    `..._keys_by_provider_ids` read from the data layer and then *rewrite* rows
//!    whose stored envelope is stale (`open_provider_catalog_*`), and the three
//!    `update_provider_catalog_*` writes protect the credential and drop every
//!    routing cache. `data()` would hand back ciphertext where the caller expects
//!    plaintext, and would skip the invalidation.
//! 3. **Secrets.** Opening a catalog key's API key / auth config and decrypting a
//!    proxy node password need the host's key ring and its migration policy.
//! 4. **Proxy-node writes.** `create/update_manual_proxy_node` seal the password
//!    before they reach the data layer.
//! 5. **Shaping owned by another subsystem.** `attach_admin_audit_response` inserts
//!    the app's `AdminAuditEvent`; the external-models cache, the S3 backup task, the
//!    config/user/data export+import payloads and the provider-ops credential
//!    snapshot all live in families this crate must not depend on. They are on the
//!    trait for the same reason `ObservabilityHost::list_admin_audit_logs` is: the
//!    shaping is not this crate's to own.
//! 6. **Maintenance tasks.** The cleanup/purge runners live in `crate::maintenance`,
//!    which owns the lease protocol and the run-history record. The crate owns the
//!    request parsing and the response payload; the host owns the run.
//! 7. **Reads the host answers with `cfg(test)` behaviour or a host-local cache.**
//!    `find_user_auth_by_id` consults the in-process auth user store under
//!    `cfg(test)`, and `read_cached_usage_counter_health` reads a `RwLock` on the
//!    host. Routing either through `data()` would flip ten decisions in the app's
//!    test suite.
//! 8. **Self-update gating, which used to be `#[cfg(test)]`.** The family answered
//!    `is_release_build()` with `true` in a test build. Inside this crate that `cfg`
//!    means *this* crate's test build, which the app's tests never enable — so the
//!    two answers moved onto the trait and the app's `impl` restores them with
//!    `cfg!(test)`. Same for the two GitHub release fetchers, whose test answer
//!    (`"测试环境未请求 GitHub Releases"`) two app tests assert on verbatim.
//! 9. **Import-lock support.** The lease guard needs an owned `Arc<RuntimeState>` for
//!    its `Drop` release, and the lock owner name; `runtime()` hands out a borrow.
//!
//! # Cost
//!
//! 45 methods. Each one is another method every host — including a crate-side test
//! host — has to answer. That is the measured price of moving this family below the
//! app; see the extraction report.

use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use aether_admin_api::AdminHostCore;
use aether_admin_values::system::AdminSystemUpdateRelease;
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
use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Value;

use crate::cleanup::{ManualUsageCleanupOptions, ManualUsageCleanupPreview};
use crate::export::SystemExportMode;

/// A data-layer failure, in the contract's vocabulary.
///
/// Re-exported from `aether-admin-observability` rather than copied: every
/// extracted family has to flatten a `DataLayerError` the same way, and two
/// copies would be two opinions about what a data error means. The function
/// renders the data layer's text into `ContractError::Internal`, which is what
/// the app wrote at each of these call sites before the move.
pub use aether_admin_observability::host::data_layer_error;

/// A provider's config with its provider-ops credentials opened.
///
/// The app's snapshot type also carries the credential *binding*, which this
/// crate never reads: the export path only needs the rewritten provider row and
/// the plaintext credentials. Narrowing the type here keeps the binding (and the
/// `aether-system-config` envelope identity inside it) out of the crate's surface.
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
/// The app's `AdminCleanupTaskKind` also names the run record it writes and the
/// lease key it takes; both are the maintenance subsystem's business, so the crate
/// only says *which* purge and the host maps it.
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
/// The four supertraits are ports the app already answers on `AppState`
/// (`handlers::shared`): the config source is the cached read the family used to
/// call directly, the secret opener is what the SMTP/Bark/ServerChan probes need,
/// and the key ring is what sealing a config secret needs. Pulling them in means
/// one bound (`H: SystemHost`) implies everything the family asks of the process.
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
    /// `update_referral_settings`, which validates the combination before it
    /// persists anything.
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
    /// subsystem's, so the crate hands over the payload it built rather than the
    /// record.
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

    /// Not `data().find_user_auth_by_id()`: in test builds the host also answers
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
    /// Needs the app's `S3BackupConfig` parser, which owns the required-field
    /// policy; answering it here would put a second copy of that policy in this
    /// crate.
    fn s3_backup_configured(&self) -> impl Future<Output = Result<bool, ContractError>> + Send;

    // ---------------------------------------------------------------------
    // 8. Self-update gating
    //
    // Both used to branch on `#[cfg(test)]` inside the family. The app restores
    // its test answer with `cfg!(test)` at the `impl`, which is the only place
    // that `cfg` still means "the app's test build".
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

    // ---------------------------------------------------------------------
    // 10. Log redaction
    // ---------------------------------------------------------------------

    /// Redact a `Debug` rendering before it reaches `tracing`.
    ///
    /// The error paths in this family used to `format!("{error:?}")` straight into
    /// a log line. The gateway's redactor is a pair of compiled patterns plus a
    /// byte cutoff that lives with the rest of its logging policy, so the family
    /// asks for it rather than carrying a second copy.
    fn redact_error_debug(&self, error: &dyn std::fmt::Debug) -> String;
}
