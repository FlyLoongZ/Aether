use super::shared::{
    admin_api_keys_id_from_path, admin_api_keys_operator_id, build_admin_api_key_detail_payload,
    build_admin_api_keys_bad_request_response, build_admin_api_keys_data_unavailable_response,
    build_admin_api_keys_not_found_response, AdminStandaloneApiKeyCreateRequest,
    AdminStandaloneApiKeyToggleRequest, AdminStandaloneApiKeyUpdatePatch,
};
use crate::handlers::admin::request::{AdminAppState, AdminRequestContext};
use crate::handlers::admin::shared::{
    attach_admin_audit_response, mark_sensitive_admin_response_no_store,
    may_adjust_wallet_balances, warn_dropped_wallet_fields,
};
use crate::handlers::admin::users::{
    default_admin_user_api_key_name, format_optional_instant_rfc3339,
    generate_admin_user_api_key_plaintext, hash_admin_user_api_key, masked_user_api_key_display,
    normalize_admin_feature_settings, normalize_admin_optional_api_key_name,
    normalize_admin_user_api_formats, normalize_admin_user_ip_rules,
    normalize_admin_user_string_list,
};
use crate::handlers::shared::{
    normalize_optional_api_key_concurrent_limit, seal_auth_api_key_secret,
};
use crate::GatewayError;
use aether_admin::system::serialize_admin_system_users_export_wallet;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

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
async fn compensate_standalone_api_key_creation(
    state: &AdminAppState<'_>,
    api_key_id: &str,
) -> Result<(), GatewayError> {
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
            return Err(GatewayError::Internal(format!(
                "refusing to delete standalone API key {api_key_id}: wallet is still referenced"
            )));
        }
    }

    // Treat an already-removed key as an idempotent successful cleanup.  The
    // wallet owner check above prevents deleting a key while its funded wallet
    // remains attached.
    let _ = state.delete_standalone_api_key(api_key_id).await?;
    Ok(())
}

pub(super) async fn build_admin_create_api_key_response(
    state: &AdminAppState<'_>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Response<Body>, GatewayError> {
    if !state.has_auth_api_key_writer() || !state.has_auth_wallet_write_capability() {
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
        state.app(),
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

    let Some(created) = state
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
        .await?
    else {
        return Ok(build_admin_api_keys_data_unavailable_response());
    };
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
                    error = %crate::error::redact_error_debug(&error),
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
                    error = %crate::error::redact_error_debug(&cleanup_error),
                    "standalone API key wallet provisioning cleanup failed"
                );
            }
            return Err(error);
        }
    };
    let created = if feature_settings.is_some() {
        state
            .set_standalone_api_key_feature_settings(&created.api_key_id, feature_settings.clone())
            .await?
            .unwrap_or(created)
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

pub(super) async fn build_admin_update_api_key_response(
    state: &AdminAppState<'_>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Response<Body>, GatewayError> {
    if !state.has_auth_api_key_writer() {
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
        .find_auth_api_key_export_standalone_record_by_id(&api_key_id)
        .await?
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
                state
                    .initialize_auth_api_key_wallet(&api_key_id, 0.0, desired_unlimited)
                    .await?
            }
        };
    }

    let Some(updated) = state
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
        .await?
    else {
        return Ok(build_admin_api_keys_data_unavailable_response());
    };
    let updated = if let Some(feature_settings) = feature_settings {
        state
            .set_standalone_api_key_feature_settings(&api_key_id, feature_settings)
            .await?
            .unwrap_or(updated)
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

pub(super) async fn build_admin_toggle_api_key_response(
    state: &AdminAppState<'_>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Response<Body>, GatewayError> {
    if !state.has_auth_api_key_writer() {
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
        .list_auth_api_key_snapshots_by_ids(std::slice::from_ref(&api_key_id))
        .await?
        .into_iter()
        .find(|snapshot| snapshot.api_key_id == api_key_id)
    else {
        return Ok(build_admin_api_keys_not_found_response());
    };
    if !snapshot.api_key_is_standalone {
        return Ok(build_admin_api_keys_bad_request_response("仅支持独立密钥"));
    }

    let is_active = requested_active.unwrap_or(!snapshot.api_key_is_active);
    let Some(updated) = state
        .set_standalone_api_key_active(&api_key_id, is_active)
        .await?
    else {
        return Ok(build_admin_api_keys_not_found_response());
    };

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

pub(super) async fn build_admin_delete_api_key_response(
    state: &AdminAppState<'_>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, GatewayError> {
    if !state.has_auth_api_key_writer() {
        return Ok(build_admin_api_keys_data_unavailable_response());
    }

    let Some(api_key_id) = admin_api_keys_id_from_path(request_context.path()) else {
        return Ok(build_admin_api_keys_data_unavailable_response());
    };

    match state.delete_standalone_api_key(&api_key_id).await? {
        true => Ok(attach_admin_audit_response(
            Json(json!({ "message": "API密钥已删除" })).into_response(),
            "admin_standalone_api_key_deleted",
            "delete_standalone_api_key",
            "api_key",
            &api_key_id,
        )),
        false => Ok(build_admin_api_keys_not_found_response()),
    }
}

#[cfg(test)]
mod tests {
    use super::compensate_standalone_api_key_creation;
    use crate::data::GatewayDataState;
    use crate::handlers::admin::request::AdminAppState;
    use crate::state::AppState;
    use aether_data_contracts::repository::auth::{
        AuthApiKeyReadRepository, AuthApiKeyWriteRepository, CreateStandaloneApiKeyRecord,
    };
    use aether_data_contracts::repository::wallet::{StoredWalletSnapshot, WalletLookupKey};
    use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
    use std::sync::Arc;

    async fn seed_standalone_key(
        repository: &InMemoryAuthApiKeySnapshotRepository,
        api_key_id: &str,
    ) {
        repository
            .create_standalone_api_key(CreateStandaloneApiKeyRecord {
                user_id: "admin-user".to_string(),
                api_key_id: api_key_id.to_string(),
                key_hash: format!("hash-{api_key_id}"),
                key_encrypted: None,
                name: Some("test-key".to_string()),
                allowed_providers: None,
                allowed_api_formats: None,
                allowed_models: None,
                ip_rules: None,
                rate_limit: None,
                concurrent_limit: None,
                force_capabilities: None,
                is_active: true,
                expires_at_unix_secs: None,
                auto_delete_on_expiry: false,
                total_requests: 0,
                total_tokens: 0,
                total_cost_usd: 0.0,
            })
            .await
            .expect("key creation should succeed")
            .expect("key should be returned");
    }

    /// Fixtures spell instants as epoch seconds because that is how they read as
    /// data; the fields they build hold real instants.
    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
            .expect("test timestamp should be in range")
    }

    fn wallet_for_key(api_key_id: &str, balance: f64) -> StoredWalletSnapshot {
        StoredWalletSnapshot::new(
            format!("wallet-{api_key_id}"),
            None,
            Some(api_key_id.to_string()),
            balance,
            0.0,
            "finite".to_string(),
            "USD".to_string(),
            "active".to_string(),
            if balance > 0.0 { balance } else { 0.0 },
            0.0,
            0.0,
            0.0,
            ts(1),
        )
        .expect("wallet should build")
    }

    #[test]
    fn standalone_key_creation_requires_an_explicit_wallet_mode() {
        use super::normalize_standalone_initial_balance;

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

    #[tokio::test]
    async fn standalone_key_compensation_removes_unreferenced_wallet_and_key() {
        let api_key_id = "compensate-key";
        let repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::default());
        seed_standalone_key(&repository, api_key_id).await;
        let wallet = wallet_for_key(api_key_id, 0.0);
        let state = AppState::new()
            .expect("state should build")
            .with_auth_wallets_for_tests([wallet])
            .with_data_state_for_tests(GatewayDataState::with_auth_api_key_repository_for_tests(
                Arc::clone(&repository),
            ));
        let admin_state = AdminAppState::new(&state);

        compensate_standalone_api_key_creation(&admin_state, api_key_id)
            .await
            .expect("compensation should succeed");

        assert!(state
            .find_wallet(WalletLookupKey::ApiKeyId(api_key_id))
            .await
            .expect("wallet lookup should succeed")
            .is_none());
        assert!(repository
            .find_export_standalone_api_key_by_id(api_key_id)
            .await
            .expect("key lookup should succeed")
            .is_none());
    }

    #[tokio::test]
    async fn standalone_key_compensation_preserves_funded_wallet_and_key() {
        let api_key_id = "funded-compensate-key";
        let repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::default());
        seed_standalone_key(&repository, api_key_id).await;
        let wallet = wallet_for_key(api_key_id, 5.0);
        let state = AppState::new()
            .expect("state should build")
            .with_auth_wallets_for_tests([wallet])
            .with_data_state_for_tests(GatewayDataState::with_auth_api_key_repository_for_tests(
                Arc::clone(&repository),
            ));
        let admin_state = AdminAppState::new(&state);

        assert!(
            compensate_standalone_api_key_creation(&admin_state, api_key_id)
                .await
                .is_err()
        );
        assert!(state
            .find_wallet(WalletLookupKey::ApiKeyId(api_key_id))
            .await
            .expect("wallet lookup should succeed")
            .is_some());
        assert!(repository
            .find_export_standalone_api_key_by_id(api_key_id)
            .await
            .expect("key lookup should succeed")
            .is_some());
    }
}
