//! `/api/admin/system/configs/**`: the system-config document and referral settings.

use aether_admin_api::AdminAppState;
use aether_domain_values::system::{
    admin_system_config_default_value, admin_system_config_delete_keys,
    build_admin_system_config_deleted_payload,
    build_admin_system_config_detail_payload as build_admin_system_config_detail_payload_pure,
    build_admin_system_config_updated_payload,
    build_admin_system_configs_payload as build_admin_system_configs_payload_pure,
    is_sensitive_admin_system_config_key as is_sensitive_admin_system_config_key_pure,
    normalize_admin_system_config_key, parse_admin_system_config_update,
};
use aether_body_store::global as body_file_store_global;
use aether_contracts::ContractError;
use aether_data_contracts::repository::system::StoredSystemConfigEntry;
use aether_system_config::{
    bark_device_key_binding, encrypt_bark_device_key, encrypt_smtp_password,
    encrypt_system_config_secret, smtp_password_binding, system_config_bool, system_config_string,
};
use axum::body::Bytes;
use axum::http;
use serde_json::json;

use crate::host::SystemHost;

/// The config key the model catalog owns.
///
/// Duplicated from `aether-admin-model`'s `external_cache.rs`, which defines the same const,
/// rather than reached through the host: it is one string, and the *ownership* statement
/// ("this key belongs to the model catalog, edit it there") is the point of the guard below.
/// If the model family renames the key, both copies have to learn it — the same trade
/// `aether-domain-users` made for its endpoint table.
const ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY: &str = "external_models_proxy_node_id";

const ADMIN_EXTERNAL_MODELS_CONFIG_ROUTE: &str = "/api/admin/models/external/config";

/// The referral / email-verification keys the settings endpoint owns.
///
/// Duplicated from `apps/aether-gateway/src/state/runtime/referrals.rs`. These six
/// keys are persisted through `update_referral_settings`, which validates them as a
/// group, so the crate has to know which keys belong to the group even though it
/// cannot name the host method's policy.
fn is_referral_settings_key(key: &str) -> bool {
    matches!(
        key,
        "referral_enabled"
            | "referral_reward_mode"
            | "referral_recharge_percent"
            | "referral_headcount_amount_usd"
            | "referral_headcount_trigger"
            | "require_email_verification"
    )
}

pub async fn apply_admin_referral_settings_update<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    body: &Bytes,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    let Some(values) = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .filter(|values| !values.is_empty())
    else {
        return Ok(Err((
            http::StatusCode::BAD_REQUEST,
            json!({ "detail": "请提交需要修改的邀请返利或邮箱验证设置" }),
        )));
    };
    let mut normalized = serde_json::Map::new();
    for (key, value) in values {
        if !is_referral_settings_key(&key) {
            return Ok(Err((
                http::StatusCode::BAD_REQUEST,
                json!({ "detail": "请求包含不支持的邀请返利设置" }),
            )));
        }
        let payload = Bytes::from(json!({ "value": value }).to_string());
        let update = match parse_admin_system_config_update(&key, &payload) {
            Ok(update) => update,
            Err(error) => return Ok(Err(error)),
        };
        normalized.insert(update.normalized_key, update.value);
    }
    state.update_referral_settings(normalized.clone()).await?;
    Ok(Ok(json!({ "values": normalized })))
}

fn is_external_models_proxy_node_config_key(key: &str) -> bool {
    key.trim()
        .eq_ignore_ascii_case(ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY)
}

fn external_models_proxy_node_config_owner_error(
    key: &str,
) -> Option<(http::StatusCode, serde_json::Value)> {
    is_external_models_proxy_node_config_key(key).then(|| {
        (
            http::StatusCode::BAD_REQUEST,
            json!({
                "detail": format!(
                    "配置项 '{}' 由模型目录管理，请使用 {}",
                    ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY,
                    ADMIN_EXTERNAL_MODELS_CONFIG_ROUTE,
                )
            }),
        )
    })
}

fn legacy_admin_system_config_fallback_key(normalized_key: &str) -> Option<&'static str> {
    match normalized_key {
        "module.server_chan_push.enabled" => {
            Some("module.important_notification.server_chan_enabled")
        }
        "module.server_chan_push.send_key" => {
            Some("module.important_notification.server_chan_send_key")
        }
        "module.server_chan_push.template" => {
            Some("module.important_notification.server_chan_template")
        }
        _ => None,
    }
}

/// The config list, with the model catalog's own key hidden.
pub fn build_admin_system_configs_payload(
    entries: &[StoredSystemConfigEntry],
) -> serde_json::Value {
    let visible_entries = entries
        .iter()
        .filter(|entry| !is_external_models_proxy_node_config_key(&entry.key))
        .cloned()
        .collect::<Vec<_>>();
    build_admin_system_configs_payload_pure(&visible_entries)
}

/// Whether a config value must be sealed at rest.
pub fn is_sensitive_admin_system_config_key(key: &str) -> bool {
    is_sensitive_admin_system_config_key_pure(key)
}

pub async fn build_admin_system_config_detail_payload<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    requested_key: &str,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    let requested_key = requested_key.trim();
    if let Some(error) = external_models_proxy_node_config_owner_error(requested_key) {
        return Ok(Err(error));
    }
    let normalized_key = normalize_admin_system_config_key(requested_key);
    let mut value = state.read_system_config_value(&normalized_key).await?;
    if value.is_none() {
        if let Some(legacy_key) = legacy_admin_system_config_fallback_key(&normalized_key) {
            value = state.read_system_config_value(legacy_key).await?;
        }
    }
    let value = value.or_else(|| admin_system_config_default_value(&normalized_key));
    Ok(build_admin_system_config_detail_payload_pure(
        requested_key,
        value,
    ))
}

pub async fn apply_admin_system_config_update<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    requested_key: &str,
    request_body: &Bytes,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    if let Some(error) = external_models_proxy_node_config_owner_error(requested_key) {
        return Ok(Err(error));
    }
    let update = match parse_admin_system_config_update(requested_key, request_body) {
        Ok(update) => update,
        Err(err) => return Ok(Err(err)),
    };
    let mut value = update.value;
    let normalized_key = update.normalized_key;
    let description = update.description;

    if normalized_key.eq_ignore_ascii_case("body_file_store_enabled")
        && value.as_bool().unwrap_or(false)
        && body_file_store_global().is_none()
    {
        return Ok(Err((
            http::StatusCode::BAD_REQUEST,
            json!({
                "error": "AETHER_GATEWAY_BODY_FILE_STORE_PATH is not configured; the body file store cannot be enabled"
            }),
        )));
    }

    if is_referral_settings_key(&normalized_key) {
        state
            .update_referral_settings(
                [(normalized_key.clone(), value.clone())]
                    .into_iter()
                    .collect(),
            )
            .await?;
        return Ok(Ok(build_admin_system_config_updated_payload(
            normalized_key,
            value,
            description,
            Some(chrono::Utc::now()),
        )));
    }

    if is_sensitive_admin_system_config_key(&normalized_key)
        && value.as_str().is_some_and(|raw| !raw.is_empty())
    {
        let plaintext = value
            .as_str()
            .expect("sensitive config value was a non-empty string");
        let encrypted = if normalized_key.eq_ignore_ascii_case("smtp_password") {
            let host = state
                .read_system_config_value("smtp_host")
                .await?
                .and_then(|value| system_config_string(Some(&value)));
            let port = state
                .read_system_config_value("smtp_port")
                .await?
                .map(|value| aether_notification::smtp::system_config_u16(Some(&value), 587))
                .unwrap_or(587);
            let user = state
                .read_system_config_value("smtp_user")
                .await?
                .and_then(|value| system_config_string(Some(&value)));
            let use_tls = state
                .read_system_config_value("smtp_use_tls")
                .await?
                .map(|value| system_config_bool(Some(&value), true))
                .unwrap_or(true);
            let use_ssl = state
                .read_system_config_value("smtp_use_ssl")
                .await?
                .map(|value| system_config_bool(Some(&value), false))
                .unwrap_or(false);
            let Some(binding) = host.as_deref().and_then(|host| {
                smtp_password_binding(host, port, user.as_deref(), use_tls, use_ssl)
            }) else {
                return Ok(Err((
                    http::StatusCode::BAD_REQUEST,
                    json!({
                        "detail": "保存 SMTP 密码前必须先配置有效的 smtp_host 和 smtp_user"
                    }),
                )));
            };
            encrypt_smtp_password(state.app(), &binding, plaintext)
        } else if normalized_key.eq_ignore_ascii_case("module.bark_push.device_key") {
            let server_url = state
                .read_system_config_value("module.bark_push.server_url")
                .await?
                .and_then(|value| system_config_string(Some(&value)))
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| "https://api.day.app".to_string());
            let Some(binding) = bark_device_key_binding(&server_url) else {
                return Ok(Err((
                    http::StatusCode::BAD_REQUEST,
                    json!({
                        "detail": "保存 Bark Device Key 前必须先配置有效的 module.bark_push.server_url"
                    }),
                )));
            };
            encrypt_bark_device_key(state.app(), &binding, plaintext)
        } else {
            encrypt_system_config_secret(state.app(), &normalized_key, plaintext)
        };
        let Some(encrypted) = encrypted else {
            return Ok(Err((
                http::StatusCode::SERVICE_UNAVAILABLE,
                json!({ "detail": "系统配置写入需要可用的加密密钥" }),
            )));
        };
        value = json!(encrypted);
    }

    let updated = state
        .upsert_system_config_entry(&normalized_key, &value, description.as_deref())
        .await?;
    let display_value = if is_sensitive_admin_system_config_key(&normalized_key) {
        json!("********")
    } else {
        updated.value.clone()
    };
    Ok(Ok(build_admin_system_config_updated_payload(
        updated.key,
        display_value,
        updated.description,
        updated.updated_at,
    )))
}

pub async fn delete_admin_system_config<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    requested_key: &str,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    if let Some(error) = external_models_proxy_node_config_owner_error(requested_key) {
        return Ok(Err(error));
    }
    if is_referral_settings_key(&normalize_admin_system_config_key(requested_key)) {
        return Ok(Err((
            http::StatusCode::BAD_REQUEST,
            json!({ "detail": "邀请返利与邮箱验证配置必须通过设置接口修改，不能单独删除" }),
        )));
    }
    let delete_keys = admin_system_config_delete_keys(requested_key);
    let mut deleted = false;
    for key in &delete_keys {
        deleted |= state.delete_system_config_value(key).await?;
    }
    if !deleted {
        return Ok(Err((
            http::StatusCode::NOT_FOUND,
            json!({ "detail": format!("配置项 '{requested_key}' 不存在") }),
        )));
    }
    Ok(Ok(build_admin_system_config_deleted_payload(requested_key)))
}
