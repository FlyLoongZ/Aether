use crate::gateway::identity_ports::IdentityOAuthHost;
use crate::identity::{IdentityClaims, IdentityOAuthProviderConfig};
use aether_contracts::ContractError;
use aether_data_contracts::repository::oauth_providers::{
    validate_oauth_frontend_callback_url, validate_oauth_provider_endpoint_config,
    validate_oauth_redirect_uri, StoredOAuthProviderConfig,
};
use aether_data_contracts::repository::users::{
    BindUserOAuthLinkOutcome, BindUserOAuthLinkSessionExpectation, DeleteUserOAuthLinkOutcome,
    ResolveOAuthLinkedUserOutcome, StoredUserAuthRecord, StoredUserOAuthLinkSummary,
};
use chrono::Utc;
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

const LINUXDO_AUTHORIZE_URL: &str = "https://connect.linux.do/oauth2/authorize";
const LINUXDO_TOKEN_URL: &str = "https://connect.linux.do/oauth2/token";
const LINUXDO_USERINFO_URL: &str = "https://connect.linux.do/api/user";

static IDENTITY_OAUTH_MUTATION_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn lock_identity_oauth_mutation() -> tokio::sync::MutexGuard<'static, ()> {
    IDENTITY_OAUTH_MUTATION_LOCK.lock().await
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IdentityOAuthProviderSummary {
    pub provider_type: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IdentityOAuthLinkSummary {
    pub provider_type: String,
    pub display_name: String,
    pub provider_username: Option<String>,
    pub provider_email: Option<String>,
    pub linked_at: Option<String>,
    pub last_login_at: Option<String>,
    pub provider_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityOAuthAccountError {
    ProviderUnavailable,
    RegistrationDisabled,
    EmailExistsLocal,
    EmailIsLdap,
    EmailIsOauth,
    OAuthAlreadyBound,
    AlreadyBoundProvider,
    LastOAuthBinding,
    LastLoginMethod,
    BindingSessionUnavailable,
    Storage(String),
}

impl IdentityOAuthAccountError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ProviderUnavailable | Self::Storage(_) => "provider_unavailable",
            Self::RegistrationDisabled => "registration_disabled",
            Self::EmailExistsLocal => "email_exists_local",
            Self::EmailIsLdap => "email_is_ldap",
            Self::EmailIsOauth => "email_is_oauth",
            Self::OAuthAlreadyBound => "oauth_already_bound",
            Self::AlreadyBoundProvider => "already_bound_provider",
            Self::LastOAuthBinding => "last_oauth_binding",
            Self::LastLoginMethod => "last_login_method",
            Self::BindingSessionUnavailable => "invalid_state",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Storage(message) => message.clone(),
            _ => self.code().to_string(),
        }
    }
}

pub async fn list_enabled_identity_oauth_providers(
    host: &IdentityOAuthHost<'_>,
) -> Result<Vec<IdentityOAuthProviderSummary>, ContractError> {
    if !identity_oauth_module_enabled(host).await? {
        return Ok(Vec::new());
    }

    let mut providers = host
        .providers
        .list_oauth_provider_configs()
        .await?
        .into_iter()
        .filter(|provider| provider.is_enabled)
        .map(|provider| IdentityOAuthProviderSummary {
            provider_type: provider.provider_type,
            display_name: provider.display_name,
            icon_url: provider.icon_url,
        })
        .collect::<Vec<_>>();
    providers.sort_by(|left, right| left.provider_type.cmp(&right.provider_type));
    Ok(providers)
}

pub async fn get_enabled_identity_oauth_provider_config(
    host: &IdentityOAuthHost<'_>,
    provider_type: &str,
) -> Result<Option<IdentityOAuthProviderConfig>, IdentityOAuthAccountError> {
    if !identity_oauth_module_enabled(host)
        .await
        .map_err(|err| IdentityOAuthAccountError::Storage(err.to_string()))?
    {
        return Ok(None);
    }

    let provider_type = provider_type.trim().to_ascii_lowercase();
    let config = host
        .providers
        .get_oauth_provider_config(&provider_type)
        .await
        .map_err(|err| IdentityOAuthAccountError::Storage(err.to_string()))?;
    let Some(config) = config.filter(|config| config.is_enabled) else {
        return Ok(None);
    };
    stored_provider_config_to_identity_config(host, config)
        .await
        .map(Some)
}

async fn identity_oauth_module_enabled(
    host: &IdentityOAuthHost<'_>,
) -> Result<bool, ContractError> {
    if !module_available_from_env("OAUTH_AVAILABLE", true) {
        return Ok(false);
    }

    let enabled = host
        .system_config
        .read_system_config_json_value("module.oauth.enabled")
        .await?;
    Ok(enabled.as_ref().map(system_config_bool).unwrap_or(false))
}

pub async fn list_identity_oauth_links(
    host: &IdentityOAuthHost<'_>,
    user_id: &str,
) -> Result<Vec<IdentityOAuthLinkSummary>, ContractError> {
    host.users
        .list_user_oauth_links(user_id)
        .await?
        .into_iter()
        .map(map_link_summary)
        .collect()
}

pub async fn list_bindable_identity_oauth_providers(
    host: &IdentityOAuthHost<'_>,
    user_id: &str,
) -> Result<Vec<IdentityOAuthProviderSummary>, ContractError> {
    let linked = list_identity_oauth_links(host, user_id)
        .await?
        .into_iter()
        .map(|link| link.provider_type)
        .collect::<std::collections::BTreeSet<_>>();
    let providers = list_enabled_identity_oauth_providers(host)
        .await?
        .into_iter()
        .filter(|provider| !linked.contains(&provider.provider_type))
        .collect();
    Ok(providers)
}

pub async fn resolve_identity_oauth_login_user(
    host: &IdentityOAuthHost<'_>,
    claims: &IdentityClaims,
) -> Result<StoredUserAuthRecord, IdentityOAuthAccountError> {
    let _mutation_guard = lock_identity_oauth_mutation().await;
    let now = Utc::now();
    let provider_enabled = host
        .providers
        .get_oauth_provider_config(&claims.provider_type)
        .await
        .map_err(|err| IdentityOAuthAccountError::Storage(err.to_string()))?
        .is_some_and(|provider| provider.is_enabled);
    let verified_email = claims
        .email_verified
        .then(|| normalize_identity_email(claims.email.as_deref()))
        .flatten();
    match host
        .users
        .resolve_enabled_oauth_linked_user(
            &claims.provider_type,
            &claims.subject,
            claims.username.as_deref(),
            claims.email.as_deref(),
            None,
            verified_email.as_deref(),
            now,
            provider_enabled,
        )
        .await
        .map_err(repository_error)?
    {
        ResolveOAuthLinkedUserOutcome::Linked(user) => return Ok(user),
        ResolveOAuthLinkedUserOutcome::NotLinked => {}
        ResolveOAuthLinkedUserOutcome::ProviderUnavailable => {
            return Err(IdentityOAuthAccountError::ProviderUnavailable);
        }
    }
    drop(_mutation_guard);

    let email = normalize_identity_email(claims.email.as_deref());
    if let Some(email) = email.as_deref() {
        if let Some(existing) = host
            .users
            .find_active_user_auth_by_email_ci(email)
            .await
            .map_err(repository_error)?
        {
            return Err(match existing.auth_source.to_ascii_lowercase().as_str() {
                "local" => IdentityOAuthAccountError::EmailExistsLocal,
                "ldap" => IdentityOAuthAccountError::EmailIsLdap,
                _ => IdentityOAuthAccountError::EmailIsOauth,
            });
        }
    }

    let registration_enabled = host
        .system_config
        .read_system_config_json_value("enable_registration")
        .await
        .map_err(|err| IdentityOAuthAccountError::Storage(err.to_string()))?
        .as_ref()
        .map(system_config_bool)
        .unwrap_or(false);
    if !registration_enabled {
        return Err(IdentityOAuthAccountError::RegistrationDisabled);
    }

    let initial_gift = host
        .system_config
        .read_system_config_json_value("default_user_initial_gift_usd")
        .await
        .map_err(|err| IdentityOAuthAccountError::Storage(err.to_string()))?
        .as_ref()
        .map(|value| system_config_f64(value, 10.0))
        .unwrap_or(10.0);

    let username = unique_oauth_username(host, claims).await?;
    let email_verified = email.is_some() && claims.email_verified;
    let user = host
        .users
        .create_oauth_auth_user(email, email_verified, username, now)
        .await
        .map_err(repository_error)?
        .ok_or_else(|| IdentityOAuthAccountError::Storage("oauth user not created".to_string()))?;
    let owned_wallet_id = match host
        .wallets
        .initialize_auth_user_wallet_with_outcome(&user.id, initial_gift, false)
        .await
    {
        Ok(Some(outcome)) => outcome.created.then_some(outcome.wallet.id),
        Ok(None) => {
            let _ = host
                .wallets
                .rollback_provisional_auth_user_with_wallet(&user.id, None)
                .await;
            return Err(IdentityOAuthAccountError::ProviderUnavailable);
        }
        Err(err) => {
            let _ = host
                .wallets
                .rollback_provisional_auth_user_with_wallet(&user.id, None)
                .await;
            return Err(IdentityOAuthAccountError::Storage(err.to_string()));
        }
    };
    if let Err(err) = host
        .users
        .assign_default_group_to_self_registered_user(&user.id)
        .await
    {
        let _ = host
            .wallets
            .rollback_provisional_auth_user_with_wallet(&user.id, owned_wallet_id.as_deref())
            .await;
        return Err(IdentityOAuthAccountError::Storage(err.to_string()));
    }
    if let Err(err) = bind_oauth_link_for_new_user(host, &user.id, claims, now).await {
        let _ = host
            .wallets
            .rollback_provisional_auth_user_with_wallet(&user.id, owned_wallet_id.as_deref())
            .await;
        return Err(err);
    }
    Ok(user)
}

pub async fn bind_identity_oauth_to_user(
    host: &IdentityOAuthHost<'_>,
    user: &StoredUserAuthRecord,
    claims: &IdentityClaims,
    session_expectation: &BindUserOAuthLinkSessionExpectation,
) -> Result<(), IdentityOAuthAccountError> {
    if user.auth_source.eq_ignore_ascii_case("ldap") {
        return Err(IdentityOAuthAccountError::EmailIsLdap);
    }
    let now = Utc::now();
    match bind_oauth_link(host, &user.id, claims, now, Some(session_expectation)).await? {
        BindUserOAuthLinkOutcome::Bound => {}
        BindUserOAuthLinkOutcome::IdentityAlreadyBoundToUser
        | BindUserOAuthLinkOutcome::UserAlreadyLinkedProvider => {
            return Err(IdentityOAuthAccountError::AlreadyBoundProvider);
        }
        BindUserOAuthLinkOutcome::IdentityBoundToAnotherUser => {
            return Err(IdentityOAuthAccountError::OAuthAlreadyBound);
        }
        BindUserOAuthLinkOutcome::SessionUnavailable => {
            return Err(IdentityOAuthAccountError::BindingSessionUnavailable);
        }
        BindUserOAuthLinkOutcome::UserNotFound
        | BindUserOAuthLinkOutcome::ProviderNotFound
        | BindUserOAuthLinkOutcome::ProviderDisabled => {
            return Err(IdentityOAuthAccountError::ProviderUnavailable);
        }
    }
    if claims.email_verified {
        if let Some(verified_email) = normalize_identity_email(claims.email.as_deref()) {
            host.users
                .upgrade_oauth_email_verification_if_matches(&user.id, &verified_email, now)
                .await
                .map_err(repository_error)?;
        }
    }
    Ok(())
}

pub async fn unbind_identity_oauth(
    host: &IdentityOAuthHost<'_>,
    user: &StoredUserAuthRecord,
    provider_type: &str,
    local_password_login_allowed: bool,
) -> Result<bool, IdentityOAuthAccountError> {
    if user.auth_source.eq_ignore_ascii_case("ldap") {
        return Err(IdentityOAuthAccountError::EmailIsLdap);
    }
    let _mutation_guard = lock_identity_oauth_mutation().await;
    let enabled_provider_types_snapshot = host
        .providers
        .list_oauth_provider_configs()
        .await
        .map_err(|err| IdentityOAuthAccountError::Storage(err.to_string()))?
        .into_iter()
        .filter(|provider| provider.is_enabled)
        .map(|provider| provider.provider_type)
        .collect::<Vec<_>>();
    let outcome = host
        .users
        .delete_user_oauth_link(
            &user.id,
            provider_type.trim(),
            local_password_login_allowed,
            &enabled_provider_types_snapshot,
        )
        .await
        .map_err(repository_error)?;
    match outcome {
        DeleteUserOAuthLinkOutcome::Deleted => Ok(true),
        DeleteUserOAuthLinkOutcome::NotFound => Ok(false),
        DeleteUserOAuthLinkOutcome::LastOAuthBinding => {
            Err(IdentityOAuthAccountError::LastOAuthBinding)
        }
        DeleteUserOAuthLinkOutcome::LastLoginMethod => {
            Err(IdentityOAuthAccountError::LastLoginMethod)
        }
    }
}

async fn stored_provider_config_to_identity_config(
    host: &IdentityOAuthHost<'_>,
    config: StoredOAuthProviderConfig,
) -> Result<IdentityOAuthProviderConfig, IdentityOAuthAccountError> {
    validate_oauth_redirect_uri(config.redirect_uri.trim())
        .map_err(|_| IdentityOAuthAccountError::ProviderUnavailable)?;
    validate_oauth_frontend_callback_url(config.frontend_callback_url.trim())
        .map_err(|_| IdentityOAuthAccountError::ProviderUnavailable)?;
    validate_oauth_provider_endpoint_config(
        &config.provider_type,
        config.authorization_url_override.as_deref(),
        config.token_url_override.as_deref(),
        config.userinfo_url_override.as_deref(),
        config.extra_config.as_ref(),
    )
    .map_err(|_| IdentityOAuthAccountError::ProviderUnavailable)?;
    let defaults = identity_provider_defaults(&config.provider_type);
    let authorization_url = config
        .authorization_url_override
        .clone()
        .or_else(|| defaults.map(|defaults| defaults.0.to_string()))
        .filter(|value| !value.trim().is_empty())
        .ok_or(IdentityOAuthAccountError::ProviderUnavailable)?;
    let token_url = config
        .token_url_override
        .clone()
        .or_else(|| defaults.map(|defaults| defaults.1.to_string()))
        .filter(|value| !value.trim().is_empty())
        .ok_or(IdentityOAuthAccountError::ProviderUnavailable)?;
    let userinfo_url = config
        .userinfo_url_override
        .clone()
        .or_else(|| defaults.map(|defaults| defaults.2.to_string()));
    let client_secret = host
        .providers
        .read_provider_client_secret(&config)
        .await
        .map_err(|_| IdentityOAuthAccountError::ProviderUnavailable)?;

    Ok(IdentityOAuthProviderConfig {
        provider_type: config.provider_type,
        display_name: config.display_name,
        authorization_url,
        token_url,
        userinfo_url,
        client_id: config.client_id,
        client_secret,
        scopes: config.scopes.unwrap_or_default(),
        redirect_uri: config.redirect_uri,
        frontend_callback_url: config.frontend_callback_url,
        attribute_mapping: config.attribute_mapping,
        extra_config: config.extra_config,
    })
}

fn identity_provider_defaults(
    provider_type: &str,
) -> Option<(&'static str, &'static str, &'static str)> {
    match provider_type.trim().to_ascii_lowercase().as_str() {
        "linuxdo" => Some((
            LINUXDO_AUTHORIZE_URL,
            LINUXDO_TOKEN_URL,
            LINUXDO_USERINFO_URL,
        )),
        _ => None,
    }
}

fn map_link_summary(
    row: StoredUserOAuthLinkSummary,
) -> Result<IdentityOAuthLinkSummary, ContractError> {
    Ok(IdentityOAuthLinkSummary {
        provider_type: row.provider_type,
        display_name: row.display_name,
        provider_username: row.provider_username,
        provider_email: row.provider_email,
        linked_at: row.linked_at.map(|value| value.to_rfc3339()),
        last_login_at: row.last_login_at.map(|value| value.to_rfc3339()),
        provider_enabled: row.provider_enabled,
    })
}

async fn unique_oauth_username(
    host: &IdentityOAuthHost<'_>,
    claims: &IdentityClaims,
) -> Result<String, IdentityOAuthAccountError> {
    let base = normalize_oauth_username(
        claims
            .username
            .as_deref()
            .or(claims.display_name.as_deref())
            .or_else(|| {
                claims
                    .email
                    .as_deref()
                    .and_then(|email| email.split('@').next())
            })
            .unwrap_or("oauth_user"),
    );
    for attempt in 0..8 {
        let candidate = if attempt == 0 {
            base.clone()
        } else {
            format!(
                "{}_{}",
                base.chars().take(20).collect::<String>(),
                short_uuid()
            )
        };
        let taken = host
            .users
            .find_user_auth_by_username(&candidate)
            .await
            .map_err(repository_error)?
            .is_some();
        if !taken {
            return Ok(candidate);
        }
    }
    Ok(format!("oauth_{}", short_uuid()))
}

async fn bind_oauth_link(
    host: &IdentityOAuthHost<'_>,
    user_id: &str,
    claims: &IdentityClaims,
    now: chrono::DateTime<Utc>,
    session_expectation: Option<&BindUserOAuthLinkSessionExpectation>,
) -> Result<BindUserOAuthLinkOutcome, IdentityOAuthAccountError> {
    let _mutation_guard = lock_identity_oauth_mutation().await;
    let provider_enabled = host
        .providers
        .get_oauth_provider_config(&claims.provider_type)
        .await
        .map_err(|err| IdentityOAuthAccountError::Storage(err.to_string()))?
        .is_some_and(|provider| provider.is_enabled);
    if !provider_enabled {
        return Ok(BindUserOAuthLinkOutcome::ProviderNotFound);
    }
    host.users
        .bind_user_oauth_link(
            user_id,
            &claims.provider_type,
            &claims.subject,
            claims.username.as_deref(),
            claims.email.as_deref(),
            None,
            now,
            provider_enabled,
            session_expectation,
        )
        .await
        .map_err(repository_error)
}

async fn bind_oauth_link_for_new_user(
    host: &IdentityOAuthHost<'_>,
    user_id: &str,
    claims: &IdentityClaims,
    now: chrono::DateTime<Utc>,
) -> Result<(), IdentityOAuthAccountError> {
    match bind_oauth_link(host, user_id, claims, now, None).await? {
        BindUserOAuthLinkOutcome::Bound => Ok(()),
        BindUserOAuthLinkOutcome::IdentityAlreadyBoundToUser
        | BindUserOAuthLinkOutcome::IdentityBoundToAnotherUser => {
            Err(IdentityOAuthAccountError::OAuthAlreadyBound)
        }
        BindUserOAuthLinkOutcome::UserAlreadyLinkedProvider => {
            Err(IdentityOAuthAccountError::AlreadyBoundProvider)
        }
        BindUserOAuthLinkOutcome::SessionUnavailable => {
            Err(IdentityOAuthAccountError::BindingSessionUnavailable)
        }
        BindUserOAuthLinkOutcome::UserNotFound
        | BindUserOAuthLinkOutcome::ProviderNotFound
        | BindUserOAuthLinkOutcome::ProviderDisabled => {
            Err(IdentityOAuthAccountError::ProviderUnavailable)
        }
    }
}

fn normalize_identity_email(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_lowercase)
}

fn normalize_oauth_username(value: &str) -> String {
    let mut normalized = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    while normalized.contains("__") {
        normalized = normalized.replace("__", "_");
    }
    normalized = normalized
        .trim_matches(|ch| matches!(ch, '_' | '-' | '.'))
        .chars()
        .take(30)
        .collect();
    if normalized.len() < 3 || is_reserved_username(&normalized) {
        normalized = format!("oauth_{}", short_uuid());
    }
    normalized
}

fn is_reserved_username(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "admin" | "root" | "system" | "api" | "test" | "demo" | "user" | "guest" | "bot"
    )
}

fn short_uuid() -> String {
    Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// One-argument form of the canonical two-argument helper
/// (`aether_contracts::handler_values::system_config_bool`). Both call sites
/// below load a single config key and treat an unrecognised value as
/// "disabled", i.e. the canonical `default` is `false` everywhere here.
fn system_config_bool(value: &Value) -> bool {
    aether_contracts::handler_values::system_config_bool(Some(value), false)
}

fn system_config_f64(value: &Value, default: f64) -> f64 {
    match value {
        Value::Number(value) => value.as_f64().unwrap_or(default),
        Value::String(value) => value.trim().parse::<f64>().unwrap_or(default),
        _ => default,
    }
}

/// Environment kill-switch for the OAuth module.
///
/// Pure environment read, carried over with the module: it needs no host state,
/// so keeping it here avoids a second port for one `std::env::var`.
fn module_available_from_env(env_key: &str, default_available: bool) -> bool {
    match std::env::var(env_key) {
        Ok(value) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "yes"
        ),
        Err(_) => default_available,
    }
}

fn repository_error(error: ContractError) -> IdentityOAuthAccountError {
    IdentityOAuthAccountError::Storage(error.to_string())
}
