//! `impl SystemHost for AppState`: the single place that says "this process is the
//! system host", plus the two family tests that need a real `AppState`.
//!
//! # Why every method's body is one `map_err`
//!
//! The crate returns [`ContractError`]; the app returns its own `GatewayError`.
//! [`GatewayError::into_contract_error`] is the only conversion that preserves
//! `Client { status }`, so each delegation narrows the error there and nowhere
//! else. Reach for `AppState::x(self, …)` rather than `self.x(…)` on purpose: the
//! fully-qualified form keeps each delegation one readable line and stops a future
//! inherent method from being mistaken for the trait's.
//!
//! # The three places `cfg!(test)` appears
//!
//! `self_update_supported`, `current_self_update_blocker` and the two GitHub
//! fetchers answered a *test* build differently inside the family (release build:
//! true; no network). Inside `aether-admin-system` that `cfg` means the *crate's*
//! test build, which the app's tests never enable, so the answers moved here where
//! `cfg!(test)` still means what it used to. Two app tests assert on the network
//! answer verbatim (`"测试环境未请求 GitHub Releases"`).

use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use aether_admin::system::AdminSystemUpdateRelease;
use aether_admin_system::export::SystemExportMode;
use aether_admin_system::{
    data_layer_error, ManualUsageCleanupOptions, ManualUsageCleanupStartError,
    ManualUsageCleanupStarted, ProviderOpsCredentialSnapshot, PurgeTaskStarted,
    SystemCleanupReport, SystemHost, SystemPurgeTaskKind,
};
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
use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Value;

use crate::admin_api::AdminAppState;
use crate::{AppState, GatewayError};

/// The body text the two release endpoints answer with under test.
const TEST_RELEASES_NOT_REQUESTED: &str = "测试环境未请求 GitHub Releases";

impl SystemHost for AppState {
    // ---------------------------------------------------------------------
    // Cache-backed system-config writes
    // ---------------------------------------------------------------------

    fn upsert_system_config_json_value<'a>(
        &'a self,
        key: &'a str,
        value: &'a Value,
        description: Option<&'a str>,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send + 'a {
        async move {
            AppState::upsert_system_config_json_value(self, key, value, description)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn upsert_system_config_entry<'a>(
        &'a self,
        key: &'a str,
        value: &'a Value,
        description: Option<&'a str>,
    ) -> impl Future<Output = Result<StoredSystemConfigEntry, ContractError>> + Send + 'a {
        async move {
            AppState::upsert_system_config_entry(self, key, value, description)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn delete_system_config_value<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::delete_system_config_value(self, key)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_referral_settings(
        &self,
        values: serde_json::Map<String, Value>,
    ) -> impl Future<Output = Result<(), ContractError>> + Send {
        async move {
            AppState::update_referral_settings(self, values)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- provider catalog ------------------------------------------------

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

    fn update_provider_catalog_provider<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::update_provider_catalog_provider(self, provider)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint: &'a StoredProviderCatalogEndpoint,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a
    {
        async move {
            AppState::update_provider_catalog_endpoint(self, endpoint)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_key<'a>(
        &'a self,
        key: &'a StoredProviderCatalogKey,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        async move {
            AppState::update_provider_catalog_key(self, key)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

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

    fn list_all_admin_provider_models_for_system_transfer<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredAdminProviderModel>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_all_admin_provider_models_for_system_transfer(self, provider_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_provider_ops_credential_snapshot<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<ProviderOpsCredentialSnapshot, ContractError>> + Send + 'a
    {
        async move {
            let snapshot = crate::handlers::admin::admin_provider_ops_credential_snapshot(
                &AdminAppState::new(self),
                provider,
            )
            .await
            .map_err(GatewayError::into_contract_error)?;
            Ok(ProviderOpsCredentialSnapshot {
                provider: snapshot.provider,
                credentials: snapshot.credentials,
            })
        }
    }

    // --- secrets ---------------------------------------------------------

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

    fn decrypt_proxy_node_password<'a>(
        &'a self,
        node_id: &'a str,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a {
        async move {
            AppState::decrypt_proxy_node_password(self, node_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- proxy-node writes ----------------------------------------------

    fn create_manual_proxy_node<'a>(
        &'a self,
        mutation: &'a ProxyNodeManualCreateMutation,
    ) -> impl Future<Output = Result<Option<StoredProxyNode>, ContractError>> + Send + 'a {
        async move {
            AppState::create_manual_proxy_node(self, mutation)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_manual_proxy_node<'a>(
        &'a self,
        mutation: &'a ProxyNodeManualUpdateMutation,
    ) -> impl Future<Output = Result<Option<StoredProxyNode>, ContractError>> + Send + 'a {
        async move {
            AppState::update_manual_proxy_node(self, mutation)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- shaping owned by another subsystem ------------------------------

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

    fn clear_admin_external_models_cache(
        &self,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send {
        async move {
            AppState::clear_admin_external_models_cache(self)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn acquire_admin_external_models_config_mutation_lock(
        &self,
    ) -> impl Future<Output = Result<RuntimeLockLease, (StatusCode, Value)>> + Send {
        async move {
            crate::handlers::admin::model::acquire_admin_external_models_config_mutation_lock(
                &AdminAppState::new(self),
            )
            .await
        }
    }

    fn release_admin_external_models_config_mutation_lock(
        &self,
        lease: &RuntimeLockLease,
    ) -> impl Future<Output = ()> + Send {
        async move {
            crate::handlers::admin::model::release_admin_external_models_config_mutation_lock(
                &AdminAppState::new(self),
                lease,
            )
            .await
        }
    }

    fn start_s3_backup_task(
        &self,
        created_by: Option<String>,
    ) -> impl Future<Output = Result<Value, (StatusCode, Value)>> + Send {
        async move {
            match crate::backup::task::start_s3_backup_task(
                self.clone(),
                "manual",
                created_by.as_deref(),
            )
            .await
            {
                Ok(task) => serde_json::to_value(task).map_err(|error| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        serde_json::json!({ "detail": error.to_string() }),
                    )
                }),
                Err(error) => Err((
                    error.status(),
                    serde_json::json!({ "detail": error.detail() }),
                )),
            }
        }
    }

    fn build_admin_system_config_export_payload(
        &self,
        mode: SystemExportMode,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send {
        async move {
            AppState::build_admin_system_config_export_payload(self, mode)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn build_admin_system_users_export_payload(
        &self,
        mode: SystemExportMode,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send {
        async move {
            AppState::build_admin_system_users_export_payload(self, mode)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn build_admin_system_data_export_payload(
        &self,
        mode: SystemExportMode,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send {
        async move {
            AppState::build_admin_system_data_export_payload(self, mode)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn import_admin_system_config(
        &self,
        request_body: &axum::body::Bytes,
    ) -> impl Future<Output = Result<Result<Value, (StatusCode, Value)>, ContractError>> + Send
    {
        async move {
            AppState::import_admin_system_config(self, request_body)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn import_admin_system_users<'a>(
        &'a self,
        request_body: &'a axum::body::Bytes,
        actor_user_id: Option<&'a str>,
    ) -> impl Future<Output = Result<Result<Value, (StatusCode, Value)>, ContractError>> + Send + 'a
    {
        async move {
            AppState::import_admin_system_users(self, request_body, actor_user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn import_admin_system_data<'a>(
        &'a self,
        request_body: &'a axum::body::Bytes,
        actor_user_id: Option<&'a str>,
    ) -> impl Future<Output = Result<Result<Value, (StatusCode, Value)>, ContractError>> + Send + 'a
    {
        async move {
            AppState::import_admin_system_data(self, request_body, actor_user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- maintenance -----------------------------------------------------

    fn run_admin_system_cleanup(
        &self,
    ) -> impl Future<Output = Result<SystemCleanupReport, ContractError>> + Send {
        async move {
            let summary = AppState::run_admin_system_cleanup_once(self)
                .await
                .map_err(GatewayError::into_contract_error)?;
            Ok(SystemCleanupReport {
                audit_logs_deleted: summary.audit_logs_deleted,
                request_candidates_deleted: summary.request_candidates_deleted,
                pending_failed: summary.pending_failed,
                pending_recovered: summary.pending_recovered,
                usage_body_cleaned: summary.usage.body_cleaned,
                usage_header_cleaned: summary.usage.header_cleaned,
                usage_keys_cleaned: summary.usage.keys_cleaned,
                usage_records_deleted: summary.usage.records_deleted,
            })
        }
    }

    fn record_completed_system_cleanup(
        &self,
        cleaned: Value,
        message: String,
        started_at_unix_secs: u64,
        started_at: Instant,
    ) -> impl Future<Output = ()> + Send {
        async move {
            crate::maintenance::record_completed_cleanup_run(
                &self.data,
                "system_cleanup",
                "manual",
                started_at_unix_secs,
                started_at,
                cleaned,
                message,
            )
            .await;
        }
    }

    fn list_admin_cleanup_run_records(
        &self,
    ) -> impl Future<Output = Result<Vec<Value>, ContractError>> + Send {
        async move {
            let records = crate::maintenance::list_admin_cleanup_run_records(&self.data)
                .await
                .map_err(data_layer_error)?;
            records
                .into_iter()
                .map(|record| {
                    serde_json::to_value(record)
                        .map_err(|error| ContractError::Internal(error.to_string()))
                })
                .collect()
        }
    }

    fn start_admin_system_purge_task(
        &self,
        kind: SystemPurgeTaskKind,
    ) -> impl Future<Output = Result<PurgeTaskStarted, ContractError>> + Send {
        async move {
            let record =
                crate::maintenance::start_admin_system_purge_task(self.clone(), kind.into())
                    .await
                    .map_err(GatewayError::into_contract_error)?;
            let task = serde_json::to_value(&record)
                .map_err(|error| ContractError::Internal(error.to_string()))?;
            Ok(PurgeTaskStarted {
                message: record.message,
                task,
            })
        }
    }

    fn start_manual_usage_cleanup_task(
        &self,
        options: ManualUsageCleanupOptions,
        actor_user_id: Option<String>,
    ) -> impl Future<Output = Result<ManualUsageCleanupStarted, ManualUsageCleanupStartError>> + Send
    {
        async move {
            match crate::maintenance::start_manual_usage_cleanup_task(
                Arc::clone(&self.data),
                options,
                actor_user_id,
            )
            .await
            {
                Ok(record) => {
                    let task = serde_json::to_value(&record).map_err(|error| {
                        ManualUsageCleanupStartError::Backend(ContractError::Internal(
                            error.to_string(),
                        ))
                    })?;
                    Ok(ManualUsageCleanupStarted {
                        message: record.message,
                        task,
                    })
                }
                Err(crate::maintenance::ManualUsageCleanupError::AlreadyRunning) => {
                    Err(ManualUsageCleanupStartError::AlreadyRunning)
                }
                Err(crate::maintenance::ManualUsageCleanupError::DataLayer(err)) => {
                    Err(ManualUsageCleanupStartError::Backend(data_layer_error(err)))
                }
            }
        }
    }

    fn preview_manual_usage_cleanup(
        &self,
        options: ManualUsageCleanupOptions,
    ) -> impl Future<Output = Result<aether_admin_system::ManualUsageCleanupPreview, ContractError>> + Send
    {
        async move {
            crate::maintenance::preview_manual_usage_cleanup(&self.data, options)
                .await
                .map_err(data_layer_error)
        }
    }

    // --- reads with test-only or host-local behaviour ---------------------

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

    fn read_cached_usage_counter_health(
        &self,
    ) -> impl Future<Output = Result<UsageCounterHealthSnapshot, ContractError>> + Send {
        async move {
            AppState::read_cached_usage_counter_health(self)
                .await
                .map_err(data_layer_error)
        }
    }

    fn s3_backup_configured(&self) -> impl Future<Output = Result<bool, ContractError>> + Send {
        async move {
            let Ok(mut values) = crate::backup::task::load_s3_backup_config_values(self).await
            else {
                return Ok(false);
            };
            values.insert(
                crate::backup::S3_BACKUP_ENABLED_KEY.to_string(),
                serde_json::json!(true),
            );
            Ok(crate::backup::config::S3BackupConfig::from_json_map(&values).is_ok())
        }
    }

    // --- self-update gating ----------------------------------------------

    fn self_update_supported(&self) -> bool {
        aether_admin_system::update::self_update_supported_for_release_build(
            cfg!(test) || aether_admin_system::update::is_release_build(),
        )
    }

    fn current_self_update_blocker(&self) -> &'static str {
        aether_admin_system::update::current_self_update_blocker_for_release_build(
            cfg!(test) || aether_admin_system::update::is_release_build(),
        )
    }

    fn fetch_admin_system_releases(
        &self,
        force: bool,
    ) -> impl Future<Output = (Vec<AdminSystemUpdateRelease>, Option<String>)> + Send {
        async move {
            if cfg!(test) {
                return (Vec::new(), Some(TEST_RELEASES_NOT_REQUESTED.to_string()));
            }
            aether_admin_system::settings::fetch_admin_system_releases(force).await
        }
    }

    fn fetch_latest_admin_system_release(
        &self,
        force: bool,
    ) -> impl Future<Output = (Option<AdminSystemUpdateRelease>, Option<String>)> + Send {
        async move {
            if cfg!(test) {
                return (None, Some(TEST_RELEASES_NOT_REQUESTED.to_string()));
            }
            aether_admin_system::settings::fetch_latest_admin_system_release(force).await
        }
    }

    // --- import-lock support ---------------------------------------------

    fn runtime_state_handle(&self) -> Arc<RuntimeState> {
        Arc::clone(&self.runtime_state)
    }

    fn local_instance_id(&self) -> &str {
        AppState::local_instance_id(self)
    }

    fn redact_error_debug(&self, error: &dyn std::fmt::Debug) -> String {
        crate::error::redact_error_debug(&format!("{error:?}"))
    }
}

/// The purge names, mapped to the maintenance subsystem's own kinds.
impl From<SystemPurgeTaskKind> for crate::maintenance::AdminCleanupTaskKind {
    fn from(kind: SystemPurgeTaskKind) -> Self {
        match kind {
            SystemPurgeTaskKind::Config => Self::Config,
            SystemPurgeTaskKind::Users => Self::Users,
            SystemPurgeTaskKind::RequestBodies => Self::RequestBodies,
            SystemPurgeTaskKind::Usage => Self::Usage,
            SystemPurgeTaskKind::AuditLogs => Self::AuditLogs,
            SystemPurgeTaskKind::Stats => Self::Stats,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::admin_api::AdminAppState;
    use aether_admin_system::import_lock::{
        execute_admin_system_import_exclusively, release_admin_system_import_lease,
        try_acquire_admin_system_import_lease, AdminSystemImportLockError,
    };
    use aether_runtime_state::RuntimeLockLease;
    use std::time::Duration;

    async fn acquire_admin_system_import_lock(
        state: &AdminAppState<'_>,
    ) -> Result<RuntimeLockLease, crate::ApiError> {
        Ok(try_acquire_admin_system_import_lease(state.app())
            .await
            .map_err(admin_system_import_lock_error_response)?)
    }

    fn admin_system_import_lock_error_response(
        error: AdminSystemImportLockError,
    ) -> crate::ApiError {
        use axum::response::IntoResponse;
        use serde_json::json;
        let response = match error {
            AdminSystemImportLockError::Conflict => (
                axum::http::StatusCode::CONFLICT,
                axum::Json(json!({
                    "detail": "已有系统数据导入正在执行，请等待当前导入完成后再试"
                })),
            )
                .into_response(),
            AdminSystemImportLockError::Unavailable => (
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                axum::Json(json!({ "detail": "系统数据导入服务暂时不可用" })),
            )
                .into_response(),
            AdminSystemImportLockError::Lost => (
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                axum::Json(json!({
                    "detail": "系统数据导入锁已丢失，操作已停止；可能存在部分已提交变更，请检查运行状态后重试"
                })),
            )
                .into_response(),
        };
        crate::ApiError::from(response)
    }

    #[tokio::test]
    async fn admin_system_import_lock_serializes_and_releases_imports() {
        let app = crate::AppState::new().expect("app state should build");
        let state = AdminAppState::new(&app);

        let first = acquire_admin_system_import_lock(&state)
            .await
            .expect("first import should acquire the lock");
        let conflict = acquire_admin_system_import_lock(&state)
            .await
            .expect_err("concurrent import must be rejected");
        assert_eq!(conflict.status(), axum::http::StatusCode::CONFLICT);

        release_admin_system_import_lease(state.app(), &first).await;
        let second = acquire_admin_system_import_lock(&state)
            .await
            .expect("lock should be reusable after release");
        release_admin_system_import_lease(state.app(), &second).await;
    }

    #[tokio::test]
    async fn completed_admin_system_import_releases_lease_for_reuse() {
        let app = crate::AppState::new().expect("app state should build");

        let result = execute_admin_system_import_exclusively(&app, async { 42_u8 })
            .await
            .expect("import should complete");
        assert_eq!(result, 42);

        let lease = try_acquire_admin_system_import_lease(&app)
            .await
            .expect("completed import should release its lease");
        release_admin_system_import_lease(&app, &lease).await;
    }

    #[tokio::test]
    async fn cancelled_admin_system_import_releases_lease_without_waiting_for_ttl() {
        let app = crate::AppState::new().expect("app state should build");
        let task_app = app.clone();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            execute_admin_system_import_exclusively(&task_app, async move {
                let _ = started_tx.send(());
                std::future::pending::<()>().await;
            })
            .await
        });
        started_rx
            .await
            .expect("operation should start after acquiring the lease");

        task.abort();
        let _ = task.await;

        let lease = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                match try_acquire_admin_system_import_lease(&app).await {
                    Ok(lease) => break lease,
                    Err(AdminSystemImportLockError::Conflict) => tokio::task::yield_now().await,
                    Err(error) => panic!("unexpected lock acquisition error: {error:?}"),
                }
            }
        })
        .await
        .expect("cancelled import should release its lease promptly");
        release_admin_system_import_lease(&app, &lease).await;
    }

    #[test]
    fn update_capability_omits_internal_paths_and_dynamic_commands() {
        let app = crate::AppState::new().expect("app state should build");
        let payload = aether_admin_system::update::build_admin_system_update_capability_payload(
            &AdminAppState::new(&app),
        );

        for field in ["install_root", "base_dir", "data_dir", "logs_dir"] {
            assert!(payload.get(field).is_none(), "capability exposed {field}");
        }
        if let Some(command) = payload
            .get("docker_update_command")
            .and_then(serde_json::Value::as_str)
        {
            assert_eq!(command, "./update.sh");
        }
    }
}
