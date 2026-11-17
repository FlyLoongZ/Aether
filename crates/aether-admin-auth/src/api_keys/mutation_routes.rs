//! The four standalone API-key mutations.
//!
//! Every write here changes a key row, so each one drops the host's auth caches
//! afterwards (that is what the app's one-line wrappers used to do, and why those
//! five wrappers are `data()` calls with an explicit
//! `UsersHost::invalidate_auth_context_cache` rather than trait methods).
//!
//! Creation is the only multi-step one: the key row, then its wallet, then an
//! optional feature-settings patch — and a rollback in between, which is
//! [`compensate_standalone_api_key_creation`].

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_admin_observability::host::data_layer_error;
use aether_admin_users::{
    default_admin_user_api_key_name, format_optional_instant_rfc3339,
    generate_admin_user_api_key_plaintext, hash_admin_user_api_key, masked_user_api_key_display,
    may_adjust_wallet_balances, normalize_admin_optional_api_key_name,
    normalize_admin_user_api_formats, normalize_admin_user_ip_rules,
    normalize_admin_user_string_list, warn_dropped_wallet_fields,
};
use aether_admin_values::system::serialize_admin_system_users_export_wallet;
use aether_contracts::error_redaction::redact_error_debug;
use aether_contracts::handler_values::normalize_feature_settings as normalize_admin_feature_settings;
use aether_contracts::ContractError;
use aether_gateway_handler_support::admin_audit::attach_admin_audit_response;
use aether_gateway_handler_support::admin_proxy::mark_sensitive_admin_response_no_store;
use aether_gateway_handler_support::api_keys::{
    masked_gateway_api_key_display, normalize_optional_api_key_concurrent_limit,
};
use aether_system_config::{open_auth_api_key_secret, seal_auth_api_key_secret};
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

use super::shared::{
    admin_api_keys_id_from_path, admin_api_keys_operator_id, admin_api_keys_refresh_id_from_path,
    build_admin_api_key_detail_payload, build_admin_api_keys_bad_request_response,
    build_admin_api_keys_data_unavailable_response, build_admin_api_keys_not_found_response,
    AdminStandaloneApiKeyCreateRequest, AdminStandaloneApiKeyToggleRequest,
    AdminStandaloneApiKeyUpdatePatch,
};
use crate::host::AuthHost;

fn parse_standalone_api_key_expires_at(value: Option<&str>) -> Result<Option<u64>, String> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if let Ok(date) = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        let Some(expires_at) = date.and_hms_opt(23, 59, 59) else {
            return Err("expires_at 超出有效时间范围".to_string());
        };
        return u64::try_from(expires_at.and_utc().timestamp())
            .map(Some)
            .map_err(|_| "expires_at 超出有效时间范围".to_string());
    }
    let parsed = chrono::DateTime::parse_from_rfc3339(value)
        .map_err(|_| "expires_at 必须是 YYYY-MM-DD 或 RFC3339 时间".to_string())?;
    u64::try_from(parsed.timestamp())
        .map(Some)
        .map_err(|_| "expires_at 超出有效时间范围".to_string())
}

fn normalize_standalone_initial_balance(
    initial_balance_usd: Option<f64>,
    unlimited_balance: Option<bool>,
) -> Result<(f64, bool), String> {
    // Both fields missing used to mean "unlimited". A typo in the field name, an
    // older front-end or a script that forgot the field then silently produced a
    // key that spends without limit, which is the opposite of the safe default.
    match (initial_balance_usd, unlimited_balance) {
        (None, None) => Err(
            "必须显式指定 initial_balance_usd（有限额度）或 unlimited_balance（无限额度）"
                .to_string(),
        ),
        (_, Some(true)) => Ok((0.0, true)),
        (Some(initial_balance_usd), _) => {
            if !initial_balance_usd.is_finite() || initial_balance_usd <= 0.0 {
                return Err("initial_balance_usd 必须大于 0".to_string());
            }
            Ok((initial_balance_usd, false))
        }
        (None, Some(false)) => Err("initial_balance_usd 必须大于 0".to_string()),
    }
}

/// Compensate the rows created by a standalone API-key request when wallet
/// provisioning cannot complete.  The wallet is deleted first, and only when
/// its exact API-key owner and untouched state still match.  If a wallet has
/// become funded or otherwise referenced, preserve both rows rather than
/// deleting the key and leaving an orphaned financial account.
pub async fn compensate_standalone_api_key_creation<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    api_key_id: &str,
) -> Result<(), ContractError> {
    let wallet = state
        .find_wallet(
            aether_data_contracts::repository::wallet::WalletLookupKey::ApiKeyId(api_key_id),
        )
        .await?;
    if let Some(wallet) = wallet {
        let removed = state
            .delete_wallet_if_unreferenced(
                &wallet.id,
                aether_data_contracts::repository::wallet::WalletLookupKey::ApiKeyId(api_key_id),
            )
            .await?;
        if !removed
            && state
                .find_wallet(
                    aether_data_contracts::repository::wallet::WalletLookupKey::WalletId(
                        &wallet.id,
                    ),
                )
                .await?
                .is_some()
        {
            return Err(ContractError::Internal(format!(
                "refusing to delete standalone API key {api_key_id}: wallet is still referenced"
            )));
        }
    }

    // Treat an already-removed key as an idempotent successful cleanup.  The
    // wallet owner check above prevents deleting a key while its funded wallet
    // remains attached.
    let deleted = state
        .data()
        .delete_standalone_api_key(api_key_id)
        .await
        .map_err(data_layer_error)?;
    if deleted {
        state.invalidate_auth_context_cache();
    }
    Ok(())
}

pub(super) async fn build_admin_create_api_key_response<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Response<Body>, ContractError> {
    if !state.data().has_auth_api_key_writer() || !state.has_auth_wallet_write_capability() {
        return Ok(build_admin_api_keys_data_unavailable_response());
    }

    let Some(operator_id) = admin_api_keys_operator_id(request_context) else {
        return Ok(build_admin_api_keys_data_unavailable_response());
    };
    let Some(request_body) = request_body else {
        return Ok(build_admin_api_keys_bad_request_response(
            "请求数据验证失败",
        ));
    };
    let payload = match serde_json::from_slice::<AdminStandaloneApiKeyCreateRequest>(request_body) {
        Ok(value) => value,
        Err(_) => {
            return Ok(build_admin_api_keys_bad_request_response(
                "请求数据验证失败",
            ));
        }
    };
    if payload.expire_days.is_some() {
        return Ok(build_admin_api_keys_bad_request_response(
            "expire_days 暂不支持，请改用 expires_at",
        ));
    }

    let name = match normalize_admin_optional_api_key_name(payload.name) {
        Ok(Some(value)) => value,
        Ok(None) => default_admin_user_api_key_name(),
        Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
    };
    let allowed_providers =
        match normalize_admin_user_string_list(payload.allowed_providers, "allowed_providers") {
            Ok(value) => value,
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        };
    let allowed_api_formats = match normalize_admin_user_api_formats(payload.allowed_api_formats) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
    };
    let allowed_models =
        match normalize_admin_user_string_list(payload.allowed_models, "allowed_models") {
            Ok(value) => value,
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        };
    let ip_rules = match normalize_admin_user_ip_rules(payload.ip_rules) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
    };
    if payload.rate_limit.is_some_and(|value| value < 0) {
        return Ok(build_admin_api_keys_bad_request_response(
            "rate_limit 必须大于等于 0",
        ));
    }
    let concurrent_limit =
        match normalize_optional_api_key_concurrent_limit(payload.concurrent_limit) {
            Ok(value) => value,
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        };
    let (initial_balance_usd, unlimited_balance) = match normalize_standalone_initial_balance(
        payload.initial_balance_usd,
        payload.unlimited_balance,
    ) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
    };
    // Both fields mint balance for the new key's wallet, so they need a wallet
    // permission, not just `admin:api_keys:write`. A key created without one gets
    // a finite wallet with no balance instead of failing the request.
    let (initial_balance_usd, unlimited_balance) = if may_adjust_wallet_balances(request_context) {
        (initial_balance_usd, unlimited_balance)
    } else {
        let mut dropped: Vec<&'static str> = Vec::new();
        if payload.unlimited_balance.is_some() || unlimited_balance {
            dropped.push("unlimited_balance");
        }
        if payload.initial_balance_usd.is_some() {
            dropped.push("initial_balance_usd");
        }
        warn_dropped_wallet_fields(request_context, "create_api_key", None, &dropped);
        (0.0, false)
    };
    let expires_at_unix_secs =
        match parse_standalone_api_key_expires_at(payload.expires_at.as_deref()) {
            Ok(value) => value,
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        };
    let auto_delete_on_expiry = payload.auto_delete_on_expiry.unwrap_or(false);
    if auto_delete_on_expiry && expires_at_unix_secs.is_none() {
        return Ok(build_admin_api_keys_bad_request_response(
            "设置 auto_delete_on_expiry 前必须提供 expires_at",
        ));
    }
    let feature_settings = match normalize_admin_feature_settings(payload.feature_settings) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
    };

    let plaintext_key = generate_admin_user_api_key_plaintext();
    let api_key_id = uuid::Uuid::new_v4().to_string();
    let key_hash = hash_admin_user_api_key(&plaintext_key);
    let Ok(key_encrypted) = seal_auth_api_key_secret(
        state.secret_key_ring(),
        &operator_id,
        &api_key_id,
        &key_hash,
        true,
        &plaintext_key,
    ) else {
        return Ok((
            http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "detail": "API密钥加密失败" })),
        )
            .into_response());
    };

    let created = state
        .data()
        .create_standalone_api_key(
            aether_data_contracts::repository::auth::CreateStandaloneApiKeyRecord {
                user_id: operator_id,
                api_key_id,
                key_hash,
                key_encrypted: Some(key_encrypted),
                name: Some(name),
                allowed_providers,
                allowed_api_formats,
                allowed_models,
                ip_rules,
                rate_limit: payload.rate_limit,
                concurrent_limit,
                force_capabilities: None,
                is_active: true,
                expires_at_unix_secs,
                auto_delete_on_expiry,
                total_requests: 0,
                total_tokens: 0,
                total_cost_usd: 0.0,
            },
        )
        .await
        .map_err(data_layer_error)?;
    let Some(created) = created else {
        return Ok(build_admin_api_keys_data_unavailable_response());
    };
    state.invalidate_auth_context_cache();
    let wallet = match state
        .initialize_auth_api_key_wallet_with_outcome(
            &created.api_key_id,
            initial_balance_usd,
            unlimited_balance,
        )
        .await
    {
        Ok(Some(initialized)) => initialized.wallet,
        Ok(None) => {
            if let Err(error) =
                compensate_standalone_api_key_creation(state, &created.api_key_id).await
            {
                tracing::error!(
                    api_key_id = %created.api_key_id,
                    error = %redact_error_debug(&error),
                    "standalone API key wallet provisioning cleanup failed"
                );
                return Err(error);
            }
            return Ok(build_admin_api_keys_data_unavailable_response());
        }
        Err(error) => {
            if let Err(cleanup_error) =
                compensate_standalone_api_key_creation(state, &created.api_key_id).await
            {
                tracing::error!(
                    api_key_id = %created.api_key_id,
                    error = %redact_error_debug(&cleanup_error),
                    "standalone API key wallet provisioning cleanup failed"
                );
            }
            return Err(error);
        }
    };
    let created = if feature_settings.is_some() {
        let updated = state
            .data()
            .set_standalone_api_key_feature_settings(&created.api_key_id, feature_settings.clone())
            .await
            .map_err(data_layer_error)?;
        if updated.is_some() {
            state.invalidate_auth_context_cache();
        }
        updated.unwrap_or(created)
    } else {
        created
    };

    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            Json(json!({
                "id": created.api_key_id,
                "key": plaintext_key,
                "name": created.name,
                "key_display": masked_user_api_key_display(state, &created),
                "is_standalone": true,
                "is_active": created.is_active,
                "rate_limit": created.rate_limit,
                "concurrent_limit": created.concurrent_limit,
                "allowed_providers": created.allowed_providers,
                "allowed_api_formats": created.allowed_api_formats,
                "allowed_models": created.allowed_models,
                "expires_at": format_optional_instant_rfc3339(created.expires_at),
                "auto_delete_on_expiry": created.auto_delete_on_expiry,
                "feature_settings": created.feature_settings,
                "wallet": serialize_admin_system_users_export_wallet(Some(&wallet)),
                "message": "独立余额Key创建成功，请妥善保存完整密钥，后续将无法查看",
            }))
            .into_response(),
            "admin_standalone_api_key_created",
            "create_standalone_api_key",
            "api_key",
            &created.api_key_id,
        ),
    ))
}

pub(super) async fn build_admin_update_api_key_response<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Response<Body>, ContractError> {
    if !state.data().has_auth_api_key_writer() {
        return Ok(build_admin_api_keys_data_unavailable_response());
    }

    let Some(api_key_id) = admin_api_keys_id_from_path(request_context.path()) else {
        return Ok(build_admin_api_keys_data_unavailable_response());
    };
    let Some(request_body) = request_body else {
        return Ok(build_admin_api_keys_bad_request_response(
            "请求数据验证失败",
        ));
    };
    let raw_payload = match serde_json::from_slice::<serde_json::Value>(request_body) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => {
            return Ok(build_admin_api_keys_bad_request_response(
                "请求数据验证失败",
            ));
        }
    };
    let patch = match AdminStandaloneApiKeyUpdatePatch::from_object(raw_payload) {
        Ok(value) => value,
        Err(_) => {
            return Ok(build_admin_api_keys_bad_request_response(
                "请求数据验证失败",
            ));
        }
    };
    let null_unlimited_balance =
        patch.contains("unlimited_balance") && patch.is_null("unlimited_balance");
    let null_auto_delete_on_expiry =
        patch.contains("auto_delete_on_expiry") && patch.is_null("auto_delete_on_expiry");
    let (field_presence, payload) = patch.into_parts();
    let feature_settings = if field_presence.contains("feature_settings") {
        match normalize_admin_feature_settings(payload.feature_settings.flatten()) {
            Ok(value) => Some(value),
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        }
    } else {
        None
    };
    if null_unlimited_balance {
        return Ok(build_admin_api_keys_bad_request_response(
            "unlimited_balance 必须是布尔值",
        ));
    }
    if null_auto_delete_on_expiry {
        return Ok(build_admin_api_keys_bad_request_response(
            "auto_delete_on_expiry 必须是布尔值",
        ));
    }
    if payload.expire_days.is_some() {
        return Ok(build_admin_api_keys_bad_request_response(
            "expire_days 暂不支持，请改用 expires_at",
        ));
    }

    let Some(existing) = state
        .data()
        .find_auth_api_key_export_standalone_record_by_id(&api_key_id)
        .await
        .map_err(data_layer_error)?
    else {
        return Ok(build_admin_api_keys_not_found_response());
    };

    let name = match normalize_admin_optional_api_key_name(payload.name) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
    };
    if payload.rate_limit.is_some_and(|value| value < 0) {
        return Ok(build_admin_api_keys_bad_request_response(
            "rate_limit 必须大于等于 0",
        ));
    }
    let concurrent_limit =
        match normalize_optional_api_key_concurrent_limit(payload.concurrent_limit) {
            Ok(value) => value,
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        };
    let allowed_providers = if field_presence.contains("allowed_providers") {
        match normalize_admin_user_string_list(payload.allowed_providers, "allowed_providers") {
            Ok(value) => Some(value),
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        }
    } else {
        None
    };
    let allowed_api_formats = if field_presence.contains("allowed_api_formats") {
        match normalize_admin_user_api_formats(payload.allowed_api_formats) {
            Ok(value) => Some(value),
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        }
    } else {
        None
    };
    let allowed_models = if field_presence.contains("allowed_models") {
        match normalize_admin_user_string_list(payload.allowed_models, "allowed_models") {
            Ok(value) => Some(value),
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        }
    } else {
        None
    };
    let ip_rules_present =
        field_presence.contains("ip_rules") || field_presence.contains("allowed_ips");
    let ip_rules = if ip_rules_present {
        match payload.ip_rules {
            Some(value) => match normalize_admin_user_ip_rules(value) {
                Ok(value) => Some(value),
                Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
            },
            None => Some(None),
        }
    } else {
        None
    };
    let effective_expires_at_unix_secs = if field_presence.contains("expires_at") {
        match parse_standalone_api_key_expires_at(payload.expires_at.as_deref()) {
            Ok(value) => value,
            Err(detail) => return Ok(build_admin_api_keys_bad_request_response(detail)),
        }
    } else {
        // The update record takes the expiry as epoch seconds, so the stored
        // instant is narrowed here, at the write boundary.
        existing
            .expires_at
            .map(|value| value.timestamp().max(0) as u64)
    };
    let effective_auto_delete_on_expiry = if field_presence.contains("auto_delete_on_expiry") {
        payload.auto_delete_on_expiry.unwrap_or(false)
    } else {
        existing.auto_delete_on_expiry
    };
    if effective_auto_delete_on_expiry && effective_expires_at_unix_secs.is_none() {
        return Ok(build_admin_api_keys_bad_request_response(
            "设置 auto_delete_on_expiry 前必须提供 expires_at",
        ));
    }

    let mut wallet = state
        .find_wallet(
            aether_data_contracts::repository::wallet::WalletLookupKey::ApiKeyId(&api_key_id),
        )
        .await?;
    let wants_wallet_limit_change =
        field_presence.contains("unlimited_balance") && may_adjust_wallet_balances(request_context);
    if field_presence.contains("unlimited_balance") && !wants_wallet_limit_change {
        warn_dropped_wallet_fields(
            request_context,
            "update_api_key",
            Some(&api_key_id),
            &["unlimited_balance"],
        );
    }
    if wants_wallet_limit_change {
        if !state.has_auth_wallet_write_capability() {
            return Ok(build_admin_api_keys_data_unavailable_response());
        }
        let desired_unlimited = payload.unlimited_balance.unwrap_or(false);
        let desired_limit_mode = if desired_unlimited {
            "unlimited"
        } else {
            "finite"
        };
        wallet = match wallet {
            Some(existing_wallet)
                if existing_wallet
                    .limit_mode
                    .eq_ignore_ascii_case(desired_limit_mode) =>
            {
                Some(existing_wallet)
            }
            Some(_) => {
                state
                    .update_auth_api_key_wallet_limit_mode(&api_key_id, desired_limit_mode)
                    .await?
            }
            None => {
                // The app wrapper this branch used to call
                // (`initialize_auth_api_key_wallet`) dropped the auth caches after
                // creating the wallet; the `_with_outcome` variant does not, so the
                // drop is explicit here. Without it a freshly limited key keeps the
                // stale snapshot.
                let initialized = state
                    .initialize_auth_api_key_wallet_with_outcome(
                        &api_key_id,
                        0.0,
                        desired_unlimited,
                    )
                    .await?;
                if initialized.is_some() {
                    state.invalidate_auth_context_cache();
                }
                initialized.map(|outcome| outcome.wallet)
            }
        };
    }

    let updated = state
        .data()
        .update_standalone_api_key_basic(
            aether_data_contracts::repository::auth::UpdateStandaloneApiKeyBasicRecord {
                api_key_id: api_key_id.clone(),
                key_encrypted: None,
                key_encrypted_present: false,
                name,
                name_present: field_presence.contains("name"),
                force_capabilities: None,
                rate_limit_present: field_presence.contains("rate_limit"),
                rate_limit: payload.rate_limit,
                concurrent_limit_present: field_presence.contains("concurrent_limit"),
                concurrent_limit,
                allowed_providers,
                allowed_api_formats,
                allowed_models,
                ip_rules,
                expires_at_present: field_presence.contains("expires_at"),
                expires_at_unix_secs: if field_presence.contains("expires_at") {
                    effective_expires_at_unix_secs
                } else {
                    None
                },
                auto_delete_on_expiry_present: field_presence.contains("auto_delete_on_expiry"),
                auto_delete_on_expiry: effective_auto_delete_on_expiry,
            },
        )
        .await
        .map_err(data_layer_error)?;
    let Some(updated) = updated else {
        return Ok(build_admin_api_keys_data_unavailable_response());
    };
    state.invalidate_auth_context_cache();
    let updated = if let Some(feature_settings) = feature_settings {
        let patched = state
            .data()
            .set_standalone_api_key_feature_settings(&api_key_id, feature_settings)
            .await
            .map_err(data_layer_error)?;
        if patched.is_some() {
            state.invalidate_auth_context_cache();
        }
        patched.unwrap_or(updated)
    } else {
        updated
    };

    if wallet.is_none() {
        wallet = state
            .find_wallet(
                aether_data_contracts::repository::wallet::WalletLookupKey::ApiKeyId(&api_key_id),
            )
            .await?;
    }
    let mut payload = build_admin_api_key_detail_payload(state, &updated, wallet.as_ref());
    payload["message"] = json!("API密钥已更新");
    Ok(attach_admin_audit_response(
        Json(payload).into_response(),
        "admin_standalone_api_key_updated",
        "update_standalone_api_key",
        "api_key",
        &api_key_id,
    ))
}

pub(super) async fn build_admin_toggle_api_key_response<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Response<Body>, ContractError> {
    if !state.data().has_auth_api_key_writer() {
        return Ok(build_admin_api_keys_data_unavailable_response());
    }

    let Some(api_key_id) = admin_api_keys_id_from_path(request_context.path()) else {
        return Ok(build_admin_api_keys_data_unavailable_response());
    };

    let requested_active = match request_body {
        None => None,
        Some(request_body) if request_body.is_empty() => None,
        Some(request_body) => {
            match serde_json::from_slice::<AdminStandaloneApiKeyToggleRequest>(request_body) {
                Ok(value) => value.is_active,
                Err(_) => {
                    return Ok(build_admin_api_keys_bad_request_response(
                        "请求数据验证失败",
                    ));
                }
            }
        }
    };

    let Some(snapshot) = state
        .data()
        .list_auth_api_key_snapshots_by_ids(std::slice::from_ref(&api_key_id))
        .await
        .map_err(data_layer_error)?
        .into_iter()
        .find(|snapshot| snapshot.api_key_id == api_key_id)
    else {
        return Ok(build_admin_api_keys_not_found_response());
    };
    if !snapshot.api_key_is_standalone {
        return Ok(build_admin_api_keys_bad_request_response("仅支持独立密钥"));
    }

    let is_active = requested_active.unwrap_or(!snapshot.api_key_is_active);
    let updated = state
        .data()
        .set_standalone_api_key_active(&api_key_id, is_active)
        .await
        .map_err(data_layer_error)?;
    let Some(updated) = updated else {
        return Ok(build_admin_api_keys_not_found_response());
    };
    state.invalidate_auth_context_cache();

    Ok(attach_admin_audit_response(
        Json(json!({
            "id": updated.api_key_id,
            "is_active": updated.is_active,
            "message": if updated.is_active { "API密钥已启用" } else { "API密钥已禁用" },
        }))
        .into_response(),
        "admin_standalone_api_key_toggled",
        "toggle_standalone_api_key",
        "api_key",
        &api_key_id,
    ))
}

pub(super) async fn build_admin_delete_api_key_response<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    if !state.data().has_auth_api_key_writer() {
        return Ok(build_admin_api_keys_data_unavailable_response());
    }

    let Some(api_key_id) = admin_api_keys_id_from_path(request_context.path()) else {
        return Ok(build_admin_api_keys_data_unavailable_response());
    };

    let deleted = state
        .data()
        .delete_standalone_api_key(&api_key_id)
        .await
        .map_err(data_layer_error)?;
    if !deleted {
        return Ok(build_admin_api_keys_not_found_response());
    }
    state.invalidate_auth_context_cache();

    Ok(attach_admin_audit_response(
        Json(json!({ "message": "API密钥已删除" })).into_response(),
        "admin_standalone_api_key_deleted",
        "delete_standalone_api_key",
        "api_key",
        &api_key_id,
    ))
}

#[cfg(test)]
mod tests {
    use super::normalize_standalone_initial_balance;

    #[test]
    fn standalone_key_creation_requires_an_explicit_wallet_mode() {
        // The regression: both fields absent used to mean "unlimited", so a typo
        // or an old client silently created a key without spending limits.
        assert!(normalize_standalone_initial_balance(None, None).is_err());

        assert_eq!(
            normalize_standalone_initial_balance(Some(12.5), None).expect("funded key"),
            (12.5, false)
        );
        assert_eq!(
            normalize_standalone_initial_balance(None, Some(true)).expect("unlimited key"),
            (0.0, true)
        );
        // Asking for a finite wallet without saying how much is still nonsense.
        assert!(normalize_standalone_initial_balance(None, Some(false)).is_err());
        assert!(normalize_standalone_initial_balance(Some(0.0), None).is_err());
        assert!(normalize_standalone_initial_balance(Some(f64::INFINITY), None).is_err());
    }
}

/// Rotate a key's secret in place, keeping its id, limits, wallet and usage.
///
/// Works for standalone keys and for a user's own keys; the caller is an
/// administrator, so the ownership predicate is not part of the update.
pub(super) async fn build_admin_refresh_api_key_response<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    if !state.data().has_auth_api_key_writer() {
        return Ok(build_admin_api_keys_data_unavailable_response());
    }
    let Some(api_key_id) = admin_api_keys_refresh_id_from_path(request_context.path()) else {
        return Ok(build_admin_api_keys_not_found_response());
    };
    let Some(existing) = state
        .data()
        .list_auth_api_key_export_records_by_ids(std::slice::from_ref(&api_key_id))
        .await
        .map_err(data_layer_error)?
        .into_iter()
        .find(|record| record.api_key_id == api_key_id)
    else {
        return Ok(build_admin_api_keys_not_found_response());
    };

    let plaintext_key = aether_admin_users::generate_admin_user_api_key_plaintext();
    let next_key_hash = aether_admin_users::hash_admin_user_api_key(&plaintext_key);
    let Ok(next_key_encrypted) = seal_auth_api_key_secret(
        state.secret_key_ring(),
        &existing.user_id,
        &api_key_id,
        &next_key_hash,
        existing.is_standalone,
        &plaintext_key,
    ) else {
        return Ok(build_admin_api_keys_bad_request_response("API密钥加密失败"));
    };

    let rotated = state
        .data()
        .rotate_auth_api_key_secret(
            aether_data_contracts::repository::auth::RotateAuthApiKeySecretRecord {
                api_key_id: api_key_id.clone(),
                user_id: None,
                expected_key_hash: existing.key_hash.clone(),
                next_key_hash,
                next_key_encrypted,
                scope: aether_data_contracts::repository::auth::ApiKeyRotationScope::Admin,
            },
        )
        .await
        .map_err(data_layer_error)?;
    let Some(rotated) = rotated else {
        return Ok((
            http::StatusCode::CONFLICT,
            Json(json!({ "detail": "该密钥刚被其他请求刷新，请重试" })),
        )
            .into_response());
    };
    state.invalidate_auth_context_cache();

    let display = open_auth_api_key_secret(state.secret_key_ring(), &rotated)
        .map(|projection| masked_gateway_api_key_display(Some(projection.plaintext.as_str())))
        .unwrap_or_else(|_| "****".to_string());
    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            Json(json!({
                "id": rotated.api_key_id,
                "name": rotated.name,
                "key": plaintext_key,
                "key_display": display,
                "message": "API密钥已刷新",
            }))
            .into_response(),
            "admin_api_key_refreshed",
            "refresh_api_key",
            "api_key",
            &api_key_id,
        ),
    ))
}
