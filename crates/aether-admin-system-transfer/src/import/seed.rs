use super::*;

pub async fn seed_imported_oauth_pool_score<H: SystemTransferHost>(
    state: &H,
    provider_id: &str,
    key: &aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey,
    now_unix_secs: u64,
) -> Result<(), ContractError> {
    let provider_id = provider_id.to_string();
    let provider = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id))
        .await?
        .pop();
    let Some(provider) = provider else {
        return Ok(());
    };
    let Some(pool_config) = admin_provider_pool_config(&provider) else {
        return Ok(());
    };
    if !key.is_active || key.provider_id != provider.id {
        return Ok(());
    }

    let upsert = build_provider_key_pool_score_upsert(
        key,
        provider.provider_type.as_str(),
        None,
        now_unix_secs,
        pool_config.score_rules,
    );
    state
        .upsert_pool_member_score_with_mode(upsert, PoolMemberScoreUpsertMode::OAuthRecovery)
        .await
        .map_err(|error| {
            ContractError::Internal(format!(
                "failed to recover OAuth pool score for key '{}': {error}",
                key.id
            ))
        })?;
    Ok(())
}

pub(crate) fn build_import_provider_model_record(
    provider_id: &str,
    existing_id: Option<&str>,
    existing: Option<&aether_data_contracts::repository::global_models::StoredAdminProviderModel>,
    global_model_id: &str,
    item: &ImportedProviderModel,
    credentials_not_exported: bool,
) -> Result<UpsertAdminProviderModelRecord, String> {
    let provider_model_name = trim_required(&item.provider_model_name, "provider_model_name")?;
    let provider_model_mappings = normalize_json_array(
        prepare_imported_secret_safe_json(
            existing.and_then(|model| model.provider_model_mappings.as_ref()),
            item.provider_model_mappings.clone(),
            credentials_not_exported,
        ),
        "provider_model_mappings",
    )?;
    let price_per_request = normalize_optional_price(item.price_per_request, "price_per_request")?;
    let tiered_pricing = normalize_json_object(
        prepare_imported_secret_safe_json(
            existing.and_then(|model| model.tiered_pricing.as_ref()),
            item.tiered_pricing.clone(),
            credentials_not_exported,
        ),
        "tiered_pricing",
    )?;
    let config = normalize_json_object(
        prepare_imported_secret_safe_json(
            existing.and_then(|model| model.config.as_ref()),
            item.config.clone(),
            credentials_not_exported,
        ),
        "config",
    )?;

    UpsertAdminProviderModelRecord::new(
        existing_id
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string()),
        provider_id.to_string(),
        global_model_id.to_string(),
        provider_model_name,
        provider_model_mappings,
        price_per_request,
        tiered_pricing,
        item.supports_vision,
        item.supports_function_calling,
        item.supports_streaming,
        item.supports_extended_thinking,
        item.supports_image_generation,
        item.is_active,
        true,
        config,
    )
    .map_err(|err| err.to_string())
}

pub(crate) fn build_imported_oauth_provider_record(
    oauth_provider: &ImportedOAuthProvider,
    client_secret_encrypted: EncryptedSecretUpdate,
) -> Result<UpsertOAuthProviderConfigRecord, String> {
    let record = UpsertOAuthProviderConfigRecord {
        provider_type: trim_required(&oauth_provider.provider_type, "provider_type")?,
        display_name: trim_required(&oauth_provider.display_name, "display_name")?,
        client_id: trim_required(&oauth_provider.client_id, "client_id")?,
        client_secret_encrypted,
        authorization_url_override: oauth_provider
            .authorization_url_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        token_url_override: oauth_provider
            .token_url_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        userinfo_url_override: oauth_provider
            .userinfo_url_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        scopes: normalize_string_list(oauth_provider.scopes.clone()),
        redirect_uri: trim_required(&oauth_provider.redirect_uri, "redirect_uri")?,
        frontend_callback_url: trim_required(
            &oauth_provider.frontend_callback_url,
            "frontend_callback_url",
        )?,
        attribute_mapping: normalize_json_object(
            oauth_provider.attribute_mapping.clone(),
            "attribute_mapping",
        )?,
        extra_config: normalize_json_object(oauth_provider.extra_config.clone(), "extra_config")?,
        icon_url: None,
        is_enabled: oauth_provider.is_enabled,
    };
    record.validate().map_err(|err| err.to_string())?;
    Ok(record)
}

pub(crate) fn find_imported_provider_key_index<H: SystemTransferHost>(
    state: &H,
    imported_key: &ImportedProviderKey,
    auth_type: &str,
    normalized_auth_config: Option<&Value>,
    existing_keys: &[aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey],
) -> Result<Option<usize>, String> {
    if auth_type == "api_key" {
        let target_key = imported_key
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        for (index, existing_key) in existing_keys.iter().enumerate() {
            let decrypted_existing = open_provider_catalog_key_credential(
                state,
                existing_key,
                ProviderCatalogCredentialField::ApiKey,
                existing_key.encrypted_api_key.as_deref(),
            )?;
            if target_key
                .zip(decrypted_existing.as_deref())
                .is_some_and(|(target, decrypted)| decrypted == target)
            {
                return Ok(Some(index));
            }
        }
        Ok(None)
    } else if matches!(auth_type, "service_account" | "vertex_ai") {
        let target_email = imported_service_account_email(normalized_auth_config);
        for (index, existing_key) in existing_keys.iter().enumerate() {
            let existing_email = imported_existing_provider_auth_config(state, existing_key)?
                .and_then(|config| {
                    config
                        .get("client_email")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(ToOwned::to_owned)
                });
            if target_email
                .as_deref()
                .zip(existing_email.as_deref())
                .is_some_and(|(target, existing)| target == existing)
            {
                return Ok(Some(index));
            }
        }
        Ok(None)
    } else {
        Ok(
            build_import_key_match_name(imported_key).and_then(|target_name| {
                existing_keys.iter().position(|existing_key| {
                    existing_key
                        .auth_type
                        .trim()
                        .eq_ignore_ascii_case(auth_type)
                        && existing_key.name == target_name
                })
            }),
        )
    }
}

pub(crate) fn imported_existing_provider_auth_config<H: SystemTransferHost>(
    state: &H,
    key: &aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey,
) -> Result<Option<Map<String, Value>>, String> {
    let Some(plaintext) = open_provider_catalog_key_credential(
        state,
        key,
        ProviderCatalogCredentialField::AuthConfig,
        key.encrypted_auth_config.as_deref(),
    )?
    else {
        return Ok(None);
    };
    let value = serde_json::from_str::<Value>(&plaintext).map_err(|_| {
        format!(
            "Provider Key '{}' 已保存的 auth_config 不是有效 JSON",
            key.name
        )
    })?;
    value.as_object().cloned().map(Some).ok_or_else(|| {
        format!(
            "Provider Key '{}' 已保存的 auth_config 不是 JSON 对象",
            key.name
        )
    })
}

pub(crate) fn prevalidate_imported_provider_key_uniqueness<H: SystemTransferHost>(
    state: &H,
    imported_key: &ImportedProviderKey,
    auth_type: &str,
    normalized_auth_config: Option<&Value>,
    existing_keys: &[aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey],
) -> Result<(), String> {
    if matches!(auth_type, "api_key" | "bearer") {
        let Some(target_key) = imported_key
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Ok(());
        };
        let target_key = target_key.to_string();
        for existing in existing_keys.iter().filter(|existing| {
            matches!(
                existing.auth_type.trim().to_ascii_lowercase().as_str(),
                "api_key" | "bearer"
            )
        }) {
            let Some(decrypted) = open_provider_catalog_key_credential(
                state,
                existing,
                ProviderCatalogCredentialField::ApiKey,
                existing.encrypted_api_key.as_deref(),
            )?
            else {
                continue;
            };
            if decrypted != "__placeholder__" && decrypted == target_key {
                return Err(format!(
                    "该 API Key 已存在于当前 Provider 中（名称: {}）",
                    existing.name
                ));
            }
        }
    }

    if auth_type == "service_account" {
        let Some(target_email) = imported_service_account_email(normalized_auth_config) else {
            return Ok(());
        };
        let target_email = target_email.to_string();
        for existing in existing_keys.iter().filter(|existing| {
            matches!(
                existing.auth_type.trim().to_ascii_lowercase().as_str(),
                "service_account" | "vertex_ai"
            )
        }) {
            let Some(existing_email) = imported_existing_provider_auth_config(state, existing)?
                .and_then(|config| {
                    config
                        .get("client_email")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(ToOwned::to_owned)
                })
            else {
                continue;
            };
            if existing_email == target_email {
                return Err(format!(
                    "该 Service Account ({target_email}) 已存在于当前 Provider 中（名称: {}）",
                    existing.name
                ));
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub(crate) struct AdminSystemUsersImportStats {
    pub(crate) user_groups: AdminSystemConfigImportCounter,
    pub(crate) users: AdminSystemConfigImportCounter,
    pub(crate) api_keys: AdminSystemConfigImportCounter,
    pub(crate) standalone_keys: AdminSystemConfigImportCounter,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) usage_aggregates: Option<AdminSystemUsageAggregateImportSummary>,
    pub(crate) errors: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ImportedWalletTarget {
    pub(crate) recharge_balance: f64,
    pub(crate) gift_balance: f64,
    pub(crate) limit_mode: String,
    pub(crate) currency: String,
    pub(crate) status: String,
    pub(crate) total_recharged: f64,
    pub(crate) total_consumed: f64,
    pub(crate) total_refunded: f64,
    pub(crate) total_adjusted: f64,
    pub(crate) updated_at: Option<u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct SimulatedImportedUser {
    pub(crate) id: String,
    pub(crate) email: Option<String>,
    pub(crate) username: String,
    pub(crate) role: String,
    pub(crate) existed_before_import: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct SimulatedImportedApiKey {
    pub(crate) owner_id: String,
    pub(crate) is_standalone: bool,
    pub(crate) target_id: String,
    pub(crate) existed_before_import: bool,
}

pub(crate) fn replace_simulated_imported_user(
    users_by_id: &mut BTreeMap<String, SimulatedImportedUser>,
    email_owners: &mut BTreeMap<String, String>,
    username_owners: &mut BTreeMap<String, String>,
    released_emails: &mut BTreeSet<String>,
    released_usernames: &mut BTreeSet<String>,
    user: SimulatedImportedUser,
) {
    if let Some(previous) = users_by_id.remove(&user.id) {
        if previous.email != user.email
            && previous
                .email
                .as_ref()
                .is_some_and(|email| email_owners.get(email) == Some(&previous.id))
        {
            let previous_email = previous.email.as_deref().unwrap();
            email_owners.remove(previous_email);
            released_emails.insert(previous_email.to_string());
        }
        if previous.username != user.username
            && username_owners.get(&previous.username) == Some(&previous.id)
        {
            username_owners.remove(&previous.username);
            released_usernames.insert(previous.username);
        }
    }
    if let Some(email) = user.email.as_ref() {
        released_emails.remove(email);
        email_owners.insert(email.clone(), user.id.clone());
    }
    released_usernames.remove(&user.username);
    username_owners.insert(user.username.clone(), user.id.clone());
    users_by_id.insert(user.id.clone(), user);
}

pub(crate) fn simulated_imported_user_id_by_identifier(
    email_owners: &BTreeMap<String, String>,
    username_owners: &BTreeMap<String, String>,
    identifier: &str,
) -> Option<String> {
    email_owners
        .get(identifier)
        .or_else(|| username_owners.get(identifier))
        .cloned()
}

pub(crate) fn simulated_imported_user_from_auth_record(
    user: &aether_data_contracts::repository::users::StoredUserAuthRecord,
) -> SimulatedImportedUser {
    SimulatedImportedUser {
        id: user.id.clone(),
        email: user.email.clone(),
        username: user.username.clone(),
        role: user.role.clone(),
        existed_before_import: true,
    }
}

pub(crate) fn imported_system_export_version(
    version: Option<&Value>,
) -> Result<(u32, u32), String> {
    let Some(Value::String(version)) = version else {
        return Err("version 必须是 x.y 字符串".to_string());
    };
    let version = version.trim();
    if version.is_empty() {
        return Err("version 必须是 x.y 字符串".to_string());
    }
    let mut parts = version.split('.');
    let Some(major) = parts.next().and_then(|value| value.parse::<u32>().ok()) else {
        return Err("version 必须是 x.y 字符串".to_string());
    };
    let Some(minor) = parts.next().and_then(|value| value.parse::<u32>().ok()) else {
        return Err("version 必须是 x.y 字符串".to_string());
    };
    Ok((major, minor))
}

pub(crate) fn validate_imported_system_users_export_version(
    version: Option<&Value>,
) -> Result<(u32, u32), String> {
    let Some(Value::String(raw_version)) = version else {
        return Err("version 必须是 x.y 字符串".to_string());
    };
    let normalized = raw_version.trim();
    if normalized.is_empty() {
        return Err("version 必须是 x.y 字符串".to_string());
    }
    let parsed = imported_system_export_version(version)?;
    if !ADMIN_SYSTEM_USERS_SUPPORTED_VERSIONS.contains(&normalized) {
        return Err(format!(
            "不支持的用户数据版本: {normalized}，支持的版本: {}",
            ADMIN_SYSTEM_USERS_SUPPORTED_VERSIONS.join(", ")
        ));
    }
    Ok(parsed)
}

pub(crate) fn usage_aggregate_import_mode(
    merge_mode: AdminImportMergeMode,
) -> AdminSystemUsageAggregateImportMode {
    match merge_mode {
        AdminImportMergeMode::Skip => AdminSystemUsageAggregateImportMode::Skip,
        AdminImportMergeMode::Overwrite => AdminSystemUsageAggregateImportMode::Overwrite,
        AdminImportMergeMode::Error => AdminSystemUsageAggregateImportMode::Error,
    }
}

pub(crate) fn imported_object_field<'a>(
    value: &'a Value,
    field_name: &str,
) -> Result<&'a Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("{field_name} 必须是对象"))
}

pub(crate) fn imported_optional_string(value: Option<&Value>) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        _ => Err("字段必须是字符串".to_string()),
    }
}

pub(crate) fn normalize_imported_system_user_role(
    value: Option<&Value>,
    mode: SystemImportMode,
) -> Result<Option<String>, String> {
    let raw_role = imported_optional_string(value)?.unwrap_or_else(|| "user".to_string());
    let role = aether_domain_users::normalize_assignable_user_role(&raw_role)
        .ok_or_else(|| format!("不支持的用户角色: {raw_role}"))?;

    if aether_domain_users::is_full_admin_role(role)
        || (aether_domain_users::is_audit_admin_role(role) && !mode.allows_audit_admin_restore())
    {
        return Ok(None);
    }

    Ok(Some(role.to_string()))
}

pub(crate) fn imported_existing_user_is_protected(role: &str, mode: SystemImportMode) -> bool {
    aether_domain_users::is_full_admin_role(role)
        || (aether_domain_users::is_audit_admin_role(role) && !mode.allows_audit_admin_restore())
}

pub(crate) fn validate_rollback_user_source_id(
    mode: SystemImportMode,
    source_user_id: Option<&str>,
) -> Result<(), String> {
    if mode.is_rollback_checkpoint() && source_user_id.is_none() {
        return Err(
            "回滚检查点中的用户必须包含稳定的 users[].id；拒绝按 email/username 猜测用户"
                .to_string(),
        );
    }
    Ok(())
}

const IMPORTED_CREDENTIAL_TOMBSTONE_PREFIX: &str = "$aether-import-revoked$";

/// A key imported with real credential material follows the payload's active
/// flag; a tombstoned (credential-free) import stays inactive so an unusable
/// key never looks live.
pub(crate) fn imported_api_key_active_state(
    mode: SystemImportMode,
    key_hash: &str,
    is_active: bool,
) -> bool {
    is_active
        && (mode.preserves_active_state()
            || !key_hash.starts_with(IMPORTED_CREDENTIAL_TOMBSTONE_PREFIX))
}

/// Active state to write for a key that already exists in this deployment. A payload without
/// credential material carries a tombstone hash, so its `is_active` flag says nothing about the key
/// running here; applying it disabled every usable key on an overwrite import.
pub(crate) fn imported_api_key_active_state_for_existing(
    mode: SystemImportMode,
    key_hash: &str,
    is_active: bool,
    existing_is_active: bool,
) -> bool {
    if key_hash.starts_with(IMPORTED_CREDENTIAL_TOMBSTONE_PREFIX) {
        return existing_is_active;
    }
    imported_api_key_active_state(mode, key_hash, is_active)
}

pub(crate) fn imported_credential_tombstone(identity: &str) -> String {
    let digest = hex::encode(Sha256::digest(identity.as_bytes()));
    let digest_length = 64usize.saturating_sub(IMPORTED_CREDENTIAL_TOMBSTONE_PREFIX.len());
    format!(
        "{IMPORTED_CREDENTIAL_TOMBSTONE_PREFIX}{}",
        &digest[..digest_length]
    )
}

pub(crate) fn imported_api_key_tombstone(api_key_id: &str) -> String {
    imported_credential_tombstone(&format!("api-key-id:{api_key_id}"))
}

pub(crate) fn imported_api_key_id_for_mode(
    source_api_key_id: Option<&str>,
    mode: SystemImportMode,
) -> String {
    if mode.is_rollback_checkpoint() {
        if let Some(source_api_key_id) = source_api_key_id {
            return source_api_key_id.to_string();
        }
    }
    Uuid::new_v4().to_string()
}

pub(crate) fn imported_password_tombstone() -> String {
    imported_credential_tombstone(&format!("password:{}", Uuid::new_v4()))
}

pub(crate) fn resolve_imported_password_hash(
    user: &Map<String, Value>,
) -> Result<Option<String>, String> {
    let password_hash = imported_optional_string(user.get("password_hash"))?;
    if password_hash
        .as_deref()
        .is_some_and(|value| !aether_data_contracts::repository::users::is_valid_bcrypt_hash(value))
    {
        return Err("导入数据中的 password_hash 不是有效的 bcrypt 哈希".to_string());
    }
    Ok(password_hash)
}

pub(crate) fn imported_optional_bool(value: Option<&Value>) -> Result<Option<bool>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        _ => Err("字段必须是布尔值".to_string()),
    }
}

pub(crate) fn imported_optional_i32(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<i32>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_i64()
            .ok_or_else(|| format!("{field_name} 必须是整数"))
            .and_then(|value| i32::try_from(value).map_err(|_| format!("{field_name} 超出范围")))
            .map(Some),
        _ => Err(format!("{field_name} 必须是整数")),
    }
}

pub(crate) fn imported_optional_u64(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<u64>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .ok_or_else(|| format!("{field_name} 必须是非负整数"))
            .map(Some),
        _ => Err(format!("{field_name} 必须是非负整数")),
    }
}

pub(crate) fn validate_imported_u64_storage(value: u64, field_name: &str) -> Result<(), String> {
    i64::try_from(value)
        .map(|_| ())
        .map_err(|_| format!("{field_name} 超出数据库整数范围"))
}

pub(crate) fn validate_imported_request_count(value: u64, field_name: &str) -> Result<(), String> {
    i32::try_from(value)
        .map(|_| ())
        .map_err(|_| format!("{field_name} 超出数据库请求计数范围"))
}

pub(crate) fn validate_imported_timestamp(value: u64, field_name: &str) -> Result<(), String> {
    validate_imported_u64_storage(value, field_name)?;
    chrono::DateTime::<chrono::Utc>::from_timestamp(value as i64, 0)
        .map(|_| ())
        .ok_or_else(|| format!("{field_name} 超出数据库时间范围"))
}

pub(crate) fn validate_imported_decimal_storage(
    value: f64,
    field_name: &str,
) -> Result<(), String> {
    if !value.is_finite() {
        return Err(format!("{field_name} 必须是有限数值"));
    }
    // PostgreSQL persists imported monetary values as NUMERIC(20,8).
    if value.abs() >= 1_000_000_000_000.0 {
        return Err(format!("{field_name} 超出数据库金额范围"));
    }
    Ok(())
}

pub(crate) fn imported_optional_f64(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<f64>, String> {
    let parsed = match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("{field_name} 必须是有限数值"))
            .map(Some),
        Some(Value::String(value)) => value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("{field_name} 必须是有限数值"))
            .map(Some),
        _ => Err(format!("{field_name} 必须是有限数值")),
    }?;
    if let Some(value) = parsed {
        validate_imported_decimal_storage(value, field_name)?;
    }
    Ok(parsed)
}

pub(crate) fn imported_optional_json_object(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<Value>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => Ok(Some(Value::Object(map.clone()))),
        _ => Err(format!("{field_name} 必须是对象")),
    }
}

pub(crate) fn imported_optional_value(value: Option<&Value>) -> Option<Value> {
    value.cloned().filter(|value| !value.is_null())
}

pub(crate) fn imported_optional_list_policy_mode(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<String>, String> {
    let Some(value) = imported_optional_string(value)? else {
        return Ok(None);
    };
    let value = value.to_ascii_lowercase();
    normalize_admin_list_policy_mode(&value)
        .map(Some)
        .map_err(|_| format!("{field_name} 不合法"))
}

pub(crate) fn imported_optional_rate_limit_policy_mode(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<String>, String> {
    let Some(value) = imported_optional_string(value)? else {
        return Ok(None);
    };
    let value = value.to_ascii_lowercase();
    normalize_admin_rate_limit_policy_mode(&value)
        .map(Some)
        .map_err(|_| format!("{field_name} 不合法"))
}

pub(crate) fn legacy_imported_list_policy_mode(values: &Option<Vec<String>>) -> String {
    if values.as_ref().is_some_and(|items| !items.is_empty()) {
        "specific".to_string()
    } else {
        "unrestricted".to_string()
    }
}

pub(crate) fn legacy_imported_rate_limit_policy_mode(value: Option<i32>) -> String {
    if value.is_some() {
        "custom".to_string()
    } else {
        "system".to_string()
    }
}

pub(crate) fn build_imported_user_usage_total_aggregates(
    users: &[Value],
    exported_at: Option<&Value>,
) -> Result<Vec<AdminSystemStatsUserDailyAggregate>, String> {
    let date_unix_secs = imported_export_day_unix_secs(exported_at);
    let mut rows = Vec::new();
    for (index, raw_user) in users.iter().enumerate() {
        let user = imported_object_field(raw_user, &format!("users[{index}]"))?;
        let Some(user_id) = imported_optional_string(user.get("id"))? else {
            continue;
        };
        let request_count = imported_optional_u64(user.get("request_count"), "request_count")?;
        let total_tokens = imported_optional_u64(user.get("total_tokens"), "total_tokens")?;
        if request_count.is_none() && total_tokens.is_none() {
            continue;
        }
        let total_requests = request_count.unwrap_or(0);
        let input_tokens = total_tokens.unwrap_or(0);
        if total_requests == 0 && input_tokens == 0 {
            continue;
        }
        rows.push(AdminSystemStatsUserDailyAggregate {
            user_id,
            username: imported_optional_string(user.get("username"))?,
            date_unix_secs,
            total_requests,
            success_requests: total_requests,
            error_requests: 0,
            input_tokens,
            output_tokens: 0,
            cache_creation_tokens: 0,
            cache_read_tokens: 0,
            total_cost: 0.0,
        });
    }
    Ok(rows)
}

pub(crate) fn build_imported_usage_aggregate_snapshot(
    value: Option<&Value>,
    supplemental_user_daily: &[AdminSystemStatsUserDailyAggregate],
) -> Result<AdminSystemUsageAggregateSnapshot, String> {
    let mut snapshot = match value {
        Some(value) if !value.is_null() => {
            serde_json::from_value::<AdminSystemUsageAggregateSnapshot>(value.clone())
                .map_err(|err| format!("usage_aggregates 格式无效: {err}"))?
        }
        _ => AdminSystemUsageAggregateSnapshot::default(),
    };
    let mut existing_user_totals = BTreeMap::<String, (u64, u64)>::new();
    for row in &snapshot.stats_user_daily {
        let total_tokens = row
            .input_tokens
            .saturating_add(row.output_tokens)
            .saturating_add(row.cache_creation_tokens)
            .saturating_add(row.cache_read_tokens);
        let entry = existing_user_totals
            .entry(row.user_id.clone())
            .or_insert((0, 0));
        entry.0 = entry.0.saturating_add(row.total_requests);
        entry.1 = entry.1.saturating_add(total_tokens);
    }
    for row in supplemental_user_daily {
        let existing = existing_user_totals
            .get(&row.user_id)
            .copied()
            .unwrap_or_default();
        let request_delta = row.total_requests.saturating_sub(existing.0);
        let token_delta = row.input_tokens.saturating_sub(existing.1);
        if request_delta == 0 && token_delta == 0 {
            continue;
        }
        if let Some(existing_row) = snapshot
            .stats_user_daily
            .iter_mut()
            .rev()
            .find(|existing_row| existing_row.user_id == row.user_id)
        {
            existing_row.total_requests = existing_row.total_requests.saturating_add(request_delta);
            existing_row.success_requests =
                existing_row.success_requests.saturating_add(request_delta);
            existing_row.input_tokens = existing_row.input_tokens.saturating_add(token_delta);
        } else {
            let mut row = row.clone();
            row.total_requests = request_delta;
            row.success_requests = request_delta;
            row.input_tokens = token_delta;
            snapshot.stats_user_daily.push(row);
        }
    }
    Ok(snapshot)
}

pub(crate) fn validate_imported_usage_aggregate_storage(
    snapshot: &AdminSystemUsageAggregateSnapshot,
) -> Result<(), String> {
    macro_rules! validate_fields {
        ($row:expr, $prefix:expr, [$($field:ident),+ $(,)?]) => {
            $(validate_imported_u64_storage(
                $row.$field,
                &format!("{}.{}", $prefix, stringify!($field)),
            )?;)+
        };
    }

    for (index, row) in snapshot.stats_daily.iter().enumerate() {
        let prefix = format!("usage_aggregates.stats_daily[{index}]");
        validate_imported_timestamp(row.date_unix_secs, &format!("{prefix}.date_unix_secs"))?;
        validate_imported_request_count(row.total_requests, &format!("{prefix}.total_requests"))?;
        validate_imported_request_count(
            row.success_requests,
            &format!("{prefix}.success_requests"),
        )?;
        validate_imported_request_count(row.error_requests, &format!("{prefix}.error_requests"))?;
        validate_fields!(
            row,
            prefix,
            [
                input_tokens,
                output_tokens,
                cache_creation_tokens,
                cache_read_tokens,
            ]
        );
        validate_imported_decimal_storage(row.total_cost, &format!("{prefix}.total_cost"))?;
        validate_imported_decimal_storage(
            row.actual_total_cost,
            &format!("{prefix}.actual_total_cost"),
        )?;
    }
    for (index, row) in snapshot.stats_user_daily.iter().enumerate() {
        let prefix = format!("usage_aggregates.stats_user_daily[{index}]");
        validate_imported_timestamp(row.date_unix_secs, &format!("{prefix}.date_unix_secs"))?;
        validate_imported_request_count(row.total_requests, &format!("{prefix}.total_requests"))?;
        validate_imported_request_count(
            row.success_requests,
            &format!("{prefix}.success_requests"),
        )?;
        validate_imported_request_count(row.error_requests, &format!("{prefix}.error_requests"))?;
        validate_fields!(
            row,
            prefix,
            [
                input_tokens,
                output_tokens,
                cache_creation_tokens,
                cache_read_tokens,
            ]
        );
        validate_imported_decimal_storage(row.total_cost, &format!("{prefix}.total_cost"))?;
    }
    for (index, row) in snapshot.stats_daily_api_key.iter().enumerate() {
        let prefix = format!("usage_aggregates.stats_daily_api_key[{index}]");
        validate_imported_timestamp(row.date_unix_secs, &format!("{prefix}.date_unix_secs"))?;
        validate_imported_request_count(row.total_requests, &format!("{prefix}.total_requests"))?;
        validate_imported_request_count(
            row.success_requests,
            &format!("{prefix}.success_requests"),
        )?;
        validate_imported_request_count(row.error_requests, &format!("{prefix}.error_requests"))?;
        validate_fields!(
            row,
            prefix,
            [
                input_tokens,
                output_tokens,
                cache_creation_tokens,
                cache_read_tokens,
            ]
        );
        validate_imported_decimal_storage(row.total_cost, &format!("{prefix}.total_cost"))?;
    }
    Ok(())
}

pub(crate) fn validate_imported_usage_aggregate_dimensions(
    snapshot: &AdminSystemUsageAggregateSnapshot,
    user_id_map: &BTreeMap<String, String>,
    api_key_id_map: &BTreeMap<String, String>,
) -> Result<(), String> {
    let mut seen_daily = BTreeSet::new();
    for row in &snapshot.stats_daily {
        if !seen_daily.insert(row.date_unix_secs) {
            return Err(format!(
                "stats_daily aggregate already exists for date_unix_secs={}",
                row.date_unix_secs
            ));
        }
    }
    let mut seen_user_daily = BTreeSet::new();
    for row in &snapshot.stats_user_daily {
        let Some(target_user_id) = user_id_map.get(&row.user_id) else {
            continue;
        };
        if !seen_user_daily.insert((target_user_id.clone(), row.date_unix_secs)) {
            return Err(format!(
                "stats_user_daily aggregate already exists for date_unix_secs={}",
                row.date_unix_secs
            ));
        }
    }
    let mut seen_api_key_daily = BTreeSet::new();
    for row in &snapshot.stats_daily_api_key {
        let Some(target_api_key_id) = api_key_id_map.get(&row.api_key_id) else {
            continue;
        };
        if !seen_api_key_daily.insert((target_api_key_id.clone(), row.date_unix_secs)) {
            return Err(format!(
                "stats_daily_api_key aggregate already exists for date_unix_secs={}",
                row.date_unix_secs
            ));
        }
    }
    Ok(())
}

pub(crate) fn insert_imported_id_mapping(
    mappings: &mut BTreeMap<String, String>,
    source_id: String,
    target_id: String,
    field_name: &str,
) -> Result<(), String> {
    if mappings.contains_key(&source_id) {
        return Err(format!("{field_name} 在导入文档中重复: {source_id}"));
    }
    mappings.insert(source_id, target_id);
    Ok(())
}

/// Lift an imported epoch-second instant (the export's `updated_at` format)
/// back into the instant the wallet row stores.
pub(crate) fn imported_instant_from_unix_secs(unix_secs: u64) -> chrono::DateTime<chrono::Utc> {
    let seconds = i64::try_from(unix_secs).unwrap_or(i64::MAX);
    chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0)
        .unwrap_or(chrono::DateTime::<chrono::Utc>::MAX_UTC)
}

pub(crate) fn imported_export_day_unix_secs(exported_at: Option<&Value>) -> u64 {
    imported_optional_string(exported_at)
        .ok()
        .flatten()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
        .map(|value| unix_day_start_secs(value.timestamp()))
        .unwrap_or_else(|| unix_day_start_secs(chrono::Utc::now().timestamp()))
}

pub(crate) fn unix_day_start_secs(timestamp: i64) -> u64 {
    let timestamp = timestamp.max(0) as u64;
    timestamp - (timestamp % 86_400)
}

pub(crate) fn imported_rfc3339_to_unix_secs(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<u64>, String> {
    let Some(value) = imported_optional_string(value)? else {
        return Ok(None);
    };
    let parsed_timestamp = chrono::DateTime::parse_from_rfc3339(&value)
        .map(|parsed| parsed.timestamp())
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(&value, "%Y-%m-%dT%H:%M:%S%.f")
                .map(|parsed| parsed.and_utc().timestamp())
        })
        .map_err(|_| format!("{field_name} 必须是 RFC3339 时间"))?;
    Ok(Some(parsed_timestamp.max(0) as u64))
}

pub(crate) fn imported_string_list_from_value(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<Vec<String>>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value {
        Value::Null => Ok(None),
        Value::Array(items) => Ok(Some(
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned)
                .collect(),
        )),
        _ => Err(format!("{field_name} 必须是字符串列表")),
    }
}

pub(crate) fn normalize_imported_user_string_list(
    object: &Map<String, Value>,
    field_name: &str,
) -> Result<Option<Vec<String>>, String> {
    normalize_admin_user_string_list(
        imported_string_list_from_value(object.get(field_name), field_name)?,
        field_name,
    )
}

pub(crate) fn normalize_imported_user_api_formats(
    object: &Map<String, Value>,
    field_name: &str,
) -> Result<Option<Vec<String>>, String> {
    normalize_admin_user_api_formats(imported_string_list_from_value(
        object.get(field_name),
        field_name,
    )?)
}

pub(crate) fn imported_ip_rules_field(
    object: &Map<String, Value>,
) -> (&'static str, Option<&Value>) {
    if let Some(value) = object.get("ip_rules") {
        ("ip_rules", Some(value))
    } else {
        ("allowed_ips", object.get("allowed_ips"))
    }
}

pub(crate) fn imported_ip_rules_present(object: &Map<String, Value>) -> bool {
    object.contains_key("ip_rules") || object.contains_key("allowed_ips")
}

pub(crate) fn normalize_imported_user_ip_rules(
    object: &Map<String, Value>,
) -> Result<Option<Vec<String>>, String> {
    let (field_name, value) = imported_ip_rules_field(object);
    normalize_admin_user_ip_rules(imported_string_list_from_value(value, field_name)?)
}

pub(crate) fn build_imported_user_group_record(
    group: &Map<String, Value>,
    field_name: &str,
) -> Result<
    (
        Option<String>,
        String,
        aether_data_contracts::repository::users::UpsertUserGroupRecord,
    ),
    String,
> {
    let export_id = imported_optional_string(group.get("id"))?;
    let name = imported_optional_string(group.get("name"))?
        .ok_or_else(|| format!("{field_name}.name 不能为空"))?;
    let name = aether_data_contracts::repository::users::normalize_user_group_name(&name);
    if name.is_empty() {
        return Err(format!("{field_name}.name 不能为空"));
    }
    let description = imported_optional_string(group.get("description"))?;
    let allowed_providers = normalize_imported_user_string_list(group, "allowed_providers")?;
    let allowed_api_formats = normalize_imported_user_api_formats(group, "allowed_api_formats")?;
    let allowed_models = normalize_imported_user_string_list(group, "allowed_models")?;
    let rate_limit = imported_optional_i32(group.get("rate_limit"), "rate_limit")?;

    let allowed_providers_mode = imported_optional_list_policy_mode(
        group.get("allowed_providers_mode"),
        "allowed_providers_mode",
    )?
    .unwrap_or_else(|| {
        if group.contains_key("allowed_providers") {
            legacy_imported_list_policy_mode(&allowed_providers)
        } else {
            "inherit".to_string()
        }
    });
    let allowed_api_formats_mode = imported_optional_list_policy_mode(
        group.get("allowed_api_formats_mode"),
        "allowed_api_formats_mode",
    )?
    .unwrap_or_else(|| {
        if group.contains_key("allowed_api_formats") {
            legacy_imported_list_policy_mode(&allowed_api_formats)
        } else {
            "inherit".to_string()
        }
    });
    let allowed_models_mode = imported_optional_list_policy_mode(
        group.get("allowed_models_mode"),
        "allowed_models_mode",
    )?
    .unwrap_or_else(|| {
        if group.contains_key("allowed_models") {
            legacy_imported_list_policy_mode(&allowed_models)
        } else {
            "inherit".to_string()
        }
    });
    let rate_limit_mode =
        imported_optional_rate_limit_policy_mode(group.get("rate_limit_mode"), "rate_limit_mode")?
            .unwrap_or_else(|| {
                if group.contains_key("rate_limit") {
                    legacy_imported_rate_limit_policy_mode(rate_limit)
                } else {
                    "inherit".to_string()
                }
            });

    let normalized_name = name.to_ascii_lowercase();

    Ok((
        export_id,
        normalized_name,
        aether_data_contracts::repository::users::UpsertUserGroupRecord {
            name,
            description,
            priority: 0,
            allowed_providers,
            allowed_providers_mode,
            allowed_api_formats,
            allowed_api_formats_mode,
            allowed_models,
            allowed_models_mode,
            rate_limit,
            rate_limit_mode,
        },
    ))
}

pub(crate) fn resolve_imported_user_group_ids(
    user: &Map<String, Value>,
    imported_group_id_map: &BTreeMap<String, String>,
    imported_group_name_map: &BTreeMap<String, String>,
    groups_by_name: &BTreeMap<String, aether_data_contracts::repository::users::StoredUserGroup>,
) -> Result<Vec<String>, String> {
    let raw_group_ids =
        imported_string_list_from_value(user.get("group_ids"), "group_ids")?.unwrap_or_default();
    let raw_group_names = imported_string_list_from_value(user.get("group_names"), "group_names")?
        .unwrap_or_default();
    let mut group_ids = BTreeSet::new();
    for raw_group_id in raw_group_ids {
        if let Some(group_id) = imported_group_id_map.get(&raw_group_id) {
            group_ids.insert(group_id.clone());
            continue;
        }
        group_ids.insert(raw_group_id);
    }
    for raw_group_name in raw_group_names {
        let normalized_name =
            aether_data_contracts::repository::users::normalize_user_group_name(&raw_group_name)
                .to_ascii_lowercase();
        if normalized_name.is_empty() {
            continue;
        }
        if let Some(group_id) = imported_group_name_map.get(&normalized_name) {
            group_ids.insert(group_id.clone());
            continue;
        }
        if let Some(group) = groups_by_name.get(&normalized_name) {
            group_ids.insert(group.id.clone());
        }
    }
    Ok(group_ids.into_iter().collect())
}

pub(crate) fn normalize_imported_wallet_target(
    wallet: Option<&Map<String, Value>>,
    unlimited: bool,
) -> Result<ImportedWalletTarget, String> {
    let gift_balance = imported_optional_f64(
        wallet.and_then(|map| map.get("gift_balance")),
        "wallet.gift_balance",
    )?
    .unwrap_or(0.0)
    .max(0.0);
    let recharge_balance = if let Some(map) = wallet {
        if map.contains_key("recharge_balance") {
            imported_optional_f64(map.get("recharge_balance"), "wallet.recharge_balance")?
                .unwrap_or(0.0)
        } else if map.contains_key("refundable_balance") {
            imported_optional_f64(map.get("refundable_balance"), "wallet.refundable_balance")?
                .unwrap_or(0.0)
        } else {
            let total_balance =
                imported_optional_f64(map.get("balance"), "wallet.balance")?.unwrap_or(0.0);
            total_balance - gift_balance
        }
    } else {
        0.0
    };
    let limit_mode = if let Some(map) = wallet {
        if let Some(mode) = imported_optional_string(map.get("limit_mode"))? {
            match mode.to_ascii_lowercase().as_str() {
                "finite" => "finite".to_string(),
                "unlimited" => "unlimited".to_string(),
                _ => return Err("wallet.limit_mode 仅支持 finite / unlimited".to_string()),
            }
        } else if imported_optional_bool(map.get("unlimited"))?.unwrap_or(unlimited) {
            "unlimited".to_string()
        } else {
            "finite".to_string()
        }
    } else if unlimited {
        "unlimited".to_string()
    } else {
        "finite".to_string()
    };
    let currency = imported_optional_string(wallet.and_then(|map| map.get("currency")))?
        .unwrap_or_else(|| "USD".to_string());
    let status = imported_optional_string(wallet.and_then(|map| map.get("status")))?
        .unwrap_or_else(|| "active".to_string());
    if currency.chars().count() > 3 {
        return Err("wallet.currency 最多允许 3 个字符".to_string());
    }
    if status.chars().count() > 20 {
        return Err("wallet.status 最多允许 20 个字符".to_string());
    }
    let imported_total_recharged = imported_optional_f64(
        wallet.and_then(|map| map.get("total_recharged")),
        "wallet.total_recharged",
    )?;
    let total_recharged = imported_total_recharged.unwrap_or_else(|| recharge_balance.max(0.0));
    if total_recharged < 0.0 {
        return Err("wallet.total_recharged 必须是非负有限数值".to_string());
    }
    let imported_total_consumed = imported_optional_f64(
        wallet.and_then(|map| map.get("total_consumed")),
        "wallet.total_consumed",
    )?;
    let total_consumed = imported_total_consumed.unwrap_or(0.0);
    if total_consumed < 0.0 {
        return Err("wallet.total_consumed 必须是非负有限数值".to_string());
    }
    let imported_total_refunded = imported_optional_f64(
        wallet.and_then(|map| map.get("total_refunded")),
        "wallet.total_refunded",
    )?;
    let total_refunded = imported_total_refunded.unwrap_or(0.0);
    if total_refunded < 0.0 {
        return Err("wallet.total_refunded 必须是非负有限数值".to_string());
    }
    let total_adjusted = imported_optional_f64(
        wallet.and_then(|map| map.get("total_adjusted")),
        "wallet.total_adjusted",
    )?
    .unwrap_or(gift_balance);
    let updated_at = imported_rfc3339_to_unix_secs(
        wallet.and_then(|map| map.get("updated_at")),
        "wallet.updated_at",
    )?;

    for (field_name, value) in [
        ("wallet.recharge_balance", recharge_balance),
        ("wallet.gift_balance", gift_balance),
        ("wallet.total_recharged", total_recharged),
        ("wallet.total_consumed", total_consumed),
        ("wallet.total_refunded", total_refunded),
        ("wallet.total_adjusted", total_adjusted),
    ] {
        validate_imported_decimal_storage(value, field_name)?;
    }

    Ok(ImportedWalletTarget {
        recharge_balance,
        gift_balance,
        limit_mode,
        currency,
        status,
        total_recharged,
        total_consumed,
        total_refunded,
        total_adjusted,
        updated_at,
    })
}
