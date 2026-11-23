//! Request bodies, path parsers, and the two key payloads of the standalone
//! API-key routes.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_domain_provider::shared::AdminTypedObjectPatch;
use aether_domain_users::{format_optional_instant_rfc3339, masked_user_api_key_display};
use aether_domain_values::system::serialize_admin_system_users_export_wallet;
use aether_contracts::handler_values::{deserialize_optional_string_list_patch, query_param_value};
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

use crate::host::AuthHost;

const ADMIN_API_KEYS_DATA_UNAVAILABLE_DETAIL: &str = "Admin standalone API key data unavailable";

#[derive(Debug, Default, serde::Deserialize)]
pub(super) struct AdminStandaloneApiKeyCreateRequest {
    pub(super) name: Option<String>,
    pub(super) allowed_providers: Option<Vec<String>>,
    pub(super) allowed_api_formats: Option<Vec<String>>,
    pub(super) allowed_models: Option<Vec<String>>,
    #[serde(default, alias = "allowed_ips")]
    pub(super) ip_rules: Option<Vec<String>>,
    pub(super) rate_limit: Option<i32>,
    pub(super) concurrent_limit: Option<i32>,
    pub(super) initial_balance_usd: Option<f64>,
    pub(super) unlimited_balance: Option<bool>,
    pub(super) expire_days: Option<i32>,
    pub(super) expires_at: Option<String>,
    pub(super) auto_delete_on_expiry: Option<bool>,
    pub(super) feature_settings: Option<Value>,
}

#[derive(Debug, Default, serde::Deserialize)]
pub(super) struct AdminStandaloneApiKeyUpdateRequest {
    pub(super) name: Option<String>,
    pub(super) allowed_providers: Option<Vec<String>>,
    pub(super) allowed_api_formats: Option<Vec<String>>,
    pub(super) allowed_models: Option<Vec<String>>,
    #[serde(
        default,
        alias = "allowed_ips",
        deserialize_with = "deserialize_optional_string_list_patch"
    )]
    pub(super) ip_rules: Option<Option<Vec<String>>>,
    pub(super) rate_limit: Option<i32>,
    pub(super) concurrent_limit: Option<i32>,
    pub(super) unlimited_balance: Option<bool>,
    pub(super) expire_days: Option<i32>,
    pub(super) expires_at: Option<String>,
    pub(super) auto_delete_on_expiry: Option<bool>,
    pub(super) feature_settings: Option<Option<Value>>,
}

pub(super) type AdminStandaloneApiKeyUpdatePatch =
    AdminTypedObjectPatch<AdminStandaloneApiKeyUpdateRequest>;

#[derive(Debug, Default, serde::Deserialize)]
pub(super) struct AdminStandaloneApiKeyToggleRequest {
    pub(super) is_active: Option<bool>,
}

pub(super) fn build_admin_api_keys_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_API_KEYS_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}

pub(super) fn build_admin_api_keys_bad_request_response(
    detail: impl Into<String>,
) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(super) fn build_admin_api_keys_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "API密钥不存在" })),
    )
        .into_response()
}

pub(super) fn admin_api_keys_id_from_path(request_path: &str) -> Option<String> {
    let value = request_path
        .strip_prefix("/api/admin/api-keys/")?
        .trim()
        .trim_matches('/')
        .to_string();
    if value.is_empty() || value.contains('/') {
        None
    } else {
        Some(value)
    }
}

pub(super) fn admin_api_keys_refresh_id_from_path(request_path: &str) -> Option<String> {
    let value = request_path
        .strip_prefix("/api/admin/api-keys/")?
        .trim_end_matches('/')
        .strip_suffix("/refresh")?;
    if value.is_empty() || value.contains('/') {
        None
    } else {
        Some(value.to_string())
    }
}

pub(super) fn admin_api_keys_operator_id(
    request_context: &AdminRequestContext<'_>,
) -> Option<String> {
    request_context
        .decision()
        .and_then(|decision| decision.admin_principal.as_ref())
        .map(|principal| principal.user_id.clone())
}

pub(super) fn admin_api_keys_parse_skip(query: Option<&str>) -> Result<usize, String> {
    match query_param_value(query, "skip") {
        None => Ok(0),
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| "skip must be a non-negative integer".to_string()),
    }
}

pub(super) fn admin_api_keys_parse_limit(query: Option<&str>) -> Result<usize, String> {
    match query_param_value(query, "limit") {
        None => Ok(100),
        Some(value) => {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| "limit must be a positive integer".to_string())?;
            if parsed == 0 || parsed > 500 {
                return Err("limit must be between 1 and 500".to_string());
            }
            Ok(parsed)
        }
    }
}

pub(super) fn build_admin_api_key_list_item_payload<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    record: &aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
    wallet: Option<&aether_data_contracts::repository::wallet::StoredWalletSnapshot>,
) -> serde_json::Value {
    json!({
        "id": record.api_key_id,
        "user_id": record.user_id,
        "name": record.name,
        "key_display": masked_user_api_key_display(state, record),
        "is_active": record.is_active,
        "is_standalone": true,
        "total_requests": record.total_requests,
        "total_tokens": record.total_tokens,
        "total_cost_usd": record.total_cost_usd,
        "rate_limit": record.rate_limit,
        "concurrent_limit": record.concurrent_limit,
        "allowed_providers": record.allowed_providers,
        "allowed_api_formats": record.allowed_api_formats,
        "allowed_models": record.allowed_models,
        "ip_rules": record.ip_rules,
        "last_used_at": format_optional_instant_rfc3339(record.last_used_at),
        "expires_at": format_optional_instant_rfc3339(record.expires_at),
        "created_at": format_optional_instant_rfc3339(record.created_at),
        "updated_at": format_optional_instant_rfc3339(record.updated_at),
        "auto_delete_on_expiry": record.auto_delete_on_expiry,
        "feature_settings": record.feature_settings,
        "wallet": serialize_admin_system_users_export_wallet(wallet),
    })
}

pub(super) fn build_admin_api_key_detail_payload<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    record: &aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
    wallet: Option<&aether_data_contracts::repository::wallet::StoredWalletSnapshot>,
) -> serde_json::Value {
    json!({
        "id": record.api_key_id,
        "user_id": record.user_id,
        "name": record.name,
        "key_display": masked_user_api_key_display(state, record),
        "is_active": record.is_active,
        "is_standalone": true,
        "total_requests": record.total_requests,
        "total_tokens": record.total_tokens,
        "total_cost_usd": record.total_cost_usd,
        "rate_limit": record.rate_limit,
        "concurrent_limit": record.concurrent_limit,
        "allowed_providers": record.allowed_providers,
        "allowed_api_formats": record.allowed_api_formats,
        "allowed_models": record.allowed_models,
        "ip_rules": record.ip_rules,
        "last_used_at": format_optional_instant_rfc3339(record.last_used_at),
        "expires_at": format_optional_instant_rfc3339(record.expires_at),
        "created_at": format_optional_instant_rfc3339(record.created_at),
        "updated_at": format_optional_instant_rfc3339(record.updated_at),
        "auto_delete_on_expiry": record.auto_delete_on_expiry,
        "feature_settings": record.feature_settings,
        "wallet": serialize_admin_system_users_export_wallet(wallet),
    })
}
