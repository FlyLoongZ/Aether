//! The export half of the system transfer document.
//!
//! Three payload builders, one per route: the config document, the users document and the aggregate
//! that carries both. They read the whole provider catalogue twice, so a catalogue that moves
//! mid-export is an error rather than a torn snapshot, the settings, the identity records, the
//! proxy nodes, the users with their wallets and keys, and the usage aggregates.
//!
//! What the file decides is what a given `SystemExportMode` may carry. `RecoveryBackup` opens every
//! stored secret, so the document can put the deployment back as it was. `InteractiveDownload` and
//! `RollbackCheckpoint` redact them and stamp `credential_state: not_exported` where a field was
//! withheld, which lets the import tell "this document never had it" from "the operator blanked
//! it". The mode also decides whether operational `is_active` flags survive.

use aether_admin_api::AdminAppState;
use aether_admin_auth::host::AuthHost;
use aether_admin_system::configs::is_sensitive_admin_system_config_key;
use aether_admin_system::export::{
    build_admin_system_export_providers_payload, project_admin_system_export_json,
    project_admin_system_export_optional_url, project_admin_system_export_url,
    ADMIN_SYSTEM_EXPORT_PAGE_LIMIT,
};
use aether_admin_users::UsersHost;
use aether_admin_values::system::{
    serialize_admin_system_users_export_wallet, AdminSystemConfigDocument, AdminSystemConfigEntry,
    AdminSystemConfigGlobalModel, AdminSystemConfigLdap, AdminSystemConfigOAuthProvider,
    AdminSystemConfigProxyNode, ADMIN_SYSTEM_CONFIG_EXPORT_VERSION,
};
use aether_contracts::{rfc3339_utc, rfc3339_utc_opt, ContractError};
use aether_data_contracts::repository::global_models::{
    AdminGlobalModelListQuery, AdminProviderModelListQuery, StoredAdminGlobalModel,
    StoredAdminProviderModel,
};
use aether_notification::smtp::system_config_u16;
use aether_system_config::{smtp_password_binding, system_config_bool, system_config_string};
use chrono::Utc;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

use crate::host::SystemTransferHost;

// The export mode and its `not_exported` marker live in `aether-admin-system` with
// the export projection: the import side reads the mode too, and both key their
// redaction decisions off it. Re-exported so a caller of this module does not have
// to know that.
pub use aether_admin_system::export::{
    SystemExportMode, ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED,
};

/// The version stamped on the aggregate config+users document.
pub const ADMIN_SYSTEM_DATA_EXPORT_VERSION: &str = "1.0";

/// Every global model, read through two identical scans.
pub async fn list_all_admin_global_models_for_system_transfer<H: SystemTransferHost>(
    state: &H,
) -> Result<Vec<StoredAdminGlobalModel>, ContractError> {
    list_all_admin_global_models_for_system_transfer_with_page_limit(
        state,
        ADMIN_SYSTEM_EXPORT_PAGE_LIMIT,
    )
    .await
}

pub async fn list_all_admin_global_models_for_system_transfer_with_page_limit<
    H: SystemTransferHost,
>(
    state: &H,
    page_limit: usize,
) -> Result<Vec<StoredAdminGlobalModel>, ContractError> {
    if page_limit == 0 {
        return Err(ContractError::Internal(
            "system transfer global-model page size must be positive".to_string(),
        ));
    }

    let first = scan_admin_global_models_for_system_transfer(state, page_limit).await?;
    let second = scan_admin_global_models_for_system_transfer(state, page_limit).await?;
    if first != second {
        return Err(ContractError::Internal(
            "global-model catalog changed while building system transfer; retry".to_string(),
        ));
    }
    Ok(second)
}

pub(crate) async fn scan_admin_global_models_for_system_transfer<H: SystemTransferHost>(
    state: &H,
    page_limit: usize,
) -> Result<Vec<StoredAdminGlobalModel>, ContractError> {
    let mut models = Vec::new();
    let mut seen_ids = BTreeSet::new();
    let mut expected_total = None;
    let mut offset = 0_usize;
    loop {
        let page = state
            .data()
            .list_admin_global_models(&AdminGlobalModelListQuery {
                offset,
                limit: page_limit,
                is_active: None,
                search: None,
            })
            .await?;
        let total = *expected_total.get_or_insert(page.total);
        if page.total != total {
            return Err(ContractError::Internal(
                "global-model catalog changed while building system transfer; retry".to_string(),
            ));
        }
        let page_len = page.items.len();
        if page_len == 0 {
            if offset == total {
                break;
            }
            return Err(ContractError::Internal(
                "global-model catalog pagination ended before the advertised total".to_string(),
            ));
        }
        for model in page.items {
            if !seen_ids.insert(model.id.clone()) {
                return Err(ContractError::Internal(
                    "global-model catalog changed while building system transfer; retry"
                        .to_string(),
                ));
            }
            models.push(model);
        }
        offset = offset.checked_add(page_len).ok_or_else(|| {
            ContractError::Internal("global-model catalog pagination overflow".to_string())
        })?;
        if offset >= total {
            if offset != total {
                return Err(ContractError::Internal(
                    "global-model catalog returned more rows than its advertised total".to_string(),
                ));
            }
            break;
        }
    }
    Ok(models)
}

pub async fn list_all_admin_provider_models_for_system_transfer<H: SystemTransferHost>(
    state: &H,
    provider_id: &str,
) -> Result<Vec<StoredAdminProviderModel>, ContractError> {
    list_all_admin_provider_models_for_system_transfer_with_page_limit(
        state,
        provider_id,
        ADMIN_SYSTEM_EXPORT_PAGE_LIMIT,
    )
    .await
}

pub async fn list_all_admin_provider_models_for_system_transfer_with_page_limit<
    H: SystemTransferHost,
>(
    state: &H,
    provider_id: &str,
    page_limit: usize,
) -> Result<Vec<StoredAdminProviderModel>, ContractError> {
    if page_limit == 0 {
        return Err(ContractError::Internal(
            "system transfer provider-model page size must be positive".to_string(),
        ));
    }

    let first =
        scan_admin_provider_models_for_system_transfer(state, provider_id, page_limit).await?;
    let second =
        scan_admin_provider_models_for_system_transfer(state, provider_id, page_limit).await?;
    if first != second {
        return Err(ContractError::Internal(format!(
            "provider-model catalog for '{provider_id}' changed while building system transfer; retry"
        )));
    }
    Ok(second)
}

pub(crate) async fn scan_admin_provider_models_for_system_transfer<H: SystemTransferHost>(
    state: &H,
    provider_id: &str,
    page_limit: usize,
) -> Result<Vec<StoredAdminProviderModel>, ContractError> {
    let mut models = Vec::new();
    let mut seen_ids = BTreeSet::new();
    let mut offset = 0_usize;
    loop {
        let page = state
            .data()
            .list_admin_provider_models(&AdminProviderModelListQuery {
                provider_id: provider_id.to_string(),
                is_active: None,
                offset,
                limit: page_limit,
            })
            .await?;
        let page_len = page.len();
        for model in page {
            if !seen_ids.insert(model.id.clone()) {
                return Err(ContractError::Internal(format!(
                    "provider-model catalog for '{provider_id}' changed while building system transfer; retry"
                )));
            }
            models.push(model);
        }
        if page_len < page_limit {
            break;
        }
        offset = offset.checked_add(page_len).ok_or_else(|| {
            ContractError::Internal("provider-model catalog pagination overflow".to_string())
        })?;
    }
    Ok(models)
}

pub async fn build_admin_system_config_export_payload<H: SystemTransferHost>(
    state: &H,
    mode: SystemExportMode,
) -> Result<serde_json::Value, ContractError> {
    let global_models = list_all_admin_global_models_for_system_transfer(state).await?;
    let global_model_name_by_id = global_models
        .iter()
        .map(|model| (model.id.clone(), model.name.clone()))
        .collect::<BTreeMap<_, _>>();
    let global_models_data = global_models
        .iter()
        .map(|model| AdminSystemConfigGlobalModel {
            name: model.name.clone(),
            display_name: model.display_name.clone(),
            usage_count: Some(model.usage_count),
            default_price_per_request: model.default_price_per_request,
            default_tiered_pricing: project_admin_system_export_json(
                mode,
                model.default_tiered_pricing.as_ref(),
            ),
            supported_capabilities: model.supported_capabilities.as_ref().and_then(|value| {
                value.as_array().map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect::<Vec<_>>()
                })
            }),
            config: project_admin_system_export_json(mode, model.config.as_ref()),
            is_active: model.is_active,
        })
        .collect::<Vec<_>>();
    let providers_data = build_admin_system_export_providers_payload(
        &AdminAppState::new(state),
        &global_model_name_by_id,
        mode,
    )
    .await?;

    let ldap_config = state.get_ldap_module_config().await?;
    let ldap_bind_password = if mode.credentials_are_exported() {
        match ldap_config.as_ref() {
            Some(config) => AuthHost::decrypt_or_migrate_ldap_bind_password(state, config).await?,
            None => None,
        }
    } else {
        None
    };
    let ldap_data = ldap_config.map(|config| AdminSystemConfigLdap {
        server_url: config.server_url,
        bind_dn: config.bind_dn,
        bind_password: ldap_bind_password,
        base_dn: config.base_dn,
        user_search_filter: config.user_search_filter,
        username_attr: config.username_attr,
        email_attr: config.email_attr,
        display_name_attr: config.display_name_attr,
        is_enabled: mode.preserves_active_state() && config.is_enabled,
        is_exclusive: mode.preserves_active_state() && config.is_exclusive,
        use_starttls: config.use_starttls,
        connect_timeout: config.connect_timeout,
    });

    let system_configs = state.data().list_system_config_entries().await?;
    let smtp_password_binding = if mode.credentials_are_exported() {
        let host = state
            .read_system_config_value("smtp_host")
            .await?
            .and_then(|value| system_config_string(Some(&value)));
        let port = state
            .read_system_config_value("smtp_port")
            .await?
            .map(|value| system_config_u16(Some(&value), 587))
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
        host.and_then(|host| smtp_password_binding(&host, port, user.as_deref(), use_tls, use_ssl))
    } else {
        None
    };
    let mut system_configs_data = Vec::new();
    for entry in system_configs.iter().filter(|entry| {
        mode.credentials_are_exported()
            || !is_sensitive_admin_system_config_key(&entry.key)
                && !is_interactive_export_private_system_config_key(&entry.key)
    }) {
        let value = if mode.credentials_are_exported()
            && is_sensitive_admin_system_config_key(&entry.key)
        {
            match entry.value.as_str() {
                Some(stored) if !stored.trim().is_empty() => {
                    let plaintext = if entry.key.eq_ignore_ascii_case("smtp_password") {
                        let Some(binding) = smtp_password_binding.as_ref() else {
                            return Err(ContractError::Internal(
                                "RecoveryBackup SMTP password binding is unavailable".to_string(),
                            ));
                        };
                        state
                            .open_smtp_password(binding, stored.to_string())
                            .await?
                    } else {
                        state
                            .open_system_config_secret(&entry.key, stored.to_string())
                            .await?
                    };
                    serde_json::Value::String(plaintext)
                }
                Some(_) => serde_json::Value::Null,
                None if entry.value.is_null() => serde_json::Value::Null,
                None => {
                    return Err(ContractError::Internal(format!(
                        "RecoveryBackup 敏感系统配置 '{}' 不是密文字符串或 null",
                        entry.key,
                    )))
                }
            }
        } else {
            project_admin_system_export_json(mode, Some(&entry.value))
                .unwrap_or(serde_json::Value::Null)
        };
        system_configs_data.push(AdminSystemConfigEntry {
            key: entry.key.clone(),
            value,
            description: entry.description.clone(),
        });
    }

    let oauth_providers = state.data().list_oauth_provider_configs().await?;
    let mut oauth_data = Vec::with_capacity(oauth_providers.len());
    for provider in &oauth_providers {
        let client_secret = if mode.credentials_are_exported() {
            state
                .open_identity_oauth_provider_client_secret(provider)
                .await?
        } else {
            None
        };
        oauth_data.push(AdminSystemConfigOAuthProvider {
            provider_type: provider.provider_type.clone(),
            display_name: provider.display_name.clone(),
            client_id: provider.client_id.clone(),
            client_secret,
            authorization_url_override: project_admin_system_export_optional_url(
                mode,
                provider.authorization_url_override.as_deref(),
            ),
            token_url_override: project_admin_system_export_optional_url(
                mode,
                provider.token_url_override.as_deref(),
            ),
            userinfo_url_override: project_admin_system_export_optional_url(
                mode,
                provider.userinfo_url_override.as_deref(),
            ),
            scopes: provider.scopes.clone(),
            redirect_uri: project_admin_system_export_url(mode, &provider.redirect_uri),
            frontend_callback_url: project_admin_system_export_url(
                mode,
                &provider.frontend_callback_url,
            ),
            attribute_mapping: project_admin_system_export_json(
                mode,
                provider.attribute_mapping.as_ref(),
            ),
            extra_config: project_admin_system_export_json(mode, provider.extra_config.as_ref()),
            is_enabled: mode.preserves_active_state() && provider.is_enabled,
        });
    }

    let mut proxy_nodes = state.data().list_proxy_nodes().await?;
    if mode.credentials_are_exported() {
        for node in &mut proxy_nodes {
            node.proxy_password = state.decrypt_proxy_node_password(&node.id).await?;
        }
    }
    let proxy_nodes_data = proxy_nodes
        .iter()
        .map(|node| AdminSystemConfigProxyNode {
            id: Some(node.id.clone()),
            name: Some(node.name.clone()),
            ip: Some(node.ip.clone()),
            port: Some(node.port),
            region: node.region.clone(),
            proxy_url: project_admin_system_export_optional_url(mode, node.proxy_url.as_deref()),
            proxy_username: mode
                .credentials_are_exported()
                .then(|| node.proxy_username.clone())
                .flatten(),
            proxy_password: mode
                .credentials_are_exported()
                .then(|| node.proxy_password.clone())
                .flatten(),
        })
        .collect::<Vec<_>>();

    let document = AdminSystemConfigDocument {
        version: ADMIN_SYSTEM_CONFIG_EXPORT_VERSION.to_string(),
        exported_at: rfc3339_utc(Utc::now()),
        credential_state: mode.credential_state(),
        global_models: global_models_data,
        providers: providers_data,
        proxy_nodes: proxy_nodes_data,
        ldap_config: ldap_data,
        oauth_providers: oauth_data,
        system_configs: system_configs_data,
    };

    serde_json::to_value(document).map_err(|err| ContractError::Internal(err.to_string()))
}

pub async fn build_admin_system_users_export_payload<H: SystemTransferHost>(
    state: &H,
    mode: SystemExportMode,
) -> Result<serde_json::Value, ContractError> {
    let users = state.data().list_non_admin_export_users().await?;
    let user_ids = users.iter().map(|user| user.id.clone()).collect::<Vec<_>>();
    let user_usage_totals = state
        .data()
        .summarize_usage_totals_by_user_ids(&user_ids)
        .await?
        .into_iter()
        .map(|totals| (totals.user_id.clone(), totals))
        .collect::<BTreeMap<_, _>>();
    let user_wallets = state.data().list_wallets_by_user_ids(&user_ids).await?;
    let user_api_keys = state
        .data()
        .list_auth_api_key_export_records_by_user_ids(&user_ids)
        .await?;
    let groups = state.data().list_user_groups().await?;
    let memberships = state
        .data()
        .list_user_group_memberships_by_user_ids(&user_ids)
        .await?;
    let standalone_api_keys = state
        .data()
        .list_auth_api_key_export_standalone_records()
        .await?;
    let standalone_api_key_ids = standalone_api_keys
        .iter()
        .map(|key| key.api_key_id.clone())
        .collect::<Vec<_>>();
    let standalone_wallets = state
        .data()
        .list_wallets_by_api_key_ids(&standalone_api_key_ids)
        .await?;
    let usage_aggregates = state.data().export_admin_system_usage_aggregates().await?;

    let mut recovery_api_key_plaintext_by_id = BTreeMap::<String, String>::new();
    if mode.credentials_are_exported() {
        for key in user_api_keys
            .iter()
            .filter(|key| !key.is_standalone)
            .chain(standalone_api_keys.iter())
        {
            if key.key_encrypted.is_none() {
                continue;
            }
            let plaintext = UsersHost::decrypt_or_migrate_auth_api_key_secret(state, key).await?;
            if recovery_api_key_plaintext_by_id
                .insert(key.api_key_id.clone(), plaintext)
                .is_some()
            {
                return Err(ContractError::Internal(format!(
                    "RecoveryBackup API Key ID '{}' is not unique",
                    key.api_key_id,
                )));
            }
        }
    }

    let wallets_by_user_id = user_wallets
        .into_iter()
        .filter_map(|wallet| wallet.user_id.clone().map(|user_id| (user_id, wallet)))
        .collect::<BTreeMap<_, _>>();
    let wallets_by_api_key_id = standalone_wallets
        .into_iter()
        .filter_map(|wallet| {
            wallet
                .api_key_id
                .clone()
                .map(|api_key_id| (api_key_id, wallet))
        })
        .collect::<BTreeMap<_, _>>();

    let mut api_keys_by_user_id = BTreeMap::<
        String,
        Vec<aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord>,
    >::new();
    for key in user_api_keys.into_iter().filter(|key| !key.is_standalone) {
        api_keys_by_user_id
            .entry(key.user_id.clone())
            .or_default()
            .push(key);
    }
    let mut memberships_by_user_id = BTreeMap::<
        String,
        Vec<aether_data_contracts::repository::users::StoredUserGroupMembership>,
    >::new();
    for membership in memberships {
        memberships_by_user_id
            .entry(membership.user_id.clone())
            .or_default()
            .push(membership);
    }
    let user_groups_data = groups
        .iter()
        .map(|group| {
            json!({
                "id": group.id.clone(),
                "name": group.name.clone(),
                "description": group.description.clone(),
                "allowed_providers": group.allowed_providers.clone(),
                "allowed_providers_mode": group.allowed_providers_mode.clone(),
                "allowed_api_formats": group.allowed_api_formats.clone(),
                "allowed_api_formats_mode": group.allowed_api_formats_mode.clone(),
                "allowed_models": group.allowed_models.clone(),
                "allowed_models_mode": group.allowed_models_mode.clone(),
                "rate_limit": group.rate_limit,
                "rate_limit_mode": group.rate_limit_mode.clone(),
            })
        })
        .collect::<Vec<_>>();

    let users_data = users
        .iter()
        .map(|user| {
            let wallet = wallets_by_user_id.get(&user.id);
            let wallet_payload = serialize_admin_system_users_export_wallet(wallet);
            let memberships = memberships_by_user_id.remove(&user.id).unwrap_or_default();
            let group_ids = memberships
                .iter()
                .map(|membership| membership.group_id.clone())
                .collect::<Vec<_>>();
            let group_names = memberships
                .iter()
                .map(|membership| membership.group_name.clone())
                .collect::<Vec<_>>();
            let api_keys = api_keys_by_user_id.remove(&user.id).unwrap_or_default();
            let api_keys_payload = api_keys
                .iter()
                .map(|key| {
                    build_admin_system_users_export_api_key_payload(
                        state,
                        key,
                        None,
                        true,
                        mode,
                        recovery_api_key_plaintext_by_id
                            .get(&key.api_key_id)
                            .map(String::as_str),
                    )
                })
                .collect::<Result<Vec<_>, ContractError>>()?;
            let usage_totals = user_usage_totals.get(&user.id);

            let mut payload = json!({
                "id": user.id.clone(),
                "email": user.email.clone(),
                "email_verified": user.email_verified,
                "username": user.username.clone(),
                "role": user.role.clone(),
                "model_capability_settings": user.model_capability_settings.clone(),
                "feature_settings": user.feature_settings.clone(),
                "group_ids": group_ids,
                "group_names": group_names,
                "unlimited": wallet
                    .map(|entry| entry.limit_mode.eq_ignore_ascii_case("unlimited"))
                    .unwrap_or(false),
                "wallet": wallet_payload,
                "is_active": user.is_active,
                "request_count": usage_totals
                    .map(|totals| totals.request_count)
                    .unwrap_or(0),
                "total_tokens": usage_totals
                    .map(|totals| totals.total_tokens)
                    .unwrap_or(0),
                "api_keys": api_keys_payload,
            });
            if mode.credentials_are_exported() {
                payload["password_hash"] = json!(user.password_hash.clone());
            }
            Ok::<_, ContractError>(payload)
        })
        .collect::<Result<Vec<_>, ContractError>>()?;

    let standalone_keys_data = standalone_api_keys
        .iter()
        .map(|key| {
            build_admin_system_users_export_api_key_payload(
                state,
                key,
                wallets_by_api_key_id.get(&key.api_key_id),
                false,
                mode,
                recovery_api_key_plaintext_by_id
                    .get(&key.api_key_id)
                    .map(String::as_str),
            )
        })
        .collect::<Result<Vec<_>, ContractError>>()?;

    Ok(json!({
        "version": mode.users_export_version(),
        "exported_at": rfc3339_utc(Utc::now()),
        "user_groups": user_groups_data,
        "users": users_data,
        "standalone_keys": standalone_keys_data,
        "usage_aggregates": usage_aggregates,
    }))
}

pub async fn build_admin_system_data_export_payload<H: SystemTransferHost>(
    state: &H,
    mode: SystemExportMode,
) -> Result<serde_json::Value, ContractError> {
    let config_data = build_admin_system_config_export_payload(state, mode).await?;
    let user_data = build_admin_system_users_export_payload(state, mode).await?;

    Ok(json!({
        "version": ADMIN_SYSTEM_DATA_EXPORT_VERSION,
        "exported_at": rfc3339_utc(Utc::now()),
        "config_data": config_data,
        "user_data": user_data,
    }))
}

/// The API-key half of one user's export document.
///
/// The host parameter is unused, because the key record already carries everything the document
/// needs. It stays so the call sites keep one shape, and `_` marks the intent.
pub(crate) fn build_admin_system_users_export_api_key_payload<H: SystemTransferHost>(
    _state: &H,
    key: &aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
    wallet: Option<&aether_data_contracts::repository::wallet::StoredWalletSnapshot>,
    include_is_standalone: bool,
    mode: SystemExportMode,
    recovery_plaintext: Option<&str>,
) -> Result<serde_json::Value, ContractError> {
    let mut payload = serde_json::Map::from_iter([
        ("api_key_id".to_string(), json!(key.api_key_id.clone())),
        ("name".to_string(), json!(key.name.clone())),
        (
            "allowed_providers".to_string(),
            json!(key.allowed_providers.clone()),
        ),
        (
            "allowed_api_formats".to_string(),
            json!(key.allowed_api_formats.clone()),
        ),
        (
            "allowed_models".to_string(),
            json!(key.allowed_models.clone()),
        ),
        ("ip_rules".to_string(), json!(key.ip_rules.clone())),
        ("rate_limit".to_string(), json!(key.rate_limit)),
        ("concurrent_limit".to_string(), json!(key.concurrent_limit)),
        (
            "force_capabilities".to_string(),
            json!(key.force_capabilities.clone()),
        ),
        (
            "feature_settings".to_string(),
            json!(key.feature_settings.clone()),
        ),
        (
            "is_active".to_string(),
            json!(mode.preserves_active_state() && key.is_active),
        ),
        (
            "expires_at".to_string(),
            json!(rfc3339_utc_opt(key.expires_at)),
        ),
        (
            "auto_delete_on_expiry".to_string(),
            json!(key.auto_delete_on_expiry),
        ),
        ("total_requests".to_string(), json!(key.total_requests)),
        ("total_tokens".to_string(), json!(key.total_tokens)),
        ("total_cost_usd".to_string(), json!(key.total_cost_usd)),
        (
            "wallet".to_string(),
            serialize_admin_system_users_export_wallet(wallet).unwrap_or(serde_json::Value::Null),
        ),
    ]);

    if mode.credentials_are_exported() {
        payload.insert("key_hash".to_string(), json!(key.key_hash.clone()));
        if key.key_encrypted.is_some() {
            let plaintext = recovery_plaintext.ok_or_else(|| {
                ContractError::Internal(format!(
                    "RecoveryBackup 无法解密或校验用户 API Key '{}'",
                    key.api_key_id,
                ))
            })?;
            payload.insert(
                "key".to_string(),
                serde_json::Value::String(plaintext.to_string()),
            );
        }
    } else {
        payload.insert(
            "credential_state".to_string(),
            json!(ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED),
        );
    }

    if include_is_standalone {
        payload.insert("is_standalone".to_string(), json!(key.is_standalone));
    }

    Ok(serde_json::Value::Object(payload))
}

pub fn is_interactive_export_private_system_config_key(key: &str) -> bool {
    matches!(
        key.trim().to_ascii_lowercase().as_str(),
        "backup_s3_access_key_id" | "smtp_user" | "turnstile_site_key" | "backup_s3_last_slot"
    )
}

#[cfg(test)]
mod tests {
    use super::{is_interactive_export_private_system_config_key, SystemExportMode};

    #[test]
    fn export_modes_keep_interactive_and_recovery_credentials_separate() {
        assert!(!SystemExportMode::InteractiveDownload.credentials_are_exported());
        assert_eq!(
            SystemExportMode::InteractiveDownload.users_export_version(),
            "1.7"
        );
        assert_eq!(
            SystemExportMode::RecoveryBackup.users_export_version(),
            "1.7"
        );
        assert!(SystemExportMode::RecoveryBackup.credentials_are_exported());
        assert!(!SystemExportMode::InteractiveDownload.preserves_active_state());
        assert!(SystemExportMode::RollbackCheckpoint.preserves_active_state());
        assert!(!SystemExportMode::RollbackCheckpoint.credentials_are_exported());
    }

    #[test]
    fn interactive_system_export_omits_credential_companion_fields() {
        for key in [
            "backup_s3_access_key_id",
            "smtp_user",
            "turnstile_site_key",
            "backup_s3_last_slot",
        ] {
            assert!(is_interactive_export_private_system_config_key(key));
        }
        assert!(!is_interactive_export_private_system_config_key(
            "site_name"
        ));
    }
}
