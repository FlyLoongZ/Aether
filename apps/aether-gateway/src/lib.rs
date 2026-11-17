#![recursion_limit = "256"]

mod admin_api;
mod ai_serving;
mod allocator_metrics;
mod api;
mod audit;
mod auth;
mod background_tasks_boot;
mod backup;
mod bark_push;
mod cache;
mod candidate_selection;
mod cli_client_profile;
mod client_session_affinity;
mod clock;
mod constants;
mod control;
mod data;
mod dispatch;
mod email_delivery;
mod error;
mod execution_activity;
mod execution_runtime;
mod executor;
mod fallback_metrics;
mod frontdoor_loop_guard;
mod handlers;
mod headers;
mod image_capabilities;
mod important_notification;
mod local_auth_token;
mod log_ids;
mod maintenance;
mod management_token_auth;
pub(crate) mod middleware;
mod model_fetch;
mod oauth;
mod orchestration;
mod plan_usage_policy;
mod privacy;
mod process_metrics;
mod provider_key_auth;
mod provider_pool_demand;
pub(crate) use aether_provider_transport as provider_transport;
#[cfg(test)]
pub(crate) mod provider_oauth;
mod rate_limit;
// `RequestActivity` and the request wrapper are the front door's own lifecycle
// (admission permit, usage producer, disconnect completion, diagnostics scope).
// The names stay so the call sites and the `impl AppState` block at the bottom
// keep their `crate::request_activity::…` paths.
pub(crate) use aether_gateway_data::candidate_queue as request_candidate_queue;
pub(crate) use aether_gateway_frontdoor::request_activity;
mod request_candidate_runtime;
pub(crate) use aether_gateway_frontdoor::request_lifecycle;
mod roles;
mod route_dispatch;
mod router;
mod routing;
mod secrets_cli;
mod secrets_gateway;
mod server_chan_push;
mod stage_metrics;
mod state;
mod system_features;
mod task_runtime;
#[cfg(feature = "testkit")]
pub mod testkit;
mod tls;
mod tokio_metrics;
// The upstream-target admission gate is pure state plus a `DashMap`; it moved to
// `aether-gateway-upstream-transport`. The module name stays so the five call
// sites keep their `crate::upstream_admission::…` paths.
pub(crate) use aether_gateway_upstream_transport::target_admission as upstream_admission;
mod usage;
mod wallet_runtime;
pub use cli_client_profile::ClientProfileSyncGuard;

pub(crate) use self::ai_serving::api::GEMINI_FILES_DOWNLOAD_PLAN_KIND;
pub use self::ai_serving::api::{codex_client_originator, codex_client_user_agent};
pub(crate) use self::ai_serving::{AiExecutionDecision, AiExecutionPlanPayload};
pub use self::backup::{
    apply_restored_backup, restore_backup_json, BackupApplyError, BackupDecryptionKey,
    BackupRestoreError, BackupRestoreLimits, BackupRestoreScope, RestoredBackupJson,
    DEFAULT_BACKUP_MAX_ENCRYPTED_BYTES, DEFAULT_BACKUP_MAX_JSON_BYTES,
};
pub use self::data::GatewayDataConfig;
pub(crate) use self::error::{ApiError, GatewayError};
pub(crate) use self::execution_runtime::{
    append_execution_contract_fields_to_value, append_local_failover_policy_to_value,
};
pub(crate) use self::fallback_metrics::{GatewayFallbackMetricKind, GatewayFallbackReason};
pub use self::frontdoor_loop_guard::set_gateway_frontdoor_app_port;
pub use self::middleware::strip_cf_headers_middleware;
pub use self::rate_limit::FrontdoorUserRpmConfig;
pub(crate) use self::rate_limit::FrontdoorUserRpmOutcome;
pub use self::router::{attach_static_frontend, build_router, build_router_with_state, serve_tcp};
pub use self::secrets_cli::{
    render_rotation_json, render_rotation_text, render_text as render_verify_text,
    render_verify_json, rotate_stored_secrets, verify_stored_secrets, SecretRotationOutcome,
    SecretVerifyReport,
};
pub use self::state::SecretRotationSummary;
pub(crate) use self::state::{
    AdminWalletMutationOutcome, AdminWalletPaymentOrderRecord, AdminWalletRefundRecord,
    AdminWalletTransactionRecord, GatewayAdminPaymentCallbackView, GatewayUserPreferenceView,
    GatewayUserSessionView, LocalExecutionRuntimeMissDiagnostic, LocalProviderDeleteTaskState,
};
pub use self::state::{AppState, FrontdoorCorsConfig};
pub use self::tls::ensure_rustls_crypto_provider;
pub use self::usage::UsageRuntimeConfig;
#[cfg(test)]
pub(crate) use aether_data_contracts::repository::billing::{
    AdminBillingCollectorRecord, AdminBillingRuleRecord,
};

use axum::http::header::{HeaderName, HeaderValue};

fn insert_header_if_missing(
    headers: &mut http::HeaderMap,
    key: &'static str,
    value: &str,
) -> Result<(), GatewayError> {
    if headers.contains_key(key) {
        return Ok(());
    }
    let name = HeaderName::from_bytes(key.as_bytes())
        .map_err(|err| GatewayError::Internal(err.to_string()))?;
    let value =
        HeaderValue::from_str(value).map_err(|err| GatewayError::Internal(err.to_string()))?;
    headers.insert(name, value);
    Ok(())
}

#[cfg(test)]
#[path = "execution_runtime/tests.rs"]
mod execution_runtime_contract_tests;

#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
pub(crate) mod tests;

impl AppState {
    pub(crate) fn today_concurrency(&self, timezone: &str) -> Result<serde_json::Value, String> {
        self.request_activity.today(timezone)
    }
}
