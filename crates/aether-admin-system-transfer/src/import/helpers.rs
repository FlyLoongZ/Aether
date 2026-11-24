use super::*;

pub(crate) fn synthetic_rollback_export_row(
    auth: &aether_data_contracts::repository::users::StoredUserAuthRecord,
    model_capability_settings: Option<Value>,
    feature_settings: Option<Value>,
) -> Result<aether_data_contracts::repository::users::StoredUserExportRow, ContractError> {
    aether_data_contracts::repository::users::StoredUserExportRow::new(
        auth.id.clone(),
        auth.email.clone(),
        auth.email_verified,
        auth.username.clone(),
        auth.password_hash.clone(),
        auth.role.clone(),
        auth.auth_source.clone(),
        model_capability_settings,
        auth.is_active,
    )
    .map(|row| row.with_feature_settings(feature_settings))
    .map_err(|err| ContractError::Internal(err.to_string()))
}

/// Records rows created by one aggregate import invocation.  A post-failure full-table diff is
/// unsafe because ordinary admin mutations may run concurrently with the aggregate operation;
/// only these IDs are eligible for compensation.
#[derive(Debug, Default)]
pub(crate) struct AggregateMutationJournal {
    pub(crate) global_model_ids: BTreeSet<String>,
    pub(crate) provider_ids: BTreeSet<String>,
    pub(crate) provider_endpoint_ids: BTreeSet<(String, String)>,
    pub(crate) provider_key_ids: BTreeSet<(String, String)>,
    pub(crate) provider_model_ids: BTreeSet<(String, String)>,
    pub(crate) oauth_provider_types: BTreeSet<String>,
    pub(crate) system_config_keys: BTreeSet<String>,
    pub(crate) created_ldap_config: Option<StoredLdapModuleConfig>,
    pub(crate) user_group_ids: BTreeSet<String>,
    pub(crate) user_ids: BTreeSet<String>,
    pub(crate) user_wallet_snapshots: BTreeMap<(String, String), StoredWalletSnapshot>,
    pub(crate) api_key_wallet_snapshots: BTreeMap<(String, String), StoredWalletSnapshot>,
    pub(crate) existing_user_wallets: BTreeMap<(String, String), ExistingWalletMutation>,
    pub(crate) existing_api_key_wallets: BTreeMap<(String, String), ExistingWalletMutation>,
    pub(crate) existing_users: BTreeMap<String, ExistingUserMutation>,
    pub(crate) existing_user_groups: BTreeMap<String, ExistingUserGroupMutation>,
    pub(crate) existing_user_api_keys: BTreeMap<(String, String), ExistingApiKeyMutation>,
    pub(crate) existing_standalone_api_keys: BTreeMap<String, ExistingApiKeyMutation>,
    pub(crate) user_api_key_ids: BTreeSet<(String, String)>,
    pub(crate) standalone_api_key_ids: BTreeSet<String>,
}

/// Result of compensating config rows created by one aggregate import.  LDAP is tracked
/// separately because its checkpoint restore can overwrite a configuration written by another
/// admin while the import was running.
pub(crate) struct ConfigCleanupOutcome {
    pub(crate) result: Result<(), ContractError>,
    pub(crate) skip_ldap_restore: bool,
}

pub(crate) fn invalid_request(detail: impl Into<String>) -> (http::StatusCode, Value) {
    (
        http::StatusCode::BAD_REQUEST,
        json!({ "detail": detail.into() }),
    )
}

pub(crate) fn normalize_imported_system_config_key(key: &str) -> String {
    let normalized = normalize_admin_system_config_key(key);
    if normalized.eq_ignore_ascii_case(ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY) {
        ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY.to_string()
    } else {
        normalized
    }
}

pub(crate) fn build_admin_system_data_import_part_body(
    root: &Map<String, Value>,
    field_name: &str,
    merge_mode: AdminImportMergeMode,
) -> Result<Bytes, (http::StatusCode, Value)> {
    let mut part = match root.get(field_name) {
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return Err(invalid_request(format!("{field_name} 必须是对象"))),
        None => return Err(invalid_request(format!("{field_name} 为必填字段"))),
    };

    let merge_mode_value = serde_json::to_value(merge_mode)
        .map_err(|err| invalid_request(format!("merge_mode 序列化失败: {err}")))?;
    part.insert("merge_mode".to_string(), merge_mode_value);

    serde_json::to_vec(&Value::Object(part))
        .map(Bytes::from)
        .map_err(|err| invalid_request(format!("{field_name} 序列化失败: {err}")))
}

#[cfg(test)]
pub(crate) fn build_aggregate_rollback_body(
    checkpoint: &Value,
    is_config: bool,
) -> Result<Bytes, ContractError> {
    build_aggregate_rollback_body_with_options(checkpoint, is_config, false)
}

/// Build the user half of an aggregate rollback without carrying wallet data.
///
/// Wallet rows are compensated through the journal's owner-checked CAS path; feeding the
/// checkpoint's wallet fields through the regular importer would overwrite unconditionally.
#[cfg(test)]
pub(crate) fn build_aggregate_users_rollback_body(
    checkpoint: &Value,
) -> Result<Bytes, ContractError> {
    let mut object = checkpoint.as_object().cloned().ok_or_else(|| {
        ContractError::Internal("aggregate rollback checkpoint must be a JSON object".to_string())
    })?;
    object.insert("merge_mode".to_string(), json!("overwrite"));

    // Usage aggregates and denormalized counters are runtime state. Replaying them during
    // compensation could erase requests completed while the failed import was running.
    object.remove("usage_aggregates");

    if let Some(users) = object.get_mut("users") {
        let Value::Array(users) = users else {
            return Err(ContractError::Internal(
                "aggregate users rollback checkpoint users must be an array".to_string(),
            ));
        };
        for (index, user) in users.iter_mut().enumerate() {
            let Some(user) = user.as_object_mut() else {
                return Err(ContractError::Internal(format!(
                    "aggregate users rollback checkpoint users[{index}] must be an object"
                )));
            };
            user.remove("request_count");
            user.remove("total_tokens");
            user.remove("wallet");
            if let Some(api_keys) = user.get_mut("api_keys") {
                let Value::Array(api_keys) = api_keys else {
                    return Err(ContractError::Internal(format!(
                        "aggregate users rollback checkpoint users[{index}].api_keys must be an array"
                    )));
                };
                for (key_index, api_key) in api_keys.iter_mut().enumerate() {
                    let Some(api_key) = api_key.as_object_mut() else {
                        return Err(ContractError::Internal(format!(
                            "aggregate users rollback checkpoint users[{index}].api_keys[{key_index}] must be an object"
                        )));
                    };
                    api_key.remove("total_requests");
                    api_key.remove("total_tokens");
                    api_key.remove("total_cost_usd");
                    api_key.remove("wallet");
                }
            }
        }
    }

    if let Some(standalone_keys) = object.get_mut("standalone_keys") {
        let Value::Array(standalone_keys) = standalone_keys else {
            return Err(ContractError::Internal(
                "aggregate users rollback checkpoint standalone_keys must be an array".to_string(),
            ));
        };
        for (index, key) in standalone_keys.iter_mut().enumerate() {
            let Some(key) = key.as_object_mut() else {
                return Err(ContractError::Internal(format!(
                    "aggregate users rollback checkpoint standalone_keys[{index}] must be an object"
                )));
            };
            key.remove("total_requests");
            key.remove("total_tokens");
            key.remove("total_cost_usd");
            key.remove("wallet");
        }
    }

    serde_json::to_vec(&Value::Object(object))
        .map(Bytes::from)
        .map_err(|err| {
            ContractError::Internal(format!(
                "serialize aggregate users rollback checkpoint: {err}"
            ))
        })
}

pub(crate) fn build_aggregate_rollback_body_with_options(
    checkpoint: &Value,
    is_config: bool,
    skip_ldap_config: bool,
) -> Result<Bytes, ContractError> {
    let mut object = checkpoint.as_object().cloned().ok_or_else(|| {
        ContractError::Internal("aggregate rollback checkpoint must be a JSON object".to_string())
    })?;
    object.insert("merge_mode".to_string(), json!("overwrite"));
    if is_config {
        // Proxy nodes are deployment-local and are deliberately not restored by the admin
        // config importer. Excluding them also prevents a rollback from changing local routing
        // resources while it is restoring the portable catalog.
        object.insert("proxy_nodes".to_string(), Value::Array(Vec::new()));
        if skip_ldap_config {
            // A failed owner-checked LDAP delete means another writer may have changed or
            // recreated the row. Missing the field makes the config importer leave that row
            // untouched while still restoring every unrelated config section.
            object.remove("ldap_config");
        }
    }
    serde_json::to_vec(&Value::Object(object))
        .map(Bytes::from)
        .map_err(|err| {
            ContractError::Internal(format!("serialize aggregate rollback checkpoint: {err}"))
        })
}

pub(crate) fn aggregate_rollback_failure(
    phase: &str,
    original_kind: &'static str,
    rollback: ContractError,
) -> ContractError {
    let rollback_kind = contract_error_kind(&rollback);
    tracing::error!(
        phase,
        original_kind,
        rollback_kind,
        "aggregate system import failed and compensation failed"
    );
    ContractError::Internal(format!(
        "aggregate system import compensation failed in {phase}"
    ))
}

/// The log category for an error that already crossed the crate boundary.
///
/// It names two kinds: `Client` is what the app called the caller's fault, and everything else
/// arrives as `Internal`. The compensation path only logs this.
pub(crate) fn contract_error_kind(error: &ContractError) -> &'static str {
    match error {
        ContractError::Client { .. } => "client",
        ContractError::Internal(_) => "internal",
    }
}

pub(crate) fn aggregate_rollback_error(
    phase: &str,
    original: ContractError,
    rollback: ContractError,
) -> ContractError {
    aggregate_rollback_failure(phase, contract_error_kind(&original), rollback)
}

pub(crate) fn aggregate_rollback_http_error(
    phase: &str,
    original: &(http::StatusCode, Value),
    rollback: ContractError,
) -> ContractError {
    let original_kind = if original.0.is_client_error() {
        "http_client_error"
    } else {
        "http_server_error"
    };
    aggregate_rollback_failure(phase, original_kind, rollback)
}

pub(crate) fn combine_rollback_results(
    first: Result<(), ContractError>,
    second: Result<(), ContractError>,
    phase: &str,
) -> Result<(), ContractError> {
    match (first, second) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
        (Err(_), Err(_)) => Err(ContractError::Internal(format!(
            "multiple aggregate rollback operations failed in {phase}"
        ))),
    }
}

pub(crate) fn trim_required(value: &str, field_name: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{field_name} 不能为空"));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn normalize_optional_price(
    value: Option<f64>,
    field_name: &str,
) -> Result<Option<f64>, String> {
    let value = admin_provider_models_write_pure::normalize_optional_price(value, field_name)?;
    if let Some(value) = value {
        validate_imported_decimal_storage(value, field_name)?;
    }
    Ok(value)
}

pub(crate) fn normalize_supported_capabilities(value: Option<Vec<String>>) -> Option<Value> {
    normalize_string_list(value).map(|items| json!(items))
}

pub(crate) fn normalize_import_auth_config(value: Option<Value>) -> Result<Option<Value>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value {
        Value::Null => Ok(None),
        Value::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let parsed = serde_json::from_str::<Value>(trimmed)
                .map_err(|_| "auth_config 必须是 JSON 对象或 JSON 字符串".to_string())?;
            normalize_json_object(Some(parsed), "auth_config")
        }
        other => normalize_json_object(Some(other), "auth_config"),
    }
}

pub(crate) fn is_imported_redacted_secret(value: &str) -> bool {
    matches!(value.trim(), "***" | "********")
}

pub(crate) fn imported_value_contains_redacted_secret(value: &Value) -> bool {
    match value {
        Value::String(value) => is_imported_redacted_secret(value),
        Value::Array(items) => items.iter().any(imported_value_contains_redacted_secret),
        Value::Object(object) => object.values().any(imported_value_contains_redacted_secret),
        _ => false,
    }
}

pub(crate) fn imported_config_credentials_not_exported(
    root: &Map<String, Value>,
) -> Result<bool, String> {
    let Some(value) = root.get("credential_state") else {
        return Ok(false);
    };
    match value {
        Value::String(value) if value.trim() == ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED => {
            Ok(true)
        }
        _ => Err("配置导出 credential_state 无效".to_string()),
    }
}

pub(crate) fn contains_rule_redaction_marker(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(contains_rule_redaction_marker),
        Value::Object(object) => {
            object.iter().any(|(key, value)| {
                matches!(
                    key.as_str(),
                    "has_value" | "has_pattern" | "has_replacement"
                ) && value.as_bool() == Some(true)
            }) || object.values().any(contains_rule_redaction_marker)
        }
        _ => false,
    }
}

pub(crate) fn strip_imported_redaction_placeholders(value: Value) -> Option<Value> {
    match value {
        Value::String(value) if is_imported_redacted_secret(&value) => None,
        Value::Array(items) => Some(Value::Array(
            items
                .into_iter()
                .filter(|item| !contains_rule_redaction_marker(item))
                .filter_map(strip_imported_redaction_placeholders)
                .collect(),
        )),
        Value::Object(object) => Some(Value::Object(
            object
                .into_iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "has_credentials" | "has_value" | "has_pattern" | "has_replacement"
                    )
                })
                .filter_map(|(key, value)| {
                    strip_imported_redaction_placeholders(value).map(|value| (key, value))
                })
                .collect(),
        )),
        value => Some(value),
    }
}

pub(crate) fn prepare_imported_secret_safe_json(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
) -> Option<Value> {
    let incoming = incoming?;
    if !credentials_not_exported {
        return Some(incoming);
    }
    if let Some(existing) = existing {
        return strip_imported_redaction_placeholders(admin_restore_secret_safe_json(
            Some(existing),
            &incoming,
        ));
    }
    strip_imported_redaction_placeholders(incoming)
}

pub(crate) fn prepare_imported_secret_safe_rules(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
    restore: fn(Option<&Value>, &Value) -> Value,
) -> Option<Value> {
    let incoming = incoming?;
    if !credentials_not_exported {
        return Some(incoming);
    }

    let restored = existing
        .map(|existing| restore(Some(existing), &incoming))
        .unwrap_or_else(|| incoming.clone());
    let (Some(incoming_rules), Some(restored_rules)) = (incoming.as_array(), restored.as_array())
    else {
        return strip_imported_redaction_placeholders(restored);
    };

    Some(Value::Array(
        incoming_rules
            .iter()
            .zip(restored_rules)
            .filter_map(|(incoming_rule, restored_rule)| {
                let contains_placeholder = contains_rule_redaction_marker(incoming_rule)
                    || imported_value_contains_redacted_secret(incoming_rule);
                if contains_placeholder
                    && (existing.is_none()
                        || imported_value_contains_redacted_secret(restored_rule))
                {
                    return None;
                }
                strip_imported_redaction_placeholders(restored_rule.clone())
            })
            .collect(),
    ))
}

pub(crate) fn prepare_imported_secret_safe_header_rules(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
) -> Option<Value> {
    prepare_imported_secret_safe_rules(
        existing,
        incoming,
        credentials_not_exported,
        admin_restore_secret_safe_header_rules,
    )
}

pub(crate) fn prepare_imported_secret_safe_body_rules(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
) -> Option<Value> {
    prepare_imported_secret_safe_rules(
        existing,
        incoming,
        credentials_not_exported,
        admin_restore_secret_safe_body_rules,
    )
}

pub(crate) fn prepare_imported_secret_safe_proxy(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
    node_id_map: &BTreeMap<String, String>,
) -> Option<Value> {
    let incoming = remap_import_proxy(incoming, node_id_map)?;
    let incoming = if credentials_not_exported {
        if existing.is_some() {
            admin_restore_secret_safe_proxy(existing, &incoming)
        } else {
            strip_imported_redaction_placeholders(incoming)?
        }
    } else {
        incoming
    };
    Some(incoming)
}

pub(crate) fn prepare_imported_provider_config<H: SystemTransferHost>(
    state: &H,
    provider_id: &str,
    fallback_base_url: Option<&str>,
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
) -> Result<Option<Value>, String> {
    if credentials_not_exported {
        return normalize_json_object(
            prepare_imported_secret_safe_json(existing, incoming, true),
            "config",
        );
    }
    encrypt_imported_provider_config(state, provider_id, fallback_base_url, incoming)
}

pub(crate) fn imported_provider_ops_fallback_base_url(
    raw_provider: &Map<String, Value>,
) -> Option<String> {
    raw_provider
        .get("endpoints")
        .and_then(Value::as_array)
        .and_then(|endpoints| endpoints.first())
        .and_then(Value::as_object)
        .and_then(|endpoint| endpoint.get("base_url"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            raw_provider
                .get("website")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned)
        })
}

pub(crate) fn imported_provider_key_credentials_not_exported(item: &ImportedProviderKey) -> bool {
    item.credential_state.as_deref().map(str::trim)
        == Some(ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED)
}

pub(crate) fn validate_imported_provider_key_credential_state(
    item: &ImportedProviderKey,
) -> Result<bool, String> {
    let credentials_not_exported = imported_provider_key_credentials_not_exported(item);
    if item.credential_state.is_some() && !credentials_not_exported {
        return Err("Provider Key credential_state 无效".to_string());
    }
    if credentials_not_exported
        && (item
            .api_key
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
            || item.auth_config.is_some())
    {
        return Err("credential_state=not_exported 的 Provider Key 不允许包含凭据字段".to_string());
    }
    if item
        .api_key
        .as_deref()
        .is_some_and(is_imported_redacted_secret)
        || item
            .auth_config
            .as_ref()
            .is_some_and(imported_value_contains_redacted_secret)
    {
        return Err("Provider Key 脱敏占位符不能作为凭据导入".to_string());
    }
    Ok(credentials_not_exported)
}

pub(crate) fn encrypt_imported_provider_config<H: SystemTransferHost>(
    state: &H,
    provider_id: &str,
    fallback_base_url: Option<&str>,
    config: Option<Value>,
) -> Result<Option<Value>, String> {
    let Some(mut config) = normalize_json_object(config, "config")? else {
        return Ok(None);
    };
    let Some(provider_ops) = config
        .get_mut("provider_ops")
        .and_then(Value::as_object_mut)
    else {
        return Ok(Some(config));
    };
    let raw_base_url = provider_ops
        .get("base_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or(fallback_base_url)
        .ok_or_else(|| "RecoveryBackup Provider Ops 缺少 base_url".to_string())?;
    let destination =
        canonicalize_provider_ops_base_url(raw_base_url).map_err(ToString::to_string)?;
    provider_ops.insert(
        "base_url".to_string(),
        Value::String(destination.base_url().to_string()),
    );
    let binding = provider_ops_credential_binding_from_config(
        provider_id,
        provider_ops,
        destination.base_url(),
    )
    .map_err(ToString::to_string)?;
    let Some(credentials) = provider_ops
        .get_mut("connector")
        .and_then(Value::as_object_mut)
        .and_then(|connector| connector.get_mut("credentials"))
        .and_then(Value::as_object_mut)
    else {
        return Ok(Some(config));
    };

    for field in PROVIDER_OPS_TRANSIENT_SECRET_FIELDS
        .iter()
        .chain(PROVIDER_OPS_TRANSIENT_METADATA_FIELDS)
    {
        credentials.remove(*field);
    }
    for field in PROVIDER_OPS_PERSISTENT_SECRET_FIELDS {
        let Some(Value::String(raw)) = credentials.get_mut(*field) else {
            continue;
        };
        if raw.is_empty() {
            continue;
        }
        if is_imported_redacted_secret(raw) {
            return Err("Provider Ops 脱敏占位符不能作为凭据导入".to_string());
        }
        if raw.starts_with("aether-") {
            return Err(
                "RecoveryBackup Provider Ops 凭据必须是明文，不能包含密文 envelope".to_string(),
            );
        }
        let encrypted = seal_provider_ops_credential(state, &binding, field, raw)
            .map_err(ToString::to_string)?;
        *raw = encrypted;
    }

    Ok(Some(config))
}

pub(crate) fn remap_import_proxy(
    proxy: Option<Value>,
    node_id_map: &BTreeMap<String, String>,
) -> Option<Value> {
    let proxy = match proxy {
        Some(Value::Object(map)) if map.is_empty() => return None,
        Some(Value::Object(map)) => map,
        _ => return None,
    };
    let Some(Value::String(old_node_id)) = proxy.get("node_id") else {
        return Some(Value::Object(proxy));
    };
    let old_node_id = old_node_id.trim();
    if old_node_id.is_empty() {
        return Some(Value::Object(proxy));
    }
    let new_node_id = node_id_map.get(old_node_id)?;
    let mut remapped = proxy;
    remapped.insert("node_id".to_string(), json!(new_node_id));
    Some(Value::Object(remapped))
}

pub(crate) fn normalize_import_endpoint_format(value: &str) -> Result<String, String> {
    let normalized = match value.trim().to_ascii_lowercase().as_str() {
        "openai:cli" => "openai:responses",
        "openai:compact" => "openai:responses:compact",
        "openai_image" | "images" | "image" | "/v1/images/generations" | "/v1/images/edits" => {
            "openai:image"
        }
        "claude:chat" | "claude:cli" => "claude:messages",
        "gemini:chat" => "gemini:generate_content",
        _ => value.trim(),
    };
    admin_endpoint_signature_parts(normalized)
        .map(|(signature, _, _)| signature.to_string())
        .ok_or_else(|| format!("无效的 api_format: {value}"))
}

pub(crate) fn fixed_provider_import_endpoint_supported(
    provider_type: &str,
    api_format: &str,
) -> bool {
    aether_provider_transport::provider_types::fixed_provider_template(provider_type).is_none()
        || aether_provider_transport::provider_types::fixed_provider_endpoint_template_by_api_format(
            provider_type,
            api_format,
        )
        .is_some()
}

pub(crate) fn normalize_import_key_formats(
    item: &ImportedProviderKey,
    provider_endpoint_formats: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let source = item
        .api_formats
        .clone()
        .filter(|items| !items.is_empty())
        .or_else(|| {
            item.supported_endpoints
                .clone()
                .filter(|items| !items.is_empty())
        })
        .unwrap_or_else(|| provider_endpoint_formats.iter().cloned().collect());

    let mut normalized = Vec::new();
    let mut missing = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in source {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(api_format) = normalize_import_endpoint_format(trimmed) else {
            missing.push(trimmed.to_string());
            continue;
        };
        if !seen.insert(api_format.clone()) {
            continue;
        }
        if !provider_endpoint_formats.is_empty() && !provider_endpoint_formats.contains(&api_format)
        {
            missing.push(api_format);
            continue;
        }
        normalized.push(api_format);
    }

    (normalized, missing)
}

pub(crate) fn imported_key_auth_type(item: &ImportedProviderKey) -> String {
    item.auth_type
        .as_deref()
        .unwrap_or("api_key")
        .trim()
        .to_ascii_lowercase()
}

pub(crate) fn imported_service_account_email(config: Option<&Value>) -> Option<String> {
    match config {
        Some(Value::Object(map)) => map
            .get("client_email")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        Some(Value::String(raw)) => serde_json::from_str::<Value>(raw)
            .ok()
            .and_then(|value| imported_service_account_email(Some(&value))),
        _ => None,
    }
}

pub(crate) fn imported_provider_credential_identity(
    imported_key: &ImportedProviderKey,
    auth_type: &str,
    normalized_auth_config: Option<&Value>,
) -> Option<String> {
    if matches!(auth_type, "api_key" | "bearer") {
        return imported_key
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| format!("secret:{value}"));
    }
    if matches!(auth_type, "service_account" | "vertex_ai") {
        return imported_service_account_email(normalized_auth_config)
            .map(|email| format!("service_account:{email}"));
    }
    None
}

pub(crate) fn build_import_key_match_name(item: &ImportedProviderKey) -> Option<String> {
    item.name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn normalize_selected_import_key_format(
    value: &str,
    allowed_formats: &BTreeSet<String>,
) -> Option<String> {
    let normalized = normalize_import_endpoint_format(value).ok()?;
    allowed_formats.contains(&normalized).then_some(normalized)
}

pub(crate) fn normalize_import_key_format_scoped_list(
    value: Option<&Value>,
    normalized_api_formats: &[String],
) -> Option<Value> {
    let value = value?;
    let Value::Array(items) = value else {
        return Some(value.clone());
    };
    let allowed_formats = normalized_api_formats
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::new();
    for item in items {
        let Some(raw) = item
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let Some(api_format) = normalize_selected_import_key_format(raw, &allowed_formats) else {
            continue;
        };
        if seen.insert(api_format.clone()) {
            normalized.push(json!(api_format));
        }
    }
    Some(Value::Array(normalized))
}

pub(crate) fn normalize_import_key_format_scoped_object(
    value: Option<&Value>,
    normalized_api_formats: &[String],
) -> Option<Value> {
    let value = value?;
    let Value::Object(map) = value else {
        return Some(value.clone());
    };
    let allowed_formats = normalized_api_formats
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut normalized = Map::new();
    for (key, value) in map {
        let Some(api_format) = normalize_selected_import_key_format(key, &allowed_formats) else {
            continue;
        };
        normalized.insert(api_format, value.clone());
    }
    Some(Value::Object(normalized))
}

pub(crate) fn normalize_import_key_raw_payload(
    raw_key: &Map<String, Value>,
    auth_type: &str,
    normalized_api_formats: &[String],
    normalized_auth_config: Option<Value>,
    credentials_not_exported: bool,
) -> Map<String, Value> {
    let mut payload = raw_key.clone();
    payload.remove("credential_state");
    if credentials_not_exported {
        payload.remove("api_key");
        payload.remove("auth_config");
    }
    if auth_type == "oauth" {
        payload.remove("api_key");
    }
    payload.insert("api_formats".to_string(), json!(normalized_api_formats));
    if let Some(auth_type_by_format) = normalize_import_key_format_scoped_object(
        raw_key.get("auth_type_by_format"),
        normalized_api_formats,
    ) {
        payload.insert("auth_type_by_format".to_string(), auth_type_by_format);
    }
    if let Some(allow_auth_channel_mismatch_formats) = normalize_import_key_format_scoped_list(
        raw_key.get("allow_auth_channel_mismatch_formats"),
        normalized_api_formats,
    ) {
        payload.insert(
            "allow_auth_channel_mismatch_formats".to_string(),
            allow_auth_channel_mismatch_formats,
        );
    }
    if !credentials_not_exported {
        if let Some(auth_config) = normalized_auth_config {
            payload.insert("auth_config".to_string(), auth_config);
        } else if raw_key.contains_key("auth_config") {
            payload.insert("auth_config".to_string(), Value::Null);
        }
    }
    payload
}

pub(crate) fn apply_imported_oauth_key_credentials<H: SystemTransferHost>(
    state: &H,
    provider_type: &str,
    previous_codex_credential_generation: Option<&str>,
    raw_key: &Map<String, Value>,
    normalized_auth_config: Option<&Value>,
    record: &mut aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey,
) -> Result<bool, String> {
    let previous_encrypted_api_key = record.encrypted_api_key.clone();
    let previous_encrypted_auth_config = record.encrypted_auth_config.clone();
    let mut credentials_supplied = false;
    let mut api_key_supplied = false;
    if let Some(api_key_value) = raw_key.get("api_key") {
        let plaintext = api_key_value
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if plaintext.is_some_and(is_imported_redacted_secret) {
            return Err("Provider Key 脱敏占位符不能作为凭据导入".to_string());
        }
        record.encrypted_api_key = match plaintext {
            Some(plaintext) => {
                credentials_supplied = true;
                api_key_supplied = true;
                Some(seal_provider_catalog_key_credential(
                    state,
                    &record.provider_id,
                    &record.id,
                    ProviderCatalogCredentialField::ApiKey,
                    plaintext,
                )?)
            }
            None => None,
        };
    }

    if raw_key.contains_key("auth_config") {
        record.encrypted_auth_config = match normalized_auth_config {
            Some(auth_config) => {
                credentials_supplied |= imported_oauth_auth_config_has_credentials(auth_config);
                let plaintext =
                    serde_json::to_string(auth_config).map_err(|err| err.to_string())?;
                Some(seal_provider_catalog_key_credential(
                    state,
                    &record.provider_id,
                    &record.id,
                    ProviderCatalogCredentialField::AuthConfig,
                    &plaintext,
                )?)
            }
            None => None,
        };
    }
    record.expires_at = imported_oauth_expiry_after_import(
        record.expires_at,
        raw_key.contains_key("auth_config"),
        normalized_auth_config,
        api_key_supplied,
    );

    let credential_material_changed = record.encrypted_api_key != previous_encrypted_api_key
        || record.encrypted_auth_config != previous_encrypted_auth_config;
    if credentials_supplied {
        record.oauth_invalid_at = None;
        record.oauth_invalid_reason = None;
    }
    if credential_material_changed {
        ensure_codex_credential_generation_rotated(
            record,
            provider_type,
            previous_codex_credential_generation,
        );
    }

    Ok(credentials_supplied)
}

pub(crate) fn imported_oauth_auth_config_has_credentials(value: &Value) -> bool {
    const CREDENTIAL_FIELDS: &[&str] = &[
        "access_token",
        "accessToken",
        "api_key",
        "apiKey",
        "auth_token",
        "authToken",
        "cf_clearance",
        "cfClearance",
        "cf_cookies",
        "cfCookies",
        "cookie",
        "cookieHeader",
        "cookies",
        "id_token",
        "idToken",
        "refresh_token",
        "refreshToken",
        "session_token",
        "sessionToken",
        "sso_rw_token",
        "ssoRwToken",
        "sso_token",
        "ssoToken",
        "token",
    ];

    match value {
        Value::Object(object) => object.iter().any(|(key, value)| {
            (CREDENTIAL_FIELDS.contains(&key.as_str()) && imported_credential_value_present(value))
                || imported_oauth_auth_config_has_credentials(value)
        }),
        Value::Array(items) => items.iter().any(imported_oauth_auth_config_has_credentials),
        _ => false,
    }
}

pub(crate) fn imported_credential_value_present(value: &Value) -> bool {
    match value {
        Value::String(value) => !value.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(object) => !object.is_empty(),
        _ => false,
    }
}

/// Widens an epoch-seconds value into the stored instant form.
pub(crate) fn instant_from_unix_secs(unix_secs: u64) -> Option<chrono::DateTime<chrono::Utc>> {
    i64::try_from(unix_secs)
        .ok()
        .and_then(|secs| chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0))
}

pub(crate) fn imported_oauth_expires_at_unix_secs(
    normalized_auth_config: Option<&Value>,
) -> Option<u64> {
    let object = normalized_auth_config?.as_object()?;
    for field in ["expires_at", "expiresAt", "expiry", "exp"] {
        let Some(value) = object.get(field) else {
            continue;
        };
        match value {
            Value::Number(number) => {
                if let Some(expires_at) = number.as_u64() {
                    return Some(expires_at);
                }
            }
            Value::String(raw) => {
                if let Ok(expires_at) = raw.trim().parse::<u64>() {
                    return Some(expires_at);
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn imported_oauth_expiry_after_import(
    current: Option<chrono::DateTime<chrono::Utc>>,
    auth_config_present: bool,
    normalized_auth_config: Option<&Value>,
    api_key_supplied: bool,
) -> Option<chrono::DateTime<chrono::Utc>> {
    if auth_config_present {
        imported_oauth_expires_at_unix_secs(normalized_auth_config).and_then(instant_from_unix_secs)
    } else if api_key_supplied {
        None
    } else {
        current
    }
}
