use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use aether_data::{
    postgres_activity_group_metric_samples, postgres_activity_group_unavailable_metric_samples,
    postgres_observability_metric_samples, postgres_observability_unavailable_metric_samples,
};
use aether_data_contracts::repository::proxy_nodes::{
    ProxyNodeManualCreateMutation, ProxyNodeManualUpdateMutation, ProxyNodeTrafficMutation,
    StoredProxyNode,
};
use aether_data_contracts::repository::usage::UsageCounterHealthSnapshot;
use aether_gateway_frontdoor::{http_connection_metric_samples, HttpConnectionBudget};
use aether_gateway_maintenance_core::{
    merge_usage_counter_health_snapshots, usage_counter_exact_health_metric_samples,
    usage_counter_pending_health_metric_samples_with_timeout,
};
use aether_http::{apply_http_client_config, HttpClientConfig};
use aether_runtime::{
    service_up_sample, AdmissionPermit, ConcurrencyGate, ConcurrencySnapshot, MetricKind,
    MetricLabel, MetricSample,
};
use aether_runtime_state::{
    redis_runtime_metric_samples, MemoryRuntimeStateConfig, RuntimeQueueStore, RuntimeState,
};
use aether_scheduler_core::PROVIDER_KEY_RPM_WINDOW_SECS;
use aether_task_runtime::task_supervisor_metric_samples;
use aether_usage_runtime::{
    usage_queue_health_metric_samples_with_timeout, usage_runtime_metric_samples,
};
use dashmap::DashMap;
use tokio::sync::{Mutex as TokioMutex, RwLock as TokioRwLock};
use tracing::warn;

use super::app::METRIC_SNAPSHOT_TTL;
use super::{
    AppState, FrontdoorCorsConfig, FrontdoorRuntimeGuardConfig, LocalExecutionRuntimeMissDiagnostic,
};

use super::super::cache::{
    AuthApiKeyLastUsedCache, AuthContextCache, AuthSnapshotCache, DashboardResponseCache,
    JsonValueCache, OverviewTotalCache, SchedulerAffinityCache, SchedulerAffinitySnapshotEntry,
    SchedulerAffinityTarget, SystemConfigCache, ValueCache,
};
use super::super::data::{GatewayDataConfig, GatewayDataState};
use super::super::fallback_metrics;
use super::super::fallback_metrics::{GatewayFallbackMetricKind, GatewayFallbackReason};
use super::super::model_fetch::spawn_model_fetch_worker;
use super::super::rate_limit::{FrontdoorUserRpmConfig, FrontdoorUserRpmLimiter};
use super::super::request_candidate_queue::{
    RequestCandidateQueueConfig, RequestCandidateQueueRuntime,
};
use super::super::router::RequestAdmissionError;
use super::super::{control::GatewayControlDecision, error::GatewayError};
use super::super::{provider_transport, usage};

use crate::cli_client_profile::{spawn_worker as spawn_cli_client_profile_worker, CLI_PROFILES};
use crate::maintenance::spawn_account_self_check_worker;
use crate::maintenance::spawn_audit_cleanup_worker;
use crate::maintenance::spawn_db_maintenance_worker;
use crate::maintenance::spawn_fixed_provider_reconciliation_task;
use crate::maintenance::spawn_gemini_file_mapping_cleanup_worker;
use crate::maintenance::spawn_oauth_token_refresh_worker;
use crate::maintenance::spawn_pending_cleanup_worker;
use crate::maintenance::spawn_pool_monitor_worker;
use crate::maintenance::spawn_pool_quota_probe_worker;
use crate::maintenance::spawn_pool_score_rebuild_worker;
use crate::maintenance::spawn_provider_checkin_worker;
use crate::maintenance::spawn_provider_quota_alert_worker;
use crate::maintenance::spawn_request_candidate_cleanup_worker;
use crate::maintenance::spawn_stats_aggregation_worker;
use crate::maintenance::spawn_stats_hourly_aggregation_worker;
use crate::maintenance::spawn_usage_cleanup_worker;
use crate::maintenance::spawn_usage_counter_flush_worker;
use crate::maintenance::spawn_wallet_daily_usage_aggregation_worker;

const SYSTEM_CONFIG_CACHE_TTL: Duration = Duration::from_secs(30);
// Requests may use a stale value after the fresh window until the entry reaches
// five minutes of total age. Direct database edits that bypass AppState
// invalidation can therefore take at most this bounded interval to appear.
const SYSTEM_CONFIG_CACHE_MAX_STALENESS: Duration = Duration::from_secs(5 * 60);
const SCHEDULER_AFFECTING_SYSTEM_CONFIG_KEYS: &[&str] = &["enable_format_conversion"];
const AUTH_AFFECTING_SYSTEM_CONFIG_KEYS: &[&str] = &[
    crate::constants::DEFAULT_USER_GROUP_CONFIG_KEY,
    crate::constants::ANTIGRAVITY_BEARER_BRIDGE_CONFIG_KEY,
];
const FRONTDOOR_RPM_AFFECTING_SYSTEM_CONFIG_KEYS: &[&str] = &["rate_limit_per_minute"];
const CHAT_PII_REDACTION_SYSTEM_CONFIG_PREFIX: &str = "module.chat_pii_redaction.";
const METRIC_SNAPSHOT_REFRESH_TIMEOUT: Duration = Duration::from_secs(4);
const METRIC_SNAPSHOT_PREWARM_TIMEOUT: Duration = Duration::from_secs(12);
// Dependency collection runs behind the stale-while-revalidate snapshot and on the isolated
// background pool, so this budget does not extend the HTTP scrape latency. Keep enough headroom
// for a short executor or host scheduling pause at the 10k-stream fan-in point while remaining
// below the outer snapshot refresh deadline.
const POSTGRES_OBSERVABILITY_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const POSTGRES_ACTIVITY_GROUP_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const POSTGRES_ACTIVITY_GROUP_METRICS_LIMIT: i64 = 8;
const REDIS_RUNTIME_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const USAGE_QUEUE_HEALTH_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const USAGE_COUNTER_HEALTH_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const USAGE_COUNTER_EXACT_HEALTH_METRICS_TIMEOUT: Duration = Duration::from_secs(10);
const USAGE_COUNTER_EXACT_HEALTH_METRICS_TTL: Duration = Duration::from_secs(5 * 60);
const USAGE_COUNTER_EXACT_HEALTH_METRICS_MAX_STALENESS: Duration = Duration::from_secs(10 * 60);
const USAGE_COUNTER_EXACT_HEALTH_METRICS_RETRY_BACKOFF: Duration = Duration::from_secs(5);

#[cfg(test)]
const ADMIN_USAGE_AGGREGATE_INVALID_INPUT_DETAIL: &str =
    "usage aggregate import payload is invalid";

#[cfg(test)]
fn admin_usage_aggregate_import_error(detail: String) -> GatewayError {
    // Import validation errors can include source row IDs, table names, and
    // adapter-specific details. Keep those details in process memory only;
    // the public/admin response receives a stable client-safe message.
    warn!(
        event_name = "admin_usage_aggregate_import_rejected",
        error_length = detail.len(),
        "usage aggregate import input was rejected"
    );
    GatewayError::Client {
        status: http::StatusCode::BAD_REQUEST,
        message: ADMIN_USAGE_AGGREGATE_INVALID_INPUT_DETAIL.to_string(),
    }
}

fn system_config_key_affects_scheduler(key: &str) -> bool {
    let key = key.trim();
    SCHEDULER_AFFECTING_SYSTEM_CONFIG_KEYS.contains(&key)
}

fn system_config_key_affects_auth(key: &str) -> bool {
    let key = key.trim();
    AUTH_AFFECTING_SYSTEM_CONFIG_KEYS.contains(&key)
}

fn system_config_key_affects_frontdoor_rpm(key: &str) -> bool {
    let key = key.trim();
    FRONTDOOR_RPM_AFFECTING_SYSTEM_CONFIG_KEYS.contains(&key)
}

fn system_config_key_affects_chat_pii_redaction(key: &str) -> bool {
    key.trim()
        .starts_with(CHAT_PII_REDACTION_SYSTEM_CONFIG_PREFIX)
}

fn system_config_key_affects_provider_transport_snapshot(key: &str) -> bool {
    key.trim() == "enable_format_conversion"
}

/// Bridges the gateway's request-scoped diagnostics into the data layer.
///
/// The data crate calls [`aether_gateway_data::observe_db_operation`], which
/// delegates here through the process-wide hook; this implementation is the one
/// that actually knows about the task local.
pub struct GatewayDbOperationObserver;

impl aether_gateway_data::DbOperationObserver for GatewayDbOperationObserver {
    fn record_pool_summary(&self, pool_summary: aether_data::DatabasePoolSummary) {
        aether_request_diagnostics::record_db_pool_summary(pool_summary);
    }

    fn record_timing_ms(&self, operation: &'static str, elapsed_ms: u64) {
        aether_request_diagnostics::record_db_timing_ms(operation, elapsed_ms);
    }
}

impl AppState {
    pub async fn prewarm_client_profiles(&self) -> Vec<(&'static str, Result<String, String>)> {
        futures_util::future::join_all(CLI_PROFILES.iter().map(|spec| async move {
            (
                spec.client_name(),
                crate::cli_client_profile::prewarm(spec, self.runtime_state()).await,
            )
        }))
        .await
    }

    pub fn spawn_client_profile_cache_sync(&self) -> crate::ClientProfileSyncGuard {
        crate::cli_client_profile::spawn_cache_sync(self.clone())
    }

    pub async fn prewarm_chat_pii_redaction_runtime_config(&self) -> Result<bool, String> {
        crate::privacy::read_chat_pii_redaction_runtime_config(self)
            .await
            .map(|config| config.enabled)
            .map_err(|err| format!("{err:?}"))
    }

    fn usage_worker_queue_for(
        runtime_state: &Arc<RuntimeState>,
    ) -> Option<Arc<dyn RuntimeQueueStore>> {
        let queue: Arc<dyn RuntimeQueueStore> = runtime_state.clone();
        Some(queue)
    }

    fn spawn_scheduler_affinity_runtime_write(
        &self,
        cache_key: &str,
        target: &SchedulerAffinityTarget,
        ttl: Duration,
        epoch: u64,
    ) {
        // One coalescing writer instead of a detached read-modify-write per request:
        // per-request tasks lost increments to each other and put an unbounded
        // number of KV round trips on the runtime store.
        let now_unix_secs = chrono::Utc::now().timestamp().max(0) as u64;
        super::scheduler_affinity_writer::enqueue(
            self.runtime_state.clone(),
            self.scheduler_affinity_epoch.clone(),
            cache_key,
            target,
            ttl,
            epoch,
            now_unix_secs,
        );
    }

    #[cfg(any(test, feature = "testkit"))]
    pub(crate) fn replace_data_state(&mut self, data: Arc<GatewayDataState>) {
        self.data = Arc::new(
            (*data)
                .clone()
                .with_usage_worker_queue(Self::usage_worker_queue_for(&self.runtime_state)),
        );
        self.replace_foreground_data_state(data);
        crate::audit::configure_global_audit_writer(self.data.audit_log_writer());
    }
    fn replace_foreground_data_state(&mut self, data: Arc<GatewayDataState>) {
        self.overview_total_cache = Arc::new(OverviewTotalCache::default());
        self.clear_provider_transport_snapshot_cache();
        self.invalidate_scheduler_affinity_cache();
        self.invalidate_auth_context_cache();
        self.candidate_resolved_page_cache.clear();
        self.system_config_cache.invalidate_all();
        self.frontdoor_user_rpm.clear_system_default_cache();
        let data = Arc::new(
            (*data)
                .clone()
                .with_usage_worker_queue(Self::usage_worker_queue_for(&self.runtime_state)),
        );
        self.candidate_page_cache.clear();
        self.candidate_resolved_page_cache.clear();
        self.data = data;
        self.configure_request_candidate_queue_from_env();
    }

    pub fn new() -> Result<Self, reqwest::Error> {
        aether_gateway_data::install_db_operation_observer(std::sync::Arc::new(
            GatewayDbOperationObserver,
        ));
        Self::build(None)
    }

    #[cfg(test)]
    pub(crate) fn with_execution_runtime_override_base_url(
        mut self,
        execution_runtime_override_base_url: impl Into<String>,
    ) -> Self {
        self.execution_runtime_override_base_url = Some(
            execution_runtime_override_base_url
                .into()
                .trim_end_matches('/')
                .to_string(),
        )
        .filter(|value| !value.is_empty());
        self
    }

    fn build(_execution_runtime_override_base_url: Option<String>) -> Result<Self, reqwest::Error> {
        let runtime_state = Arc::new(RuntimeState::memory(MemoryRuntimeStateConfig::default()));
        let data = Arc::new(
            GatewayDataState::disabled()
                .with_usage_worker_queue(Self::usage_worker_queue_for(&runtime_state)),
        );
        let client = apply_http_client_config(
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none()),
            &HttpClientConfig {
                connect_timeout_ms: Some(10_000),
                request_timeout_ms: Some(300_000),
                http2_adaptive_window: true,
                ..HttpClientConfig::default()
            },
        )
        .build()?;
        let frontdoor_runtime_guards = Arc::new(FrontdoorRuntimeGuardConfig::from_env());
        Ok(Self {
            #[cfg(test)]
            execution_runtime_override_base_url: _execution_runtime_override_base_url
                .map(|value| value.trim_end_matches('/').to_string())
                .filter(|value| !value.is_empty()),
            #[cfg(test)]
            execution_runtime_sync_override: None,
            data: Arc::clone(&data),
            admin_routes: Default::default(),
            public_support_routes: Default::default(),
            ai_public_routes: Default::default(),
            instance_id: Arc::from(crate::state::resolve_gateway_instance_id()),
            runtime_state: runtime_state.clone(),
            usage_runtime: Arc::new(usage::UsageRuntime::disabled()),
            body_file_store: None,
            request_activity: Arc::new(crate::request_activity::RequestActivity::default()),
            execution_activity: Arc::new(crate::execution_activity::ExecutionActivity::default()),
            frontdoor_runtime_guards: Arc::clone(&frontdoor_runtime_guards),
            request_body_buffer_budget: Arc::new(tokio::sync::Semaphore::new(
                frontdoor_runtime_guards.request_body_buffer_budget_permits,
            )),
            http_connection_budget: None,
            request_gate: None,
            websocket_connection_gate: None,
            auth_snapshot_load_gate: frontdoor_runtime_guards
                .auth_snapshot_load_gate_limit
                .map(|limit| Arc::new(ConcurrencyGate::new("gateway_auth_snapshot_load", limit))),
            candidate_planning_gate: frontdoor_runtime_guards
                .candidate_planning_gate_limit
                .map(|limit| Arc::new(ConcurrencyGate::new("gateway_candidate_planning", limit))),
            upstream_execution_gate: frontdoor_runtime_guards
                .upstream_execution_gate_limit
                .map(|limit| Arc::new(ConcurrencyGate::new("gateway_upstream_execution", limit))),
            upstream_target_admission: Arc::new(
                crate::upstream_admission::UpstreamTargetAdmission::new(
                    frontdoor_runtime_guards.upstream_target_gate_limit,
                    frontdoor_runtime_guards.internal_gate_queue_budget,
                ),
            ),
            client,
            auth_context_cache: Arc::new(AuthContextCache::default()),
            auth_snapshot_cache: Arc::new(AuthSnapshotCache::default()),
            admin_security_blacklist_cache: Arc::new(ValueCache::default()),
            admin_security_whitelist_cache: Arc::new(ValueCache::default()),
            user_model_capability_settings_cache: Arc::new(JsonValueCache::default()),
            user_feature_settings_cache: Arc::new(JsonValueCache::default()),
            auth_api_key_force_capabilities_cache: Arc::new(JsonValueCache::default()),
            auth_api_key_feature_settings_cache: Arc::new(JsonValueCache::default()),
            auth_daily_quota_availability_cache: Arc::new(ValueCache::default()),
            auth_plan_usage_policy_cache: Arc::new(ValueCache::default()),
            auth_wallet_snapshot_cache: Arc::new(ValueCache::default()),
            auth_request_cost_upper_bound_cache: Arc::new(ValueCache::default()),
            provider_quota_snapshot_cache: Arc::new(ValueCache::default()),
            user_groups_for_user_cache: Arc::new(ValueCache::default()),
            routing_group_selection_cache: Arc::new(ValueCache::default()),
            auth_api_key_last_used_cache: Arc::new(AuthApiKeyLastUsedCache::default()),
            oauth_refresh: Arc::new(provider_transport::LocalOAuthRefreshCoordinator::new()),
            scheduler_affinity_cache: Arc::new(SchedulerAffinityCache::default()),
            scheduler_affinity_epoch: Arc::new(AtomicU64::new(0)),
            dashboard_response_cache: Arc::new(DashboardResponseCache::default()),
            overview_total_cache: Arc::new(OverviewTotalCache::default()),
            system_config_cache: Arc::new(SystemConfigCache::default()),
            endpoint_response_header_rules_cache: Arc::new(JsonValueCache::default()),
            candidate_page_cache: Arc::new(crate::cache::ValueCache::with_observer(
                aether_cache::CacheObserver::new()
                    .on_hit(crate::cache::record_candidate_page_cache_hit)
                    .on_miss(crate::cache::record_candidate_page_cache_miss)
                    .on_load(crate::cache::record_candidate_page_cache_load)
                    .on_follower_wait(crate::cache::record_candidate_page_cache_follower_wait),
            )),
            candidate_resolved_page_cache: Arc::new(crate::cache::ValueCache::with_observer(
                aether_cache::CacheObserver::new()
                    .on_hit(crate::cache::record_candidate_page_resolve_cache_hit)
                    .on_miss(crate::cache::record_candidate_page_resolve_cache_miss)
                    .on_load(crate::cache::record_candidate_page_resolve_cache_load)
                    .on_follower_wait(
                        crate::cache::record_candidate_page_resolve_cache_follower_wait,
                    ),
            )),
            chat_pii_redaction_runtime_config_cache:
                crate::privacy::new_chat_pii_redaction_runtime_config_cache(),
            fallback_metrics: Arc::new(fallback_metrics::GatewayFallbackMetrics::default()),
            usage_counter_flush_metrics: Arc::new(
                crate::maintenance::UsageCounterFlushRuntimeMetrics::default(),
            ),
            task_supervisor_metrics: crate::task_runtime::TaskSupervisorMetrics::default(),
            process_resource_monitor: Arc::new(
                crate::process_metrics::GatewayProcessResourceMonitor::new(),
            ),
            metric_snapshot: Arc::new(TokioRwLock::new(None)),
            metric_snapshot_refresh: Arc::new(TokioMutex::new(())),
            usage_counter_exact_health_metric_snapshot: Arc::new(TokioRwLock::new(None)),
            usage_counter_exact_health_metric_last_attempt: Arc::new(StdMutex::new(None)),
            usage_counter_exact_health_metric_refresh: Arc::new(TokioMutex::new(())),
            request_candidate_queue: None,
            frontdoor_cors: None,
            frontdoor_user_rpm: Arc::new(FrontdoorUserRpmLimiter::new(
                FrontdoorUserRpmConfig::default(),
            )),
            provider_transport_snapshot_cache: Arc::new(
                crate::state::ProviderTransportSnapshotCache::new(),
            ),
            provider_key_rpm_resets: Arc::new(StdMutex::new(HashMap::new())),
            local_execution_runtime_miss_diagnostics: Arc::new(DashMap::new()),
            admin_monitoring_error_stats_reset_at: Arc::new(StdMutex::new(None)),
            provider_delete_tasks: Arc::new(StdMutex::new(HashMap::new())),
            pool_quota_probe_replenish: Arc::new(
                crate::maintenance::PoolQuotaProbeReplenishCoordinator::default(),
            ),
            #[cfg(test)]
            turnstile_siteverify_url_override: None,
            #[cfg(test)]
            turnstile_siteverify_timeout_override: None,
            #[cfg(test)]
            provider_oauth_state_store: None,
            #[cfg(test)]
            provider_oauth_device_session_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            provider_oauth_batch_task_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_session_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_email_verification_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_email_delivery_store: Some(Arc::new(StdMutex::new(Vec::new()))),
            #[cfg(test)]
            auth_user_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_user_model_capability_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_wallet_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_wallet_adjustment_error_for_tests: None,
            #[cfg(test)]
            auth_wallet_lookup_error_for_tests: None,
            #[cfg(test)]
            auth_wallet_batch_store_for_tests: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_wallet_batch_operation_lock_for_tests: Arc::new(TokioMutex::new(())),
            #[cfg(test)]
            auth_wallet_batch_failure_record_error_for_tests: None,
            #[cfg(test)]
            admin_wallet_payment_order_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_payment_callback_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_wallet_transaction_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_wallet_refund_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_billing_rule_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_billing_collector_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_security_blacklist_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_security_whitelist_store: Some(Arc::new(StdMutex::new(
                std::collections::BTreeSet::new(),
            ))),
            #[cfg(test)]
            admin_monitoring_cache_affinity_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_monitoring_redis_key_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            provider_oauth_token_url_overrides: Arc::new(StdMutex::new(HashMap::new())),
        })
    }

    pub const fn execution_runtime_configured(&self) -> bool {
        true
    }

    #[cfg(test)]
    pub(crate) fn execution_runtime_override_base_url(&self) -> Option<&str> {
        self.execution_runtime_override_base_url.as_deref()
    }

    pub fn with_data_config(
        mut self,
        config: GatewayDataConfig,
    ) -> Result<Self, aether_data::DataLayerError> {
        let auth_load_limit = database_bounded_auth_load_limit(
            self.frontdoor_runtime_guards.auth_snapshot_load_gate_limit,
            config.database().map(|database| database.max_connections),
        );
        self.auth_snapshot_load_gate = auth_load_limit
            .map(|limit| Arc::new(ConcurrencyGate::new("gateway_auth_snapshot_load", limit)));
        let data = Arc::new(GatewayDataState::from_config(config)?);
        {
            let state = self.clone();
            aether_usage_runtime::configure_body_file_store_switch_disabler(Arc::new(move || {
                let state = state.clone();
                Box::pin(async move {
                    state
                        .data
                        .upsert_system_config_value(
                            "body_file_store_enabled",
                            &serde_json::json!(false),
                            None,
                        )
                        .await
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                })
            }));
        }
        self.data = Arc::new(
            (*data)
                .clone()
                .with_usage_worker_queue(Self::usage_worker_queue_for(&self.runtime_state)),
        );
        self.replace_foreground_data_state(data);
        crate::audit::configure_global_audit_writer(self.data.audit_log_writer());
        Ok(self)
    }

    /// Override the instance id that identifies this gateway process in
    /// background-task ownership, locks and distributed leases.
    /// Installs the route dispatchers the proxy pipeline hands requests to.
    ///
    /// Called from `build_router_with_state`, the single place where the router
    /// (and therefore every test that goes through it) is assembled. Handlers
    /// invoked directly in tests keep `None` and fall through to proxy handling.
    pub(crate) fn with_route_dispatchers(mut self) -> Self {
        let app = Arc::new(self.clone());
        self.admin_routes
            .install(Arc::new(crate::route_dispatch::GatewayAdminRoutes {
                app: Arc::clone(&app),
            }));
        self.public_support_routes.install(Arc::new(
            crate::route_dispatch::GatewayPublicSupportRoutes {
                app: Arc::clone(&app),
            },
        ));
        self.ai_public_routes
            .install(Arc::new(crate::route_dispatch::GatewayAiPublicRoutes {
                app,
            }));
        self
    }

    pub fn with_instance_id(mut self, instance_id: impl Into<String>) -> Self {
        self.instance_id = Arc::from(instance_id.into());
        self
    }

    pub(crate) fn local_instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn with_usage_runtime_config(
        mut self,
        config: usage::UsageRuntimeConfig,
    ) -> Result<Self, aether_data::DataLayerError> {
        let mut runtime = usage::UsageRuntime::new(config)?;
        if let Some(store) = self.body_file_store.clone() {
            runtime = runtime.with_body_file_store(store);
        }
        self.usage_runtime = Arc::new(runtime);
        Ok(self)
    }

    pub async fn run_database_migrations(&self) -> Result<bool, sqlx::migrate::MigrateError> {
        self.data.run_database_migrations().await
    }

    pub async fn run_database_backfills(&self) -> Result<bool, sqlx::migrate::MigrateError> {
        self.data.run_database_backfills().await
    }

    pub async fn pending_database_migrations(
        &self,
    ) -> Result<
        Option<Vec<aether_data::lifecycle::migrate::PendingMigrationInfo>>,
        sqlx::migrate::MigrateError,
    > {
        self.data.pending_database_migrations().await
    }

    pub async fn prepare_database_for_startup(
        &self,
    ) -> Result<
        Option<Vec<aether_data::lifecycle::migrate::PendingMigrationInfo>>,
        sqlx::migrate::MigrateError,
    > {
        self.data.prepare_database_for_startup().await
    }

    pub async fn warm_database_pools(&self) -> Result<(), aether_data::DataLayerError> {
        self.data.warm_database_pool().await?;
        Ok(())
    }

    pub async fn pending_database_backfills(
        &self,
    ) -> Result<
        Option<Vec<aether_data::lifecycle::backfill::PendingBackfillInfo>>,
        sqlx::migrate::MigrateError,
    > {
        self.data.pending_database_backfills().await
    }

    pub fn with_http_connection_budget(mut self, budget: Arc<HttpConnectionBudget>) -> Self {
        self.http_connection_budget = Some(budget);
        self
    }

    pub fn with_request_concurrency_limit(mut self, limit: usize) -> Self {
        let limit = limit.max(1);
        self.request_gate = Some(Arc::new(ConcurrencyGate::new("gateway_requests", limit)));
        if self.websocket_connection_gate.is_none() {
            self.websocket_connection_gate = Some(Arc::new(ConcurrencyGate::new(
                "gateway_websocket_connections",
                limit,
            )));
        }
        self
    }

    pub fn with_websocket_connection_limit(mut self, limit: usize) -> Self {
        self.websocket_connection_gate = Some(Arc::new(ConcurrencyGate::new(
            "gateway_websocket_connections",
            limit.max(1),
        )));
        self
    }

    pub fn with_runtime_state(mut self, runtime_state: Arc<RuntimeState>) -> Self {
        if !Arc::ptr_eq(&self.runtime_state, &runtime_state) {
            self.pool_quota_probe_replenish =
                Arc::new(crate::maintenance::PoolQuotaProbeReplenishCoordinator::default());
        }
        self.runtime_state = runtime_state;
        self.admin_security_blacklist_cache.clear();
        self.admin_security_whitelist_cache.clear();
        self.data = Arc::new(
            (*self.data)
                .clone()
                .with_usage_worker_queue(Self::usage_worker_queue_for(&self.runtime_state)),
        );
        self.data = Arc::new(
            (*self.data)
                .clone()
                .with_usage_worker_queue(Self::usage_worker_queue_for(&self.runtime_state)),
        );
        self
    }

    fn configure_request_candidate_queue_from_env(&mut self) {
        let config = RequestCandidateQueueConfig::from_env();
        self.request_candidate_queue = if config.async_enabled() {
            if tokio::runtime::Handle::try_current().is_err() {
                warn!(
                    event_name = "request_candidate_async_queue_unavailable",
                    log_type = "ops",
                    "request candidate async queue requested outside a Tokio runtime; falling back to sync persistence"
                );
                None
            } else {
                self.request_candidate_queue_data_state()
                    .request_candidate_writer()
                    .map(|writer| RequestCandidateQueueRuntime::spawn(writer, config))
            }
        } else {
            None
        };
    }

    fn request_candidate_queue_data_state(&self) -> &Arc<GatewayDataState> {
        &self.data
    }

    /// Route lifecycle writes away from foreground traffic when an isolated
    /// background pool is configured. With shared pools this returns the same
    /// state as the foreground path, preserving existing behavior.
    pub(crate) fn usage_lifecycle_data_state(&self) -> &Arc<GatewayDataState> {
        &self.data
    }

    /// The usage lifecycle view of the data layer, narrowed to the trait the
    /// usage runtime actually needs.
    ///
    /// Callers that only record usage events should take this instead of
    /// [`Self::usage_lifecycle_data_state`]: it keeps the whole repository
    /// surface out of the HTTP layers (notably the proxy/websocket tree).
    pub(crate) fn usage_runtime_access(&self) -> Arc<dyn aether_usage_runtime::UsageRuntimeAccess> {
        self.data.clone()
    }

    pub fn with_frontdoor_cors_config(mut self, config: FrontdoorCorsConfig) -> Self {
        self.frontdoor_cors = Some(Arc::new(config));
        self
    }

    pub fn with_frontdoor_user_rpm_config(mut self, config: FrontdoorUserRpmConfig) -> Self {
        self.frontdoor_user_rpm = Arc::new(FrontdoorUserRpmLimiter::new(config));
        self
    }

    pub fn has_data_backends(&self) -> bool {
        self.data.has_backends()
    }

    pub(crate) fn has_auth_api_key_reader(&self) -> bool {
        self.data.has_auth_api_key_reader()
    }

    pub(crate) fn frontdoor_cors(&self) -> Option<Arc<FrontdoorCorsConfig>> {
        self.frontdoor_cors.clone()
    }

    pub(crate) fn frontdoor_user_rpm(&self) -> Arc<FrontdoorUserRpmLimiter> {
        Arc::clone(&self.frontdoor_user_rpm)
    }

    pub(crate) fn mark_provider_key_rpm_reset(&self, key_id: &str, now_unix_secs: u64) {
        let mut resets = self
            .provider_key_rpm_resets
            .lock()
            .expect("provider key rpm reset cache should lock");
        let min_kept = now_unix_secs.saturating_sub(PROVIDER_KEY_RPM_WINDOW_SECS);
        resets.retain(|_, reset_at| *reset_at >= min_kept);
        resets.insert(key_id.to_string(), now_unix_secs);
    }

    pub(crate) fn provider_key_rpm_reset_at(
        &self,
        key_id: &str,
        now_unix_secs: u64,
    ) -> Option<u64> {
        let mut resets = self
            .provider_key_rpm_resets
            .lock()
            .expect("provider key rpm reset cache should lock");
        let min_kept = now_unix_secs.saturating_sub(PROVIDER_KEY_RPM_WINDOW_SECS);
        resets.retain(|_, reset_at| *reset_at >= min_kept);
        resets.get(key_id).copied()
    }

    pub(crate) fn admin_monitoring_error_stats_reset_at(&self) -> Option<u64> {
        *self
            .admin_monitoring_error_stats_reset_at
            .lock()
            .expect("admin monitoring error stats reset cache should lock")
    }

    pub(crate) fn mark_admin_monitoring_error_stats_reset(&self, now_unix_secs: u64) {
        let mut reset_at = self
            .admin_monitoring_error_stats_reset_at
            .lock()
            .expect("admin monitoring error stats reset cache should lock");
        *reset_at = Some(now_unix_secs);
    }

    pub(crate) async fn read_system_config_json_value(
        &self,
        key: &str,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        let value = self
            .read_system_config_json_value_with_cache_windows(
                key,
                SYSTEM_CONFIG_CACHE_TTL,
                SYSTEM_CONFIG_CACHE_MAX_STALENESS,
            )
            .await?;
        Ok(value)
    }

    pub(crate) async fn read_system_config_json_value_strong(
        &self,
        key: &str,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        let value = self
            .data
            .find_system_config_value_strong(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        Ok(value)
    }

    pub(crate) async fn compare_and_set_system_config_string_value(
        &self,
        key: &str,
        expected: &str,
        replacement: &str,
    ) -> Result<bool, GatewayError> {
        let result = self
            .data
            .compare_and_set_system_config_string_value(key, expected, replacement)
            .await;
        self.system_config_cache.invalidate(key);
        result.map_err(|err| GatewayError::Internal(err.to_string()))
    }

    async fn read_system_config_json_value_with_cache_windows(
        &self,
        key: &str,
        fresh_ttl: Duration,
        max_staleness: Duration,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        let max_staleness = max_staleness.max(fresh_ttl);
        let data = Arc::clone(&self.data);
        let cache_key = key.to_string();
        let load = |data: Arc<GatewayDataState>, key: String| async move {
            data.find_system_config_value(&key)
                .await
                .map_err(|err| GatewayError::Internal(err.to_string()))
        };
        self.system_config_cache
            .get_or_load(
                cache_key.clone(),
                fresh_ttl,
                max_staleness,
                {
                    let data = Arc::clone(&data);
                    let cache_key = cache_key.clone();
                    move || load(data, cache_key)
                },
                move || load(data, cache_key),
            )
            .await
    }

    pub(crate) async fn upsert_system_config_json_value(
        &self,
        key: &str,
        value: &serde_json::Value,
        description: Option<&str>,
    ) -> Result<serde_json::Value, GatewayError> {
        let value = self
            .data
            .upsert_system_config_value(key, value, description)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        self.remember_system_config_write(key, Some(value.clone()));
        Ok(value)
    }

    pub(crate) async fn list_system_config_entries(
        &self,
    ) -> Result<Vec<crate::data::state::StoredSystemConfigEntry>, GatewayError> {
        self.data
            .list_system_config_entries()
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn upsert_system_config_entry(
        &self,
        key: &str,
        value: &serde_json::Value,
        description: Option<&str>,
    ) -> Result<crate::data::state::StoredSystemConfigEntry, GatewayError> {
        let entry = self
            .data
            .upsert_system_config_entry(key, value, description)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        self.remember_system_config_write(entry.key.as_str(), Some(entry.value.clone()));
        Ok(entry)
    }

    pub(crate) async fn delete_system_config_value(&self, key: &str) -> Result<bool, GatewayError> {
        let deleted = self
            .data
            .delete_system_config_value(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        self.system_config_cache
            .publish(key.to_string(), None, SYSTEM_CONFIG_CACHE_MAX_STALENESS);
        if deleted && system_config_key_affects_scheduler(key) {
            self.invalidate_scheduler_affinity_cache();
        }
        if deleted && system_config_key_affects_auth(key) {
            self.invalidate_auth_context_cache();
        }
        if deleted && system_config_key_affects_frontdoor_rpm(key) {
            self.frontdoor_user_rpm.clear_system_default_cache();
        }
        if deleted && system_config_key_affects_chat_pii_redaction(key) {
            crate::privacy::clear_chat_pii_redaction_runtime_config_cache(
                &self.chat_pii_redaction_runtime_config_cache,
            );
        }
        if deleted && system_config_key_affects_provider_transport_snapshot(key) {
            self.clear_provider_transport_snapshot_cache();
        }
        Ok(deleted)
    }

    pub(crate) fn invalidate_provider_routing_caches(&self) {
        self.data.clear_minimal_candidate_selection_cache();
        self.data.clear_routing_group_cache();
        self.data.clear_provider_catalog_cache();
        self.endpoint_response_header_rules_cache.clear();
        self.auth_request_cost_upper_bound_cache.clear();
        self.routing_group_selection_cache.clear();
        self.candidate_page_cache.clear();
        self.candidate_resolved_page_cache.clear();
        self.clear_provider_transport_snapshot_cache();
        self.invalidate_scheduler_affinity_cache();
    }

    pub(crate) fn invalidate_provider_health_routing_caches(&self) {
        self.data.clear_minimal_candidate_selection_cache();
        self.data.clear_provider_catalog_cache();
        self.candidate_page_cache.clear();
        self.candidate_resolved_page_cache.clear();
        // Transport snapshots contain static provider/endpoint/key configuration,
        // including `is_active`, but not runtime health, circuit-breaker, or
        // adaptive projections. Keeping them avoids a global three-query transport
        // reload after every runtime health feedback write.
    }

    pub(crate) fn invalidate_provider_runtime_state_caches(&self) {
        self.data.clear_minimal_candidate_selection_cache();
        self.data.clear_provider_catalog_cache();
    }

    pub(crate) fn invalidate_provider_transport_runtime_state_caches(&self) {
        self.invalidate_provider_runtime_state_caches();
        self.clear_provider_transport_snapshot_cache();
    }

    pub(crate) fn invalidate_auth_context_cache(&self) {
        // The data-layer reader has its own 30s read-through snapshot cache;
        // clear it together with the request-level auth caches so a key or
        // wallet mutation is visible immediately when refresh-on-hit is off.
        self.data.clear_auth_api_key_read_cache();
        self.auth_context_cache.invalidate_all();
        self.auth_snapshot_cache.clear();
        self.user_model_capability_settings_cache.clear();
        self.user_feature_settings_cache.clear();
        self.auth_api_key_force_capabilities_cache.clear();
        self.auth_api_key_feature_settings_cache.clear();
        self.auth_daily_quota_availability_cache.clear();
        self.auth_plan_usage_policy_cache.clear();
        self.auth_wallet_snapshot_cache.clear();
        self.auth_request_cost_upper_bound_cache.clear();
        self.provider_quota_snapshot_cache.clear();
        self.user_groups_for_user_cache.clear();
        self.routing_group_selection_cache.clear();
        self.candidate_page_cache.clear();
        self.candidate_resolved_page_cache.clear();
    }

    pub(super) fn remember_system_config_write(&self, key: &str, value: Option<serde_json::Value>) {
        self.system_config_cache
            .publish(key.to_string(), value, SYSTEM_CONFIG_CACHE_MAX_STALENESS);
        if system_config_key_affects_scheduler(key) {
            self.invalidate_scheduler_affinity_cache();
        }
        if system_config_key_affects_auth(key) {
            self.invalidate_auth_context_cache();
        }
        if system_config_key_affects_frontdoor_rpm(key) {
            self.frontdoor_user_rpm.clear_system_default_cache();
        }
        if system_config_key_affects_chat_pii_redaction(key) {
            crate::privacy::clear_chat_pii_redaction_runtime_config_cache(
                &self.chat_pii_redaction_runtime_config_cache,
            );
        }
        if system_config_key_affects_provider_transport_snapshot(key) {
            self.clear_provider_transport_snapshot_cache();
        }
    }

    pub(crate) async fn purge_admin_system_data(
        &self,
        target: aether_data_contracts::repository::system::AdminSystemPurgeTarget,
    ) -> Result<aether_data_contracts::repository::system::AdminSystemPurgeSummary, GatewayError>
    {
        let summary = self
            .data
            .purge_admin_system_data(target)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if matches!(
            target,
            aether_data_contracts::repository::system::AdminSystemPurgeTarget::Config
                | aether_data_contracts::repository::system::AdminSystemPurgeTarget::Users
                | aether_data_contracts::repository::system::AdminSystemPurgeTarget::Usage
                | aether_data_contracts::repository::system::AdminSystemPurgeTarget::Stats
        ) {
            self.system_config_cache.invalidate_all();
            self.invalidate_provider_routing_caches();
        }
        Ok(summary)
    }

    pub(crate) async fn run_admin_system_cleanup_once(
        &self,
    ) -> Result<crate::maintenance::AdminSystemCleanupSummary, GatewayError> {
        crate::maintenance::run_admin_system_cleanup_once(&self.data)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn find_proxy_node(
        &self,
        node_id: &str,
    ) -> Result<Option<StoredProxyNode>, GatewayError> {
        self.data
            .find_proxy_node(node_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn list_proxy_nodes(&self) -> Result<Vec<StoredProxyNode>, GatewayError> {
        self.data
            .list_proxy_nodes()
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn create_manual_proxy_node(
        &self,
        mutation: &ProxyNodeManualCreateMutation,
    ) -> Result<Option<StoredProxyNode>, GatewayError> {
        let mut protected = mutation.clone();
        let node_id = mutation
            .node_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        protected.node_id = Some(node_id.clone());
        if let Some(password) = mutation.proxy_password.as_deref() {
            protected.proxy_password = Some(self.protect_proxy_node_password(&node_id, password)?);
        }
        self.data
            .create_manual_proxy_node(&protected)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn update_manual_proxy_node(
        &self,
        mutation: &ProxyNodeManualUpdateMutation,
    ) -> Result<Option<StoredProxyNode>, GatewayError> {
        let Some(existing) = self.find_proxy_node(&mutation.node_id).await? else {
            return Ok(None);
        };
        let mut protected = mutation.clone();
        protected.node_id = existing.id.clone();
        if let Some(password) = mutation.proxy_password.as_deref() {
            protected.proxy_password =
                Some(self.protect_proxy_node_password(&existing.id, password)?);
        }
        self.data
            .update_manual_proxy_node(&protected)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn record_proxy_node_traffic(
        &self,
        mutation: &ProxyNodeTrafficMutation,
    ) -> Result<bool, GatewayError> {
        self.data
            .record_proxy_node_traffic(mutation)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) fn request_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.request_gate.as_ref().map(|gate| gate.snapshot())
    }

    pub(crate) fn websocket_connection_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.websocket_connection_gate
            .as_ref()
            .map(|gate| gate.snapshot())
    }

    pub(crate) fn auth_snapshot_load_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.auth_snapshot_load_gate
            .as_ref()
            .map(|gate| gate.snapshot())
    }

    pub(crate) fn candidate_planning_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.candidate_planning_gate
            .as_ref()
            .map(|gate| gate.snapshot())
    }

    pub(crate) fn upstream_execution_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.upstream_execution_gate
            .as_ref()
            .map(|gate| gate.snapshot())
    }

    pub(crate) async fn metric_samples(&self) -> Vec<MetricSample> {
        let now = std::time::Instant::now();
        let snapshot = self.metric_snapshot.read().await.clone();
        let needs_refresh = snapshot.as_ref().is_none_or(|(created_at, _)| {
            now.saturating_duration_since(*created_at) >= METRIC_SNAPSHOT_TTL
        });
        if needs_refresh {
            self.spawn_metric_snapshot_refresh();
        }
        snapshot
            .map(|(_, samples)| samples)
            .unwrap_or_else(|| vec![service_up_sample("aether-gateway")])
    }

    pub async fn prewarm_metric_snapshot(&self) -> bool {
        self.prewarm_metric_snapshot_with_exact_refresh(
            self.refresh_usage_counter_exact_health_metric_snapshot(),
        )
        .await
    }

    async fn prewarm_metric_snapshot_with_exact_refresh<F>(&self, exact_refresh: F) -> bool
    where
        F: std::future::Future<Output = Result<(), aether_data::DataLayerError>>,
    {
        match tokio::time::timeout(METRIC_SNAPSHOT_PREWARM_TIMEOUT, async {
            let _refresh_guard = self.metric_snapshot_refresh.lock().await;
            let _exact_health_guard = self.usage_counter_exact_health_metric_refresh.lock().await;
            let exact_refresh_result = exact_refresh.await;
            self.collect_and_store_metric_snapshot().await;
            exact_refresh_result
        })
        .await
        {
            Ok(Ok(())) => true,
            Ok(Err(_)) => false,
            Err(_) => {
                warn!(
                    timeout_ms = METRIC_SNAPSHOT_PREWARM_TIMEOUT.as_millis() as u64,
                    "gateway metric snapshot prewarm timed out; startup will continue"
                );
                false
            }
        }
    }

    fn spawn_metric_snapshot_refresh(&self) {
        let Ok(refresh_guard) = Arc::clone(&self.metric_snapshot_refresh).try_lock_owned() else {
            return;
        };
        let state = self.clone();
        tokio::spawn(async move {
            let _refresh_guard = refresh_guard;
            let now = std::time::Instant::now();
            if state
                .metric_snapshot
                .read()
                .await
                .as_ref()
                .is_some_and(|(created_at, _)| {
                    now.saturating_duration_since(*created_at) < METRIC_SNAPSHOT_TTL
                })
            {
                return;
            }
            if tokio::time::timeout(
                METRIC_SNAPSHOT_REFRESH_TIMEOUT,
                state.collect_and_store_metric_snapshot(),
            )
            .await
            .is_err()
            {
                warn!(
                    timeout_ms = METRIC_SNAPSHOT_REFRESH_TIMEOUT.as_millis() as u64,
                    "gateway metric snapshot background refresh timed out; retaining stale snapshot"
                );
            }
        });
    }

    async fn collect_and_store_metric_snapshot(&self) {
        let samples = self.collect_metric_samples().await;
        *self.metric_snapshot.write().await = Some((std::time::Instant::now(), samples));
    }

    fn mark_usage_counter_exact_health_metric_attempt(&self) {
        *self
            .usage_counter_exact_health_metric_last_attempt
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(std::time::Instant::now());
    }

    fn usage_counter_exact_health_metric_refresh_is_due(
        &self,
        snapshot_created_at: Option<std::time::Instant>,
    ) -> bool {
        let now = std::time::Instant::now();
        if snapshot_created_at.is_some_and(|created_at| {
            now.saturating_duration_since(created_at) < USAGE_COUNTER_EXACT_HEALTH_METRICS_TTL
        }) {
            return false;
        }
        let last_attempt = *self
            .usage_counter_exact_health_metric_last_attempt
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        last_attempt.is_none_or(|last_attempt| {
            now.saturating_duration_since(last_attempt)
                >= USAGE_COUNTER_EXACT_HEALTH_METRICS_RETRY_BACKOFF
        })
    }

    fn spawn_usage_counter_exact_health_metric_refresh(
        &self,
        snapshot_created_at: Option<std::time::Instant>,
    ) {
        if !self.usage_counter_exact_health_metric_refresh_is_due(snapshot_created_at) {
            return;
        }
        let Ok(refresh_guard) =
            Arc::clone(&self.usage_counter_exact_health_metric_refresh).try_lock_owned()
        else {
            return;
        };
        self.mark_usage_counter_exact_health_metric_attempt();
        let state = self.clone();
        tokio::spawn(async move {
            let _refresh_guard = refresh_guard;
            let _ = state
                .refresh_usage_counter_exact_health_metric_snapshot()
                .await;
        });
    }

    async fn refresh_usage_counter_exact_health_metric_snapshot(
        &self,
    ) -> Result<(), aether_data::DataLayerError> {
        match tokio::time::timeout(
            USAGE_COUNTER_EXACT_HEALTH_METRICS_TIMEOUT,
            self.data.read_usage_counter_health(),
        )
        .await
        {
            Ok(Ok(snapshot)) => {
                *self
                    .usage_counter_exact_health_metric_snapshot
                    .write()
                    .await = Some((std::time::Instant::now(), snapshot));
                Ok(())
            }
            Ok(Err(err)) => {
                warn!(
                    error = %err,
                    "usage counter exact health metric refresh failed; retaining cached exact metrics"
                );
                Err(err)
            }
            Err(_) => {
                warn!(
                    timeout_ms = USAGE_COUNTER_EXACT_HEALTH_METRICS_TIMEOUT.as_millis() as u64,
                    "usage counter exact health metric refresh timed out; retaining cached exact metrics"
                );
                Err(aether_data::DataLayerError::TimedOut(
                    "usage counter exact health snapshot refresh".to_string(),
                ))
            }
        }
    }

    pub(crate) async fn read_cached_usage_counter_health(
        &self,
    ) -> Result<UsageCounterHealthSnapshot, aether_data::DataLayerError> {
        let mut cached = self
            .usage_counter_exact_health_metric_snapshot
            .read()
            .await
            .clone();
        let now = std::time::Instant::now();
        let mut exact = cached.as_ref().and_then(|(created_at, snapshot)| {
            (now.saturating_duration_since(*created_at)
                <= USAGE_COUNTER_EXACT_HEALTH_METRICS_MAX_STALENESS)
                .then(|| snapshot.clone())
        });
        if exact.is_some() {
            let snapshot_created_at = cached.as_ref().map(|(created_at, _)| *created_at);
            if self.usage_counter_exact_health_metric_refresh_is_due(snapshot_created_at) {
                self.spawn_usage_counter_exact_health_metric_refresh(snapshot_created_at);
            }
        } else {
            let _refresh_guard = self.usage_counter_exact_health_metric_refresh.lock().await;
            cached = self
                .usage_counter_exact_health_metric_snapshot
                .read()
                .await
                .clone();
            let now = std::time::Instant::now();
            exact = cached.as_ref().and_then(|(created_at, snapshot)| {
                (now.saturating_duration_since(*created_at)
                    <= USAGE_COUNTER_EXACT_HEALTH_METRICS_MAX_STALENESS)
                    .then(|| snapshot.clone())
            });
            if exact.is_none() {
                let snapshot_created_at = cached.as_ref().map(|(created_at, _)| *created_at);
                if !self.usage_counter_exact_health_metric_refresh_is_due(snapshot_created_at) {
                    return Err(aether_data::DataLayerError::TimedOut(
                        "usage counter exact health snapshot is unavailable or too stale after a recent refresh attempt"
                            .to_string(),
                    ));
                }
                self.mark_usage_counter_exact_health_metric_attempt();
                self.refresh_usage_counter_exact_health_metric_snapshot()
                    .await?;
                exact = self
                    .usage_counter_exact_health_metric_snapshot
                    .read()
                    .await
                    .as_ref()
                    .map(|(_, snapshot)| snapshot.clone());
            }
        }

        let exact = exact.ok_or_else(|| {
            aether_data::DataLayerError::UnexpectedValue(
                "usage counter exact health refresh completed without a snapshot".to_string(),
            )
        })?;
        let pending = tokio::time::timeout(
            USAGE_COUNTER_HEALTH_METRICS_TIMEOUT,
            self.data.read_usage_counter_pending_health(),
        )
        .await
        .map_err(|_| {
            aether_data::DataLayerError::TimedOut(
                "usage counter pending health snapshot refresh".to_string(),
            )
        })??;
        Ok(merge_usage_counter_health_snapshots(pending, exact))
    }

    async fn usage_counter_exact_health_metric_samples(&self) -> Vec<MetricSample> {
        let snapshot = self
            .usage_counter_exact_health_metric_snapshot
            .read()
            .await
            .clone();
        let snapshot_created_at = snapshot.as_ref().map(|(created_at, _)| *created_at);
        if self.usage_counter_exact_health_metric_refresh_is_due(snapshot_created_at) {
            self.spawn_usage_counter_exact_health_metric_refresh(snapshot_created_at);
        }
        snapshot
            .as_ref()
            .map(|(created_at, snapshot)| {
                usage_counter_exact_health_metric_samples(
                    snapshot,
                    std::time::Instant::now()
                        .saturating_duration_since(*created_at)
                        .as_secs(),
                )
            })
            .unwrap_or_else(|| {
                vec![MetricSample::new(
                    "usage_counter_exact_health_unavailable",
                    "Whether the low-frequency exact usage counter health snapshot is unavailable.",
                    MetricKind::Gauge,
                    1,
                )]
            })
    }

    async fn collect_metric_samples(&self) -> Vec<MetricSample> {
        let mut samples = vec![service_up_sample("aether-gateway")];
        let request_body_buffer_budget_bytes = self
            .frontdoor_runtime_guards
            .request_body_buffer_budget_bytes;
        let request_body_buffer_available_bytes = self
            .request_body_buffer_budget
            .available_permits()
            .saturating_mul(super::REQUEST_BODY_BUFFER_PERMIT_BYTES)
            .min(request_body_buffer_budget_bytes);
        samples.extend([
            MetricSample::new(
                "request_body_buffer_budget_bytes",
                "Configured weighted request body buffering budget in bytes.",
                MetricKind::Gauge,
                u64::try_from(request_body_buffer_budget_bytes).unwrap_or(u64::MAX),
            ),
            MetricSample::new(
                "request_body_buffer_available_bytes",
                "Currently available weighted request body buffering budget in bytes.",
                MetricKind::Gauge,
                u64::try_from(request_body_buffer_available_bytes).unwrap_or(u64::MAX),
            ),
            MetricSample::new(
                "request_body_buffer_in_use_bytes",
                "Currently reserved weighted request body buffering budget in bytes.",
                MetricKind::Gauge,
                u64::try_from(
                    request_body_buffer_budget_bytes
                        .saturating_sub(request_body_buffer_available_bytes),
                )
                .unwrap_or(u64::MAX),
            ),
        ]);
        if let Some(budget) = &self.http_connection_budget {
            samples.extend(http_connection_metric_samples(&budget.snapshot()));
        }
        if let Some(snapshot) = self.request_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_requests"));
        }
        if let Some(snapshot) = self.websocket_connection_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_websocket_connections"));
        }
        if let Some(snapshot) = self.auth_snapshot_load_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_auth_snapshot_load"));
        }
        if let Some(snapshot) = self.candidate_planning_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_candidate_planning"));
        }
        if let Some(snapshot) = self.upstream_execution_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_upstream_execution"));
        }
        if let Some(summary) = self.data.database_pool_summary() {
            samples.extend(database_pool_metric_samples(&summary));
        }
        let postgres_observability_metrics = async {
            match tokio::time::timeout(
                POSTGRES_OBSERVABILITY_METRICS_TIMEOUT,
                self.data.postgres_observability_snapshot(),
            )
            .await
            {
                Ok(Ok(snapshot)) => postgres_observability_metric_samples(snapshot.as_ref()),
                Ok(Err(_)) | Err(_) => postgres_observability_unavailable_metric_samples(),
            }
        };
        let postgres_activity_group_metrics = async {
            match tokio::time::timeout(
                POSTGRES_ACTIVITY_GROUP_METRICS_TIMEOUT,
                self.data
                    .postgres_activity_groups(POSTGRES_ACTIVITY_GROUP_METRICS_LIMIT),
            )
            .await
            {
                Ok(Ok(groups)) => postgres_activity_group_metric_samples(&groups),
                Ok(Err(_)) | Err(_) => postgres_activity_group_unavailable_metric_samples(),
            }
        };
        let redis_runtime_metrics = async {
            match tokio::time::timeout(
                REDIS_RUNTIME_METRICS_TIMEOUT,
                self.runtime_state.redis_diagnostics(),
            )
            .await
            {
                Ok(Ok(snapshot)) => redis_runtime_metric_samples(snapshot.as_ref(), false),
                Ok(Err(_)) | Err(_) => {
                    redis_runtime_metric_samples(None, self.runtime_state.is_redis())
                }
            }
        };
        let usage_queue_health_metrics = usage_queue_health_metric_samples_with_timeout(
            USAGE_QUEUE_HEALTH_METRICS_TIMEOUT,
            self.usage_runtime.queue_health_snapshot(self.data.as_ref()),
        );
        let usage_counter_pending_health_metrics =
            usage_counter_pending_health_metric_samples_with_timeout(
                USAGE_COUNTER_HEALTH_METRICS_TIMEOUT,
                self.data.read_usage_counter_pending_health(),
                crate::clock::current_unix_secs(),
            );
        let (
            postgres_observability_metrics,
            postgres_activity_group_metrics,
            redis_runtime_metrics,
            usage_queue_health_metrics,
            usage_counter_pending_health_metrics,
        ) = tokio::join!(
            postgres_observability_metrics,
            postgres_activity_group_metrics,
            redis_runtime_metrics,
            usage_queue_health_metrics,
            usage_counter_pending_health_metrics,
        );
        samples.extend(postgres_observability_metrics);
        samples.extend(postgres_activity_group_metrics);
        samples.extend(redis_runtime_metrics);
        samples.extend(usage_queue_health_metrics);
        samples.extend(usage_counter_pending_health_metrics);
        if let Some(queue) = self.request_candidate_queue.as_ref() {
            samples.extend(queue.metric_samples());
        }
        samples.extend(usage_runtime_metric_samples(
            &self.usage_runtime.metrics_snapshot(),
        ));
        samples.extend(self.usage_counter_exact_health_metric_samples().await);
        samples.extend(self.usage_counter_flush_metrics.metric_samples());
        samples.extend(task_supervisor_metric_samples(
            &self.task_supervisor_metrics.snapshot(),
        ));
        samples.extend(crate::tokio_metrics::gateway_tokio_runtime_metric_samples());
        samples.extend(aether_runtime::logging_metric_samples());
        samples.extend(
            crate::execution_runtime::transport::direct_reqwest_client_cache_metric_samples(),
        );
        samples.extend(self.upstream_target_admission.metric_samples());
        let probe_replenish = self.pool_quota_probe_replenish.snapshot();
        samples.extend([
            MetricSample::new(
                "pool_quota_probe_replenish_provider_capacity",
                "Maximum providers with an active local request-triggered probe task.",
                MetricKind::Gauge,
                probe_replenish.capacity as u64,
            ),
            MetricSample::new(
                "pool_quota_probe_replenish_active_providers",
                "Providers with an active local request-triggered probe task.",
                MetricKind::Gauge,
                probe_replenish.active as u64,
            ),
            MetricSample::new(
                "pool_quota_probe_replenish_started_total",
                "Local request-triggered provider probe tasks admitted.",
                MetricKind::Counter,
                probe_replenish.started_total,
            ),
            MetricSample::new(
                "pool_quota_probe_replenish_coalesced_total",
                "Request triggers merged into an existing local provider probe task.",
                MetricKind::Counter,
                probe_replenish.coalesced_total,
            ),
            MetricSample::new(
                "pool_quota_probe_replenish_capacity_rejected_total",
                "Request-triggered probe tasks skipped because the local provider limit was reached.",
                MetricKind::Counter,
                probe_replenish.capacity_rejected_total,
            ),
        ]);
        samples.extend(crate::cache::candidate_page_cache_metric_samples());
        samples.extend(crate::stage_metrics::gateway_stage_metric_samples());
        samples.extend(self.fallback_metrics.metric_samples());
        samples.extend(self.process_resource_monitor.metric_samples());
        samples.extend(crate::allocator_metrics::gateway_allocator_metric_samples());
        samples
    }

    pub(crate) fn record_fallback_metric(
        &self,
        kind: GatewayFallbackMetricKind,
        decision: Option<&GatewayControlDecision>,
        plan_kind: Option<&str>,
        execution_path: Option<&str>,
        reason: GatewayFallbackReason,
    ) {
        self.fallback_metrics
            .record(kind, decision, plan_kind, execution_path, reason);
    }

    pub(crate) fn clear_local_execution_runtime_miss_diagnostic(&self, trace_id: &str) {
        self.local_execution_runtime_miss_diagnostics
            .remove(trace_id);
    }

    pub(crate) fn set_local_execution_runtime_miss_diagnostic(
        &self,
        trace_id: &str,
        diagnostic: LocalExecutionRuntimeMissDiagnostic,
    ) {
        if self
            .local_execution_runtime_miss_diagnostics
            .get(trace_id)
            .is_some_and(|existing| {
                should_preserve_runtime_miss_diagnostic(existing.value(), &diagnostic)
            })
        {
            return;
        }
        self.local_execution_runtime_miss_diagnostics
            .insert(trace_id.to_string(), diagnostic);
    }

    pub(crate) fn mutate_local_execution_runtime_miss_diagnostic<F>(
        &self,
        trace_id: &str,
        mutate: F,
    ) where
        F: FnOnce(&mut LocalExecutionRuntimeMissDiagnostic),
    {
        if let Some(mut diagnostic) = self
            .local_execution_runtime_miss_diagnostics
            .get_mut(trace_id)
        {
            mutate(&mut diagnostic);
        }
    }

    pub(crate) fn local_execution_runtime_miss_diagnostic_has_candidate_signal(
        &self,
        trace_id: &str,
    ) -> bool {
        self.local_execution_runtime_miss_diagnostics
            .get(trace_id)
            .is_some_and(|diagnostic| {
                runtime_miss_diagnostic_has_candidate_signal(diagnostic.value())
            })
    }

    pub(crate) fn take_local_execution_runtime_miss_diagnostic(
        &self,
        trace_id: &str,
    ) -> Option<LocalExecutionRuntimeMissDiagnostic> {
        self.local_execution_runtime_miss_diagnostics
            .remove(trace_id)
            .map(|(_, diagnostic)| diagnostic)
    }

    pub(crate) async fn try_acquire_request_permit(
        &self,
    ) -> Result<Option<AdmissionPermit>, RequestAdmissionError> {
        let local = self
            .request_gate
            .as_ref()
            .map(|gate| gate.try_acquire())
            .transpose()
            .map_err(RequestAdmissionError::Local)?;
        Ok(AdmissionPermit::from_parts::<
            aether_runtime_state::RuntimeSemaphorePermit,
        >(local, None))
    }

    pub(crate) async fn try_acquire_websocket_connection_permit(
        &self,
    ) -> Result<Option<AdmissionPermit>, RequestAdmissionError> {
        let local = self
            .websocket_connection_gate
            .as_ref()
            .map(|gate| gate.try_acquire())
            .transpose()
            .map_err(RequestAdmissionError::Local)?;
        Ok(AdmissionPermit::from_parts::<
            aether_runtime_state::RuntimeSemaphorePermit,
        >(local, None))
    }

    pub fn has_auth_api_key_data_reader(&self) -> bool {
        self.data.has_auth_api_key_reader()
    }

    pub fn has_gemini_file_mapping_data_reader(&self) -> bool {
        self.data.has_gemini_file_mapping_reader()
    }

    pub fn runtime_state(&self) -> &RuntimeState {
        self.runtime_state.as_ref()
    }

    pub(crate) async fn runtime_kv_setex(
        &self,
        key: &str,
        value: &str,
        ttl_seconds: u64,
    ) -> Result<(), GatewayError> {
        self.runtime_state
            .kv_set(
                key,
                value.to_string(),
                Some(Duration::from_secs(ttl_seconds)),
            )
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn runtime_kv_get(&self, key: &str) -> Result<Option<String>, GatewayError> {
        self.runtime_state
            .kv_get(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn runtime_kv_getdel(
        &self,
        key: &str,
    ) -> Result<Option<String>, GatewayError> {
        self.runtime_state
            .kv_take(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) fn remove_scheduler_affinity_cache_entry(&self, cache_key: &str) -> bool {
        self.scheduler_affinity_cache.remove(cache_key).is_some()
    }

    pub(crate) fn scheduler_affinity_epoch(&self) -> u64 {
        self.scheduler_affinity_epoch.load(Ordering::Acquire)
    }

    pub(crate) fn invalidate_scheduler_affinity_cache(&self) -> u64 {
        let next_epoch = self
            .scheduler_affinity_epoch
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);
        self.scheduler_affinity_cache.clear();
        self.candidate_page_cache.clear();
        self.candidate_resolved_page_cache.clear();
        next_epoch
    }

    pub(crate) fn read_scheduler_affinity_target(
        &self,
        cache_key: &str,
        ttl: Duration,
    ) -> Option<SchedulerAffinityTarget> {
        self.scheduler_affinity_cache.get_fresh_for_epoch(
            cache_key,
            ttl,
            self.scheduler_affinity_epoch(),
        )
    }

    #[cfg(test)]
    pub(crate) fn remember_scheduler_affinity_target(
        &self,
        cache_key: &str,
        target: SchedulerAffinityTarget,
        ttl: Duration,
    ) {
        let epoch = self.scheduler_affinity_epoch();
        self.remember_scheduler_affinity_target_for_epoch(cache_key, target, ttl, Some(epoch));
    }

    pub(crate) fn remember_scheduler_affinity_target_for_epoch(
        &self,
        cache_key: &str,
        target: SchedulerAffinityTarget,
        ttl: Duration,
        expected_epoch: Option<u64>,
    ) -> bool {
        let epoch = expected_epoch.unwrap_or_else(|| self.scheduler_affinity_epoch());
        if self.scheduler_affinity_epoch() != epoch {
            return false;
        }
        self.spawn_scheduler_affinity_runtime_write(cache_key, &target, ttl, epoch);
        self.scheduler_affinity_cache
            .insert_for_epoch(cache_key.to_string(), target, ttl, epoch);
        true
    }

    pub(crate) fn list_scheduler_affinity_entries(
        &self,
        ttl: Duration,
    ) -> Vec<SchedulerAffinitySnapshotEntry> {
        self.scheduler_affinity_cache
            .fresh_entries_for_epoch(ttl, self.scheduler_affinity_epoch())
    }

    pub fn with_body_file_store_path(
        mut self,
        path: impl Into<std::path::PathBuf>,
    ) -> std::io::Result<Self> {
        let path = path.into();
        if !path.is_absolute() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "AETHER_GATEWAY_BODY_FILE_STORE_PATH must be an absolute path",
            ));
        }
        std::fs::create_dir_all(&path)?;
        let probe = path.join(format!(".aether-body-store-probe-{}", uuid::Uuid::new_v4()));
        std::fs::write(&probe, b"")?;
        std::fs::remove_file(&probe)?;
        let store = Arc::new(aether_body_store::BodyFileStore::new(path));
        aether_body_store::configure_global(Some(Arc::clone(&store)));
        self.body_file_store = Some(store);
        Ok(self)
    }

    /// Fails startup when the admin switch is on but the process has no body
    /// file store path. The admin API also refuses to enable the switch in that
    /// state; this catches a value written directly to the system config.
    pub async fn validate_body_file_store_config(&self) -> std::io::Result<()> {
        if self.body_file_store.is_some() {
            return Ok(());
        }
        let enabled = self
            .data
            .find_system_config_value("body_file_store_enabled")
            .await
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if enabled {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "body_file_store_enabled is on but AETHER_GATEWAY_BODY_FILE_STORE_PATH is not configured",
            ));
        }
        Ok(())
    }

    fn background_worker_state(&self) -> Self {
        let mut state = self.clone();
        state.data = self.data.clone();
        state
    }

    pub async fn shutdown_usage_runtime(
        &self,
        timeout: Duration,
    ) -> Result<(), aether_data_contracts::DataLayerError> {
        tokio::time::timeout(timeout, async {
            let local_queue = self.runtime_state.is_memory().then(|| {
                let queue: Arc<dyn RuntimeQueueStore> = self.runtime_state.clone();
                queue
            });
            self.usage_runtime
                .shutdown_with_local_queue(timeout, local_queue)
                .await?;
            while self
                .request_candidate_queue
                .as_ref()
                .is_some_and(|queue| queue.pending_writes() != 0)
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Ok(())
        })
        .await
        .map_err(|_| {
            aether_data_contracts::DataLayerError::TimedOut(
                "gateway usage or candidate persistence did not drain before shutdown deadline"
                    .to_string(),
            )
        })?
    }

    pub fn spawn_background_tasks(&self) -> crate::task_runtime::TaskSupervisor {
        let background_state = self.background_worker_state();
        let mut supervisor =
            crate::task_runtime::TaskSupervisor::with_metrics(self.task_supervisor_metrics.clone());
        let record_boot = |task_key: &'static str| {
            if !background_state.has_background_task_data_writer() {
                return;
            }
            let Some(definition) = crate::task_runtime::task_definition(task_key) else {
                return;
            };
            std::mem::drop(crate::task_runtime::spawn_record_worker_boot(
                background_state.clone(),
                task_key,
                crate::task_runtime::background_task_kind(definition.kind),
                definition.trigger,
            ));
        };

        if let Some(handle) = self
            .usage_runtime
            .spawn_worker_supervisor(background_state.data.clone())
        {
            supervisor.supervise_handle(crate::task_runtime::TASK_KEY_USAGE_QUEUE_WORKER, handle);
            record_boot(crate::task_runtime::TASK_KEY_USAGE_QUEUE_WORKER);
        }

        if let Some(handle) = spawn_fixed_provider_reconciliation_task(background_state.clone()) {
            // This is a bounded startup reconciliation, not a long-running worker. Dropping a
            // Tokio JoinHandle detaches it; supervising it as a worker would incorrectly count
            // its successful completion as an unexpected background-task exit.
            std::mem::drop(handle);
        }

        let mut supervise_worker =
            |task_key: &'static str, handle: Option<tokio::task::JoinHandle<()>>| {
                if let Some(handle) = handle {
                    supervisor.supervise_handle(task_key, handle);
                    record_boot(task_key);
                }
            };

        supervise_worker(
            crate::task_runtime::TASK_KEY_USAGE_COUNTER_FLUSH,
            spawn_usage_counter_flush_worker(
                background_state.clone(),
                self.usage_counter_flush_metrics.clone(),
            ),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_PROVIDER_QUOTA_RESET,
            crate::wallet_runtime::spawn_provider_quota_reset_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_AUDIT_CLEANUP,
            spawn_audit_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_DB_MAINTENANCE,
            spawn_db_maintenance_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_WALLET_DAILY_USAGE_AGG,
            spawn_wallet_daily_usage_aggregation_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_STATS_DAILY_AGG,
            spawn_stats_aggregation_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_USAGE_CLEANUP,
            spawn_usage_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_POOL_MONITOR,
            spawn_pool_monitor_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_ACCOUNT_SELF_CHECK,
            spawn_account_self_check_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_POOL_SCORE_REBUILD,
            spawn_pool_score_rebuild_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_POOL_QUOTA_PROBE,
            spawn_pool_quota_probe_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_STATS_HOURLY_AGG,
            spawn_stats_hourly_aggregation_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_PENDING_CLEANUP,
            spawn_pending_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_PROVIDER_CHECKIN,
            spawn_provider_checkin_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_PROVIDER_QUOTA_ALERT,
            spawn_provider_quota_alert_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_OAUTH_TOKEN_REFRESH,
            spawn_oauth_token_refresh_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_REQUEST_CANDIDATE_CLEANUP,
            spawn_request_candidate_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_GEMINI_FILES_CLEANUP,
            spawn_gemini_file_mapping_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_MODEL_FETCH_WORKER,
            spawn_model_fetch_worker(background_state.clone()),
        );
        for spec in CLI_PROFILES {
            supervise_worker(
                spec.task_key(),
                Some(spawn_cli_client_profile_worker(
                    spec,
                    background_state.clone(),
                )),
            );
        }
        supervise_worker(
            crate::backup::worker::S3_BACKUP_WORKER_TASK_KEY,
            crate::backup::worker::spawn_s3_backup_worker(background_state.clone()),
        );

        supervisor
    }
}

fn database_bounded_auth_load_limit(
    configured_limit: Option<usize>,
    database_max_connections: Option<u32>,
) -> Option<usize> {
    configured_limit.map(|configured_limit| {
        let Some(database_max_connections) = database_max_connections else {
            return configured_limit.max(1);
        };
        let database_limit = (database_max_connections as usize / 2).max(1);
        configured_limit.max(1).min(database_limit)
    })
}

fn database_pool_metric_samples(summary: &aether_data::DatabasePoolSummary) -> Vec<MetricSample> {
    let labels = vec![MetricLabel::new("driver", "postgres")];
    let usage_basis_points = if summary.usage_rate.is_finite() && summary.usage_rate > 0.0 {
        (summary.usage_rate * 100.0).round() as u64
    } else {
        0
    };
    let under_maintenance_pressure =
        GatewayDataState::database_pool_summary_under_maintenance_pressure(summary);

    vec![
        MetricSample::new(
            "usage_counter_exact_health_unavailable",
            "Whether the low-frequency exact usage counter health snapshot is unavailable.",
            MetricKind::Gauge,
            0,
        ),
        MetricSample::new(
            "database_pool_checked_out_connections",
            "Number of database connections currently checked out from the gateway pool.",
            MetricKind::Gauge,
            summary.checked_out as u64,
        )
        .with_labels(labels.clone()),
        MetricSample::new(
            "database_pool_idle_connections",
            "Number of idle database connections currently available in the gateway pool.",
            MetricKind::Gauge,
            summary.idle as u64,
        )
        .with_labels(labels.clone()),
        MetricSample::new(
            "database_pool_size_connections",
            "Current number of database connections opened by the gateway pool.",
            MetricKind::Gauge,
            summary.pool_size as u64,
        )
        .with_labels(labels.clone()),
        MetricSample::new(
            "database_pool_max_connections",
            "Configured maximum number of database connections for the gateway pool.",
            MetricKind::Gauge,
            summary.max_connections as u64,
        )
        .with_labels(labels.clone()),
        MetricSample::new(
            "database_pool_usage_basis_points",
            "Database pool usage rate in basis points, where 10000 means 100 percent.",
            MetricKind::Gauge,
            usage_basis_points,
        )
        .with_labels(labels.clone()),
        MetricSample::new(
            "database_pool_idle_reserve_connections",
            "Idle database connections reserved for foreground traffic before maintenance defers.",
            MetricKind::Gauge,
            GatewayDataState::maintenance_pool_idle_reserve(summary) as u64,
        )
        .with_labels(labels.clone()),
        MetricSample::new(
            "database_pool_under_maintenance_pressure",
            "Whether maintenance workers should currently defer for foreground database pool capacity.",
            MetricKind::Gauge,
            u64::from(under_maintenance_pressure),
        )
        .with_labels(labels),
    ]
}

fn should_preserve_runtime_miss_diagnostic(
    existing: &LocalExecutionRuntimeMissDiagnostic,
    next: &LocalExecutionRuntimeMissDiagnostic,
) -> bool {
    runtime_miss_diagnostic_has_candidate_signal(existing)
        && !runtime_miss_diagnostic_has_candidate_signal(next)
}

fn runtime_miss_diagnostic_has_candidate_signal(
    diagnostic: &LocalExecutionRuntimeMissDiagnostic,
) -> bool {
    diagnostic.candidate_count.unwrap_or(0) > 0
        || diagnostic.skipped_candidate_count.unwrap_or(0) > 0
        || !diagnostic.skip_reasons.is_empty()
}

#[cfg(test)]
#[path = "core/tests.rs"]
mod tests;
