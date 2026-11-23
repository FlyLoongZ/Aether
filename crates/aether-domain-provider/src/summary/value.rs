//! The one provider summary view, rendered from rows the caller already read.
//!
//! Pure: the caller passes the provider, its endpoints, its keys, the quota
//! snapshot, the model stats and the active global-model ids. Keeping the
//! shaping here is what lets `/api/admin/providers`, `/summary` and
//! `/providers/{id}/summary` agree field-for-field about what a provider looks
//! like, while the three disagree (deliberately) about which rows they load.

use crate::shared::support::{
    provider_transfer_limit_from_config, PROVIDER_MAX_TRANSFER_COUNT_CONFIG_KEY,
    PROVIDER_MAX_TRANSFER_TIMEOUT_SECONDS_CONFIG_KEY,
};
use aether_domain_values::provider::redaction::{admin_secret_safe_json, admin_secret_safe_proxy};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_dispatch_core::pure::{
    codex_cyber_flag_passthrough_enabled, responses_websocket_enabled,
};
use aether_gateway_handler_support::provider_key_auth::provider_key_effective_api_formats;
use aether_scheduler_core::provider_key_health_score;
use serde_json::json;
use std::collections::BTreeMap;

/// Whether this provider can serve Responses over a WebSocket.
///
/// `orchestration::responses_websocket_adapter` in the app is this predicate
/// plus an adapter enum the summary view never reads — the payload only asks
/// `is_some()`. Asking the shared config reader directly keeps
/// `ResponsesWebSocketAdapter` (and the planner that owns it) above the binary.
fn provider_summary_responses_websocket_enabled(
    provider_type: &str,
    provider_config: Option<&serde_json::Value>,
) -> bool {
    !provider_type.trim().is_empty() && responses_websocket_enabled(provider_config)
}

fn json_truthy(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(value) => *value,
        serde_json::Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        serde_json::Value::String(value) => !value.trim().is_empty(),
        serde_json::Value::Array(value) => !value.is_empty(),
        serde_json::Value::Object(value) => !value.is_empty(),
    }
}

fn endpoint_timestamp_or_now(
    value: Option<chrono::DateTime<chrono::Utc>>,
    now_unix_secs: u64,
) -> serde_json::Value {
    let instant = value.or_else(|| {
        i64::try_from(now_unix_secs)
            .ok()
            .and_then(|secs| chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0))
    });
    match instant {
        Some(instant) => serde_json::Value::String(aether_contracts::rfc3339_utc(instant)),
        None => serde_json::Value::Null,
    }
}

pub fn build_admin_provider_summary_value(
    provider: &StoredProviderCatalogProvider,
    endpoints: &[StoredProviderCatalogEndpoint],
    keys: &[StoredProviderCatalogKey],
    quota_snapshot: Option<&aether_data_contracts::repository::quota::StoredProviderQuotaSnapshot>,
    model_stats: Option<
        &aether_data_contracts::repository::global_models::StoredProviderModelStats,
    >,
    active_global_model_ids: Vec<String>,
    now_unix_secs: u64,
) -> serde_json::Value {
    let total_endpoints = endpoints.len();
    let active_endpoints = endpoints
        .iter()
        .filter(|endpoint| endpoint.is_active)
        .count();
    let total_keys = keys.len();
    let active_keys = keys.iter().filter(|key| key.is_active).count();
    let total_models = model_stats
        .map(|stats| stats.total_models as usize)
        .unwrap_or(0);
    let active_models = model_stats
        .map(|stats| stats.active_models as usize)
        .unwrap_or(0);
    let api_formats = endpoints
        .iter()
        .map(|endpoint| endpoint.api_format.clone())
        .collect::<Vec<_>>();

    let format_to_endpoint_id = endpoints
        .iter()
        .map(|endpoint| (endpoint.api_format.clone(), endpoint.id.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut keys_by_endpoint = BTreeMap::<String, Vec<&StoredProviderCatalogKey>>::new();
    for endpoint in endpoints {
        keys_by_endpoint.entry(endpoint.id.clone()).or_default();
    }
    for key in keys {
        for api_format in
            provider_key_effective_api_formats(key, &provider.provider_type, endpoints)
        {
            if let Some(endpoint_id) = format_to_endpoint_id.get(&api_format) {
                keys_by_endpoint
                    .entry(endpoint_id.clone())
                    .or_default()
                    .push(key);
            }
        }
    }

    let mut endpoint_health_scores = Vec::with_capacity(endpoints.len());
    let endpoint_health_details = endpoints
        .iter()
        .map(|endpoint| {
            let endpoint_keys = keys_by_endpoint
                .get(&endpoint.id)
                .cloned()
                .unwrap_or_default();
            let scores = endpoint_keys
                .iter()
                .filter(|key| endpoint.is_active && key.is_active)
                .map(|key| {
                    provider_key_health_score(key, &endpoint.api_format)
                        .filter(|score| score.is_finite())
                        .unwrap_or(1.0)
                })
                .collect::<Vec<_>>();
            let health_score =
                (!scores.is_empty()).then(|| scores.iter().sum::<f64>() / scores.len() as f64);
            if let Some(score) = health_score {
                endpoint_health_scores.push(score);
            }
            json!({
                "api_format": endpoint.api_format,
                "health_score": health_score,
                "is_active": endpoint.is_active,
                "total_keys": endpoint_keys.len(),
                "active_keys": endpoint_keys.iter().filter(|key| key.is_active).count(),
            })
        })
        .collect::<Vec<_>>();
    let avg_health_score = (!endpoint_health_scores.is_empty())
        .then(|| endpoint_health_scores.iter().sum::<f64>() / endpoint_health_scores.len() as f64);
    let unhealthy_endpoints = endpoint_health_scores
        .iter()
        .filter(|score| **score < 0.5)
        .count();

    let provider_config = provider.config.clone();
    let config = provider_config
        .as_ref()
        .and_then(serde_json::Value::as_object);
    let max_transfer_count =
        provider_transfer_limit_from_config(config, PROVIDER_MAX_TRANSFER_COUNT_CONFIG_KEY);
    let max_transfer_timeout_seconds = provider_transfer_limit_from_config(
        config,
        PROVIDER_MAX_TRANSFER_TIMEOUT_SECONDS_CONFIG_KEY,
    );
    let provider_ops_config = config.and_then(|cfg| cfg.get("provider_ops"));
    let ops_configured = provider_ops_config.is_some_and(json_truthy);
    let ops_architecture_id = provider_ops_config
        .and_then(serde_json::Value::as_object)
        .and_then(|cfg| cfg.get("architecture_id"))
        .and_then(serde_json::Value::as_str)
        .map(ToOwned::to_owned);
    // 上游 HTTP 协议来自 config.fingerprint.transport_profile.http_mode。
    // 只回显两个显式取值，其余一律 auto，避免把历史遗留的非法值带到前端。
    let upstream_http_mode = config
        .and_then(|cfg| cfg.get("fingerprint"))
        .and_then(serde_json::Value::as_object)
        .and_then(|fingerprint| fingerprint.get("transport_profile"))
        .and_then(serde_json::Value::as_object)
        .and_then(|profile| profile.get("http_mode"))
        .and_then(serde_json::Value::as_str)
        .map(|mode| mode.trim().to_ascii_lowercase())
        .filter(|mode| matches!(mode.as_str(), "http1_only" | "h2c_prior_knowledge"))
        .unwrap_or_else(|| "auto".to_string());
    let kiro_simulated_cache_enabled = config
        .and_then(|cfg| cfg.get("kiro"))
        .and_then(serde_json::Value::as_object)
        .and_then(|cfg| cfg.get("simulated_cache_enabled"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let ops_quota_alert_enabled = provider_ops_config
        .and_then(serde_json::Value::as_object)
        .and_then(|cfg| cfg.get("quota_alert"))
        .and_then(serde_json::Value::as_object)
        .and_then(|cfg| cfg.get("enabled"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let billing_type = quota_snapshot
        .map(|quota| quota.billing_type.clone())
        .or_else(|| provider.billing_type.clone());
    let monthly_quota_usd = quota_snapshot
        .and_then(|quota| quota.monthly_quota_usd)
        .or(provider.monthly_quota_usd);
    let monthly_used_usd = quota_snapshot
        .map(|quota| quota.monthly_used_usd)
        .or(provider.monthly_used_usd);
    let quota_reset_day = quota_snapshot
        .and_then(|quota| quota.quota_reset_day)
        .or(provider.quota_reset_day);
    let quota_last_reset_at = quota_snapshot
        .and_then(|quota| quota.quota_last_reset_at)
        .or(provider.quota_last_reset_at)
        .map(aether_contracts::rfc3339_utc);
    let quota_expires_at = quota_snapshot
        .and_then(|quota| quota.quota_expires_at)
        .or(provider.quota_expires_at)
        .map(aether_contracts::rfc3339_utc);

    json!({
        "id": provider.id.clone(),
        "name": provider.name.clone(),
        "provider_type": provider.provider_type.clone(),
        "description": provider.description.clone(),
        "website": provider.website.clone(),
        "provider_priority": provider.provider_priority,
        "keep_priority_on_conversion": provider.keep_priority_on_conversion,
        "enable_format_conversion": provider.enable_format_conversion,
        "is_active": provider.is_active,
        "billing_type": billing_type,
        "monthly_quota_usd": monthly_quota_usd,
        "monthly_used_usd": monthly_used_usd,
        "quota_reset_day": quota_reset_day,
        "quota_last_reset_at": quota_last_reset_at,
        "quota_expires_at": quota_expires_at,
        "max_retries": provider.max_retries,
        "max_transfer_count": max_transfer_count,
        "max_transfer_timeout_seconds": max_transfer_timeout_seconds,
        "proxy": admin_secret_safe_proxy(provider.proxy.as_ref()),
        "stream_first_byte_timeout": provider.stream_first_byte_timeout_secs,
        "request_timeout": provider.request_timeout_secs,
        "claude_code_advanced": admin_secret_safe_json(config.and_then(|cfg| cfg.get("claude_code_advanced"))),
        "pool_advanced": admin_secret_safe_json(config.and_then(|cfg| cfg.get("pool_advanced"))),
        "failover_rules": admin_secret_safe_json(config.and_then(|cfg| cfg.get("failover_rules"))),
        "chat_pii_redaction": admin_secret_safe_json(config.and_then(|cfg| cfg.get("chat_pii_redaction"))),
        "total_endpoints": total_endpoints,
        "active_endpoints": active_endpoints,
        "total_keys": total_keys,
        "active_keys": active_keys,
        "total_models": total_models,
        "active_models": active_models,
        "global_model_ids": active_global_model_ids,
        "avg_health_score": avg_health_score,
        "unhealthy_endpoints": unhealthy_endpoints,
        "api_formats": api_formats,
        "endpoint_health_details": endpoint_health_details,
        "ops_configured": ops_configured,
        "ops_architecture_id": ops_architecture_id,
        "kiro_simulated_cache_enabled": kiro_simulated_cache_enabled,
        "upstream_http_mode": upstream_http_mode,
        "codex_cyber_flag_passthrough_enabled": codex_cyber_flag_passthrough_enabled(&provider.provider_type, provider.config.as_ref()),
        "codex_fingerprint_convergence_enabled": aether_provider_transport::codex_fingerprint_convergence_enabled(
            &provider.provider_type,
            provider.config.as_ref(),
        ),
        "responses_websocket_enabled": provider_summary_responses_websocket_enabled(&provider.provider_type, provider.config.as_ref()),
        "ops_quota_alert_enabled": ops_quota_alert_enabled,
        "created_at": endpoint_timestamp_or_now(provider.created_at, now_unix_secs),
        "updated_at": endpoint_timestamp_or_now(provider.updated_at, now_unix_secs),
    })
}
