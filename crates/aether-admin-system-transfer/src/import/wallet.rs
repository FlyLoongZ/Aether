use super::*;

pub(crate) async fn import_admin_system_user_usage_aggregates<H: SystemTransferHost>(
    state: &H,
    value: Option<&Value>,
    supplemental_user_daily: &[AdminSystemStatsUserDailyAggregate],
    user_id_map: &BTreeMap<String, String>,
    api_key_id_map: &BTreeMap<String, String>,
    merge_mode: AdminImportMergeMode,
) -> Result<Option<AdminSystemUsageAggregateImportSummary>, ContractError> {
    let snapshot = build_imported_usage_aggregate_snapshot(value, supplemental_user_daily)
        .map_err(|message| ContractError::Client {
            status: 400,
            message,
        })?;
    if snapshot.stats_daily.is_empty()
        && snapshot.stats_user_daily.is_empty()
        && snapshot.stats_daily_api_key.is_empty()
    {
        return Ok(None);
    }
    state
        .import_admin_system_usage_aggregates(
            &snapshot,
            user_id_map,
            api_key_id_map,
            usage_aggregate_import_mode(merge_mode),
        )
        .await
        .map(Some)
        .map_err(Into::into)
}

pub(crate) async fn sync_imported_user_wallet<H: SystemTransferHost>(
    state: &H,
    user_id: &str,
    wallet_target: &ImportedWalletTarget,
    label: &str,
    mut mutation_journal: Option<&mut AggregateMutationJournal>,
) -> Result<(), ContractError> {
    let initialized = state
        .initialize_auth_user_wallet_with_outcome(user_id, 0.0, false)
        .await?;
    let Some(initialized) = initialized else {
        return Err(ContractError::Internal(format!(
            "failed to initialize imported wallet for {label}"
        )));
    };
    if initialized.wallet.user_id.as_deref() != Some(user_id)
        || initialized.wallet.api_key_id.is_some()
    {
        return Err(ContractError::Internal(format!(
            "imported user wallet owner does not match {label}"
        )));
    }
    let created_wallet_id = initialized.created.then(|| initialized.wallet.id.clone());
    let existing_wallet_key =
        (!initialized.created).then(|| (user_id.to_string(), initialized.wallet.id.clone()));
    // Record only a row this invocation actually created. The repository returns this bit
    // from the same atomic operation, so a concurrent initializer's wallet is never treated
    // as import-owned and later deleted during compensation. The initial snapshot is a
    // fallback for a failure before the imported values are persisted; a later successful
    // sync replaces it with the complete post-import snapshot.
    if let Some(wallet_id) = created_wallet_id.as_ref() {
        if let Some(journal) = mutation_journal.as_deref_mut() {
            journal.user_wallet_snapshots.insert(
                (user_id.to_string(), wallet_id.clone()),
                initialized.wallet.clone(),
            );
        }
    }
    if let Some(key) = existing_wallet_key.as_ref() {
        if let Some(journal) = mutation_journal.as_deref_mut() {
            journal
                .existing_user_wallets
                .entry(key.clone())
                .or_insert_with(|| ExistingWalletMutation {
                    before: initialized.wallet.clone(),
                    after: None,
                });
        }
    }
    let synced =
        sync_wallet_snapshot(state, WalletOwner::User(user_id), wallet_target, label).await?;
    if let Some(key) = existing_wallet_key.as_ref() {
        if let Some(journal) = mutation_journal.as_deref_mut() {
            if let Some(mutation) = journal.existing_user_wallets.get_mut(key) {
                mutation.after = Some(synced.clone());
            }
        }
    }
    if !imported_wallet_snapshot_matches_target(&synced, wallet_target) {
        return Err(ContractError::Internal(format!(
            "persisted imported wallet snapshot changed during sync for {label}"
        )));
    }
    if let Some(wallet_id) = created_wallet_id {
        if let Some(journal) = mutation_journal {
            journal
                .user_wallet_snapshots
                .insert((user_id.to_string(), wallet_id), synced);
        }
    }
    Ok(())
}

pub(crate) async fn sync_imported_api_key_wallet<H: SystemTransferHost>(
    state: &H,
    api_key_id: &str,
    wallet_target: &ImportedWalletTarget,
    label: &str,
    mut mutation_journal: Option<&mut AggregateMutationJournal>,
) -> Result<(), ContractError> {
    let initialized = state
        .initialize_auth_api_key_wallet_with_outcome(api_key_id, 0.0, false)
        .await?;
    let Some(initialized) = initialized else {
        return Err(ContractError::Internal(format!(
            "failed to initialize imported wallet for {label}"
        )));
    };
    if initialized.wallet.api_key_id.as_deref() != Some(api_key_id)
        || initialized.wallet.user_id.is_some()
    {
        return Err(ContractError::Internal(format!(
            "imported API-key wallet owner does not match {label}"
        )));
    }
    let created_wallet_id = initialized.created.then(|| initialized.wallet.id.clone());
    let existing_wallet_key =
        (!initialized.created).then(|| (api_key_id.to_string(), initialized.wallet.id.clone()));
    if let Some(wallet_id) = created_wallet_id.as_ref() {
        if let Some(journal) = mutation_journal.as_deref_mut() {
            journal.api_key_wallet_snapshots.insert(
                (api_key_id.to_string(), wallet_id.clone()),
                initialized.wallet.clone(),
            );
        }
    }
    if let Some(key) = existing_wallet_key.as_ref() {
        if let Some(journal) = mutation_journal.as_deref_mut() {
            journal
                .existing_api_key_wallets
                .entry(key.clone())
                .or_insert_with(|| ExistingWalletMutation {
                    before: initialized.wallet.clone(),
                    after: None,
                });
        }
    }
    let synced =
        sync_wallet_snapshot(state, WalletOwner::ApiKey(api_key_id), wallet_target, label).await?;
    if let Some(key) = existing_wallet_key.as_ref() {
        if let Some(journal) = mutation_journal.as_deref_mut() {
            if let Some(mutation) = journal.existing_api_key_wallets.get_mut(key) {
                mutation.after = Some(synced.clone());
            }
        }
    }
    if !imported_wallet_snapshot_matches_target(&synced, wallet_target) {
        return Err(ContractError::Internal(format!(
            "persisted imported wallet snapshot changed during sync for {label}"
        )));
    }
    if let Some(wallet_id) = created_wallet_id {
        if let Some(journal) = mutation_journal {
            journal
                .api_key_wallet_snapshots
                .insert((api_key_id.to_string(), wallet_id), synced);
        }
    }
    Ok(())
}

pub(crate) async fn sync_wallet_snapshot<H: SystemTransferHost>(
    state: &H,
    owner: WalletOwner<'_>,
    wallet_target: &ImportedWalletTarget,
    label: &str,
) -> Result<StoredWalletSnapshot, ContractError> {
    let updated = match owner {
        WalletOwner::User(user_id) => {
            state
                .update_auth_user_wallet_snapshot(
                    user_id,
                    wallet_target.recharge_balance,
                    wallet_target.gift_balance,
                    &wallet_target.limit_mode,
                    &wallet_target.currency,
                    &wallet_target.status,
                    wallet_target.total_recharged,
                    wallet_target.total_consumed,
                    wallet_target.total_refunded,
                    wallet_target.total_adjusted,
                    wallet_target.updated_at,
                )
                .await?
        }
        WalletOwner::ApiKey(api_key_id) => {
            state
                .update_auth_api_key_wallet_snapshot(
                    api_key_id,
                    wallet_target.recharge_balance,
                    wallet_target.gift_balance,
                    &wallet_target.limit_mode,
                    &wallet_target.currency,
                    &wallet_target.status,
                    wallet_target.total_recharged,
                    wallet_target.total_consumed,
                    wallet_target.total_refunded,
                    wallet_target.total_adjusted,
                    wallet_target.updated_at,
                )
                .await?
        }
    };
    let Some(updated) = updated else {
        return Err(ContractError::Internal(format!(
            "failed to persist imported wallet snapshot for {label}"
        )));
    };
    Ok(updated)
}

/// Whether a freshly written wallet row matches what the document asked for.
pub(crate) fn imported_wallet_snapshot_matches_target(
    snapshot: &StoredWalletSnapshot,
    target: &ImportedWalletTarget,
) -> bool {
    const AMOUNT_EPSILON_USD: f64 = 0.00000001;
    let amount_matches = |actual: f64, expected: f64| {
        actual.is_finite()
            && expected.is_finite()
            && (actual - expected).abs() <= AMOUNT_EPSILON_USD
    };
    amount_matches(snapshot.balance, target.recharge_balance)
        && amount_matches(snapshot.gift_balance, target.gift_balance)
        && snapshot.limit_mode == target.limit_mode
        && snapshot.currency == target.currency
        && snapshot.status == target.status
        && amount_matches(snapshot.total_recharged, target.total_recharged)
        && amount_matches(snapshot.total_consumed, target.total_consumed)
        && amount_matches(snapshot.total_refunded, target.total_refunded)
        && amount_matches(snapshot.total_adjusted, target.total_adjusted)
        && target
            .updated_at
            // The export writes `updated_at` as an RFC 3339 string and the
            // import parses it back to whole seconds, so the freshly written
            // row lands on exactly this instant.
            .is_none_or(|expected| snapshot.updated_at == imported_instant_from_unix_secs(expected))
}

pub(crate) fn resolve_imported_system_user_api_key_material<H: SystemTransferHost>(
    _state: &H,
    key: &Map<String, Value>,
) -> Result<Option<ImportedApiKeyMaterial>, String> {
    let source_api_key_id = imported_optional_string(key.get("api_key_id"))?;
    let plaintext_key = imported_optional_string(key.get("key"))?;
    let key_hash = imported_optional_string(key.get("key_hash"))?;
    let key_encrypted = imported_optional_string(key.get("key_encrypted"))?;
    let credential_state = match key.get("credential_state") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let value = value
                .as_str()
                .map(str::trim)
                .ok_or_else(|| "credential_state 必须是字符串".to_string())?;
            if value != ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED {
                return Err(format!("API Key credential_state 取值无效: {value}"));
            }
            Some(value)
        }
    };
    let has_credentials = plaintext_key.is_some() || key_hash.is_some() || key_encrypted.is_some();
    if credential_state.is_some() && has_credentials {
        return Err("API Key 标记 credential_state=not_exported，但同时包含凭据字段".to_string());
    }

    if has_credentials {
        if plaintext_key.is_some() && key_encrypted.is_some() {
            return Err("API Key 不能同时包含 key 和 key_encrypted".to_string());
        }
        let plaintext = match (plaintext_key, key_encrypted) {
            (Some(plaintext), None) => Some(plaintext),
            (None, Some(_ciphertext)) => {
                return Err("API Key 使用已退役的 Python-Fernet 密文，无法导入".to_string())
            }
            (None, None) => None,
            (Some(_), Some(_)) => unreachable!(),
        };
        let computed_hash = plaintext.as_deref().map(hash_admin_user_api_key);
        let key_hash = key_hash
            .filter(|value| !value.is_empty())
            .or_else(|| computed_hash.clone())
            .ok_or_else(|| "包含凭据的 API Key 必须包含 key_hash 或可解密的明文 key".to_string())?;
        if key_hash.len() != 64
            || !key_hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err("API Key 的 key_hash 必须是规范的小写 SHA-256 十六进制".to_string());
        }
        if let Some(computed_hash) = computed_hash {
            if computed_hash != key_hash {
                return Err("API Key 明文与 key_hash 不匹配".to_string());
            }
        }
        return Ok(Some(ImportedApiKeyMaterial {
            key_hash,
            key_plaintext: plaintext,
        }));
    }

    Ok(source_api_key_id
        .filter(|value| !value.is_empty())
        .map(|value| ImportedApiKeyMaterial {
            key_hash: imported_credential_tombstone(&format!("api-key-id:{value}")),
            key_plaintext: None,
        }))
}

pub(crate) fn seal_imported_auth_api_key_secret<H: SystemTransferHost>(
    state: &H,
    plaintext: Option<&str>,
    user_id: &str,
    api_key_id: &str,
    key_hash: &str,
    is_standalone: bool,
) -> Result<Option<String>, String> {
    plaintext
        .map(|plaintext| {
            seal_auth_api_key_secret(
                state,
                user_id,
                api_key_id,
                key_hash,
                is_standalone,
                plaintext,
            )
            .map_err(|_| "gateway 无法为目的 API Key 记录加密恢复凭据".to_string())
        })
        .transpose()
}

// ---------------------------------------------------------------------------
// The user/API-key writes that also drop the auth-context cache
// ---------------------------------------------------------------------------
//
// The pair is one operation: a stale auth context after a key or group write is a session
// that keeps working when it must not. Calls happen in one place per write, so the drop
// cannot be forgotten; the app's own copies of these writes must drop it too.

pub(crate) async fn create_user_group<H: SystemTransferHost>(
    state: &H,
    record: aether_data_contracts::repository::users::UpsertUserGroupRecord,
) -> Result<Option<aether_data_contracts::repository::users::StoredUserGroup>, ContractError> {
    let group = state
        .data_create_user_group(record)
        .await
        .map_err(internal_error)?;
    if group.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(group)
}

pub(crate) async fn update_user_group<H: SystemTransferHost>(
    state: &H,
    group_id: &str,
    record: aether_data_contracts::repository::users::UpsertUserGroupRecord,
) -> Result<Option<aether_data_contracts::repository::users::StoredUserGroup>, ContractError> {
    let group = state
        .data_update_user_group(group_id, record)
        .await
        .map_err(internal_error)?;
    if group.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(group)
}

pub(crate) async fn delete_user_group<H: SystemTransferHost>(
    state: &H,
    group_id: &str,
) -> Result<bool, ContractError> {
    let deleted = state
        .delete_user_group(group_id)
        .await
        .map_err(internal_error)?;
    if deleted {
        state.invalidate_auth_context_cache();
    }
    Ok(deleted)
}

pub(crate) async fn replace_user_groups_for_user<H: SystemTransferHost>(
    state: &H,
    user_id: &str,
    group_ids: &[String],
) -> Result<Vec<aether_data_contracts::repository::users::StoredUserGroup>, ContractError> {
    let groups = state
        .data_replace_user_groups_for_user(user_id, group_ids)
        .await
        .map_err(internal_error)?;
    state.invalidate_auth_context_cache();
    Ok(groups)
}

pub(crate) async fn restore_user_group_if_matches<H: SystemTransferHost>(
    state: &H,
    expected: &aether_data_contracts::repository::users::StoredUserGroup,
    restored: &aether_data_contracts::repository::users::StoredUserGroup,
) -> Result<bool, ContractError> {
    let restored = state
        .restore_user_group_if_matches(expected, restored)
        .await
        .map_err(internal_error)?;
    if restored {
        state.invalidate_auth_context_cache();
    }
    Ok(restored)
}

pub(crate) async fn restore_user_groups_if_matches<H: SystemTransferHost>(
    state: &H,
    user_id: &str,
    expected_group_ids: &[String],
    restored_group_ids: &[String],
) -> Result<bool, ContractError> {
    let restored = state
        .restore_user_groups_if_matches(user_id, expected_group_ids, restored_group_ids)
        .await
        .map_err(internal_error)?;
    if restored {
        state.invalidate_auth_context_cache();
    }
    Ok(restored)
}

pub(crate) async fn restore_api_key_if_matches<H: SystemTransferHost>(
    state: &H,
    expected: &aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
    restored: &aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
) -> Result<bool, ContractError> {
    let restored = state
        .restore_api_key_if_matches(expected, restored)
        .await
        .map_err(internal_error)?;
    if restored {
        state.invalidate_auth_context_cache();
    }
    Ok(restored)
}

pub(crate) async fn update_user_api_key_basic<H: SystemTransferHost>(
    state: &H,
    record: aether_data_contracts::repository::auth::UpdateUserApiKeyBasicRecord,
) -> Result<
    Option<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    ContractError,
> {
    let api_key = state
        .update_user_api_key_basic(record)
        .await
        .map_err(internal_error)?;
    if api_key.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(api_key)
}

pub(crate) async fn update_standalone_api_key_basic<H: SystemTransferHost>(
    state: &H,
    record: aether_data_contracts::repository::auth::UpdateStandaloneApiKeyBasicRecord,
) -> Result<
    Option<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    ContractError,
> {
    let api_key = state
        .update_standalone_api_key_basic(record)
        .await
        .map_err(internal_error)?;
    if api_key.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(api_key)
}

pub(crate) async fn create_standalone_api_key<H: SystemTransferHost>(
    state: &H,
    record: aether_data_contracts::repository::auth::CreateStandaloneApiKeyRecord,
) -> Result<
    Option<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    ContractError,
> {
    let api_key = state
        .create_standalone_api_key(record)
        .await
        .map_err(internal_error)?;
    if api_key.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(api_key)
}

pub(crate) async fn delete_user_api_key<H: SystemTransferHost>(
    state: &H,
    user_id: &str,
    api_key_id: &str,
) -> Result<bool, ContractError> {
    let deleted = state
        .delete_user_api_key(user_id, api_key_id)
        .await
        .map_err(internal_error)?;
    if deleted {
        state.invalidate_auth_context_cache();
    }
    Ok(deleted)
}

pub(crate) async fn delete_standalone_api_key<H: SystemTransferHost>(
    state: &H,
    api_key_id: &str,
) -> Result<bool, ContractError> {
    let deleted = state
        .delete_standalone_api_key(api_key_id)
        .await
        .map_err(internal_error)?;
    if deleted {
        state.invalidate_auth_context_cache();
    }
    Ok(deleted)
}

pub(crate) async fn set_user_api_key_active<H: SystemTransferHost>(
    state: &H,
    user_id: &str,
    api_key_id: &str,
    is_active: bool,
) -> Result<
    Option<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    ContractError,
> {
    let api_key = state
        .set_user_api_key_active(user_id, api_key_id, is_active)
        .await
        .map_err(internal_error)?;
    if api_key.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(api_key)
}

pub(crate) async fn set_user_api_key_allowed_providers<H: SystemTransferHost>(
    state: &H,
    user_id: &str,
    api_key_id: &str,
    allowed_providers: Option<Vec<String>>,
) -> Result<
    Option<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    ContractError,
> {
    let api_key = state
        .set_user_api_key_allowed_providers(user_id, api_key_id, allowed_providers)
        .await
        .map_err(internal_error)?;
    if api_key.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(api_key)
}

pub(crate) async fn set_user_api_key_force_capabilities<H: SystemTransferHost>(
    state: &H,
    user_id: &str,
    api_key_id: &str,
    force_capabilities: Option<Value>,
) -> Result<
    Option<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    ContractError,
> {
    let api_key = state
        .set_user_api_key_force_capabilities(user_id, api_key_id, force_capabilities)
        .await
        .map_err(internal_error)?;
    if api_key.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(api_key)
}

pub(crate) async fn set_standalone_api_key_active<H: SystemTransferHost>(
    state: &H,
    api_key_id: &str,
    is_active: bool,
) -> Result<
    Option<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    ContractError,
> {
    let api_key = state
        .set_standalone_api_key_active(api_key_id, is_active)
        .await
        .map_err(internal_error)?;
    if api_key.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(api_key)
}

pub(crate) async fn set_standalone_api_key_feature_settings<H: SystemTransferHost>(
    state: &H,
    api_key_id: &str,
    feature_settings: Option<Value>,
) -> Result<
    Option<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    ContractError,
> {
    let api_key = state
        .set_standalone_api_key_feature_settings(api_key_id, feature_settings)
        .await
        .map_err(internal_error)?;
    if api_key.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(api_key)
}

pub(crate) async fn set_api_key_usage_totals<H: SystemTransferHost>(
    state: &H,
    api_key_id: &str,
    total_requests: u64,
    total_tokens: u64,
    total_cost_usd: f64,
) -> Result<
    Option<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    ContractError,
> {
    let api_key = state
        .set_api_key_usage_totals(api_key_id, total_requests, total_tokens, total_cost_usd)
        .await
        .map_err(internal_error)?;
    if api_key.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(api_key)
}

pub(crate) async fn update_user_model_capability_settings<H: SystemTransferHost>(
    state: &H,
    user_id: &str,
    settings: Option<Value>,
) -> Result<Option<Value>, ContractError> {
    let updated = state
        .data_update_user_model_capability_settings(user_id, settings)
        .await
        .map_err(internal_error)?;
    if updated.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(updated)
}

pub(crate) async fn update_user_feature_settings<H: SystemTransferHost>(
    state: &H,
    user_id: &str,
    settings: Option<Value>,
) -> Result<Option<Value>, ContractError> {
    let updated = state
        .update_user_feature_settings(user_id, settings)
        .await
        .map_err(internal_error)?;
    if updated.is_some() {
        state.invalidate_auth_context_cache();
    }
    Ok(updated)
}

/// What every import entry point answers.
///
/// The outer error is "the import could not run"; the inner one is "the document was rejected with this
/// status and body". A route answers the inner one and maps the outer one itself.
pub type ImportOutcome = Result<Result<Value, (http::StatusCode, Value)>, ContractError>;

/// A data-layer failure, in the contract's vocabulary.
pub(crate) fn internal_error(error: impl std::fmt::Display) -> ContractError {
    ContractError::Internal(error.to_string())
}

/// Whether this host keeps an auth-user overlay outside its data layer. Only a gateway test build
/// answers `true`. The rollback journal synthesises an export row whenever such a store exists,
/// because that is the only place the state it must restore can come from.
pub(crate) fn host_has_auth_user_overlay<H: SystemTransferHost>(state: &H) -> bool {
    state.host_local_auth_users().is_some()
}

/// The referral keys the system-settings overlay owns. If this changes,
/// `aether-domain-system::configs::is_referral_settings_key` must learn it too: a key on one side
/// only would be written twice, through the referral and the config transaction.
pub(crate) fn is_referral_settings_key(key: &str) -> bool {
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

/// Rejects a referral overlay that would leave onboarding rewards unreachable. The rule reads three
/// keys that may or may not be in `values`, because an import can carry one of them while the
/// others stay as stored. A `400`, not an `Internal`: it is the document's fault.
pub(crate) async fn validate_referral_settings_overlay<H: SystemTransferHost>(
    state: &H,
    values: &serde_json::Map<String, Value>,
) -> Result<(), ContractError> {
    let mode = read_referral_overlay_value(state, values, "referral_reward_mode").await?;
    let enabled = read_referral_overlay_value(state, values, "referral_enabled").await?;
    let trigger = read_referral_overlay_value(state, values, "referral_headcount_trigger").await?;
    let require = read_referral_overlay_value(state, values, "require_email_verification").await?;
    let config_string = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    if aether_system_config::system_config_bool(enabled.as_ref(), false)
        && matches!(
            config_string(mode.as_ref()).as_deref(),
            Some("headcount" | "both")
        )
        && config_string(trigger.as_ref()).as_deref() == Some("email_verified")
        && !aether_system_config::system_config_bool(require.as_ref(), false)
    {
        return Err(ContractError::Client {
            status: 400,
            message: "邮箱验证返利必须同时启用注册邮箱验证".to_string(),
        });
    }
    Ok(())
}

pub(crate) async fn read_referral_overlay_value<H: SystemTransferHost>(
    state: &H,
    values: &serde_json::Map<String, Value>,
    key: &'static str,
) -> Result<Option<Value>, ContractError> {
    if let Some(value) = values.get(key) {
        return Ok(Some(value.clone()));
    }
    aether_system_config::SystemConfigSource::read_system_config_value_strong(state, key).await
}

/// Seals one provider-catalogue key credential against its record.
pub(crate) fn seal_provider_catalog_key_credential<H: SystemTransferHost>(
    state: &H,
    provider_id: &str,
    key_id: &str,
    field: ProviderCatalogCredentialField,
    plaintext: &str,
) -> Result<String, String> {
    aether_system_config::seal_provider_catalog_credential(
        state,
        provider_id,
        key_id,
        field,
        plaintext,
    )
    .map_err(str::to_string)
}

/// Opens one provider-catalogue key credential, migrating a stale envelope on read.
///
/// The migration is not written back here: the app's credential migration is its own pass, and
/// this importer only needs the plaintext to compare identities.
pub(crate) fn open_provider_catalog_key_credential<H: SystemTransferHost>(
    state: &H,
    key: &StoredProviderCatalogKey,
    field: ProviderCatalogCredentialField,
    stored: Option<&str>,
) -> Result<Option<String>, String> {
    let Some(stored) = stored else {
        return Ok(None);
    };
    if stored.is_empty() {
        return Err("stored provider catalog credential is empty".to_string());
    }
    aether_system_config::open_provider_catalog_credential(
        state,
        &key.provider_id,
        &key.id,
        field,
        stored,
    )
    .map(|projection| Some(projection.plaintext))
    .map_err(str::to_string)
}

#[derive(Clone, Copy)]
pub(crate) enum WalletOwner<'a> {
    User(&'a str),
    ApiKey(&'a str),
}

