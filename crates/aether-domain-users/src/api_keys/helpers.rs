use aether_admin_api::AdminAppState;
use aether_gateway_handler_support::admin_audit::attach_admin_audit_response;
use aether_gateway_handler_support::api_keys::{
    api_key_placeholder_display, generate_gateway_api_key_plaintext, masked_gateway_api_key_display,
};
use aether_system_config::open_auth_api_key_secret;
use axum::{body::Body, response::Response};
use serde_json::json;
use std::collections::BTreeSet;

use crate::host::UsersHost;

pub fn format_optional_instant_rfc3339(
    value: Option<chrono::DateTime<chrono::Utc>>,
) -> Option<String> {
    aether_contracts::rfc3339_utc_opt(value)
}

pub fn masked_user_api_key_display<H: UsersHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    record: &aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
) -> String {
    let Ok(projection) = open_auth_api_key_secret(state.secret_key_ring(), record) else {
        return api_key_placeholder_display();
    };
    masked_gateway_api_key_display(Some(projection.plaintext.as_str()))
}

pub(crate) fn build_admin_user_api_key_detail_payload<H: UsersHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    record: &aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
    is_locked: bool,
) -> serde_json::Value {
    json!({
        "id": record.api_key_id,
        "name": record.name,
        "key_display": masked_user_api_key_display(state, record),
        "is_active": record.is_active,
        "is_locked": is_locked,
        "total_requests": record.total_requests,
        "total_cost_usd": record.total_cost_usd,
        "rate_limit": record.rate_limit,
        "concurrent_limit": record.concurrent_limit,
        "ip_rules": record.ip_rules,
        "feature_settings": record.feature_settings,
        "expires_at": format_optional_instant_rfc3339(record.expires_at),
        "last_used_at": format_optional_instant_rfc3339(record.last_used_at),
        "created_at": format_optional_instant_rfc3339(record.created_at),
    })
}

pub fn normalize_admin_optional_api_key_name(
    value: Option<String>,
) -> Result<Option<String>, String> {
    match value {
        None => Ok(None),
        Some(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err("API密钥名称不能为空".to_string());
            }
            Ok(Some(trimmed.chars().take(100).collect()))
        }
    }
}

pub(crate) fn normalize_admin_api_key_providers(
    value: Option<Vec<String>>,
) -> Result<Option<Vec<String>>, String> {
    let Some(values) = value else {
        return Ok(None);
    };
    let mut normalized = Vec::new();
    let mut seen = BTreeSet::new();
    for provider_id in values {
        let provider_id = provider_id.trim();
        if provider_id.is_empty() {
            return Err("提供商ID不能为空".to_string());
        }
        if seen.insert(provider_id.to_string()) {
            normalized.push(provider_id.to_string());
        }
    }
    Ok(Some(normalized))
}

pub fn generate_admin_user_api_key_plaintext() -> String {
    generate_gateway_api_key_plaintext()
}

pub fn hash_admin_user_api_key(value: &str) -> String {
    use sha2::Digest;

    let mut hasher = sha2::Sha256::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn default_admin_user_api_key_name() -> String {
    format!("API Key {}", chrono::Utc::now().format("%Y%m%d%H%M%S"))
}

/// Tag a user API-key response with its audit event.
///
/// A two-line wrapper so the six response builders do not each repeat the
/// argument order. The event itself is the host's ([`UsersHost`]); this only
/// forwards.
pub(crate) fn attach_audit_response<H: UsersHost + ?Sized>(
    _state: &AdminAppState<'_, H>,
    response: Response<Body>,
    action: &'static str,
    event_type: &'static str,
    object_type: &'static str,
    object_id: &str,
) -> Response<Body> {
    attach_admin_audit_response(response, action, event_type, object_type, object_id)
}
