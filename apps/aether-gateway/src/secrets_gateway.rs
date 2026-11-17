//! `GatewayError`-shaped wrappers over `aether-system-config`'s migration entry
//! points.
//!
//! They live at the crate root rather than inside `handlers::shared` because
//! `state/` calls them too: while they sat in the handler tree, every migration
//! the state layer ran was an edge `state -> handlers`, which is one of the two
//! directions of a real cycle. Here both sides point at this module and the cycle
//! loses that edge.

use aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord;
use aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig;
use aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig;
use aether_system_config::{BarkDeviceKeyBinding, SmtpPasswordBinding};

use crate::{AppState, GatewayError};

pub(crate) async fn decrypt_or_migrate_smtp_password(
    state: &AppState,
    binding: &SmtpPasswordBinding,
    stored: String,
) -> Result<String, GatewayError> {
    aether_system_config::decrypt_or_migrate_smtp_password(state, binding, stored)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_bark_device_key(
    state: &AppState,
    binding: &BarkDeviceKeyBinding,
    stored_value: String,
) -> Result<String, GatewayError> {
    aether_system_config::decrypt_or_migrate_bark_device_key(state, binding, stored_value)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_system_config_secret(
    state: &AppState,
    key: &str,
    stored_value: String,
) -> Result<String, GatewayError> {
    aether_system_config::decrypt_or_migrate_system_config_secret(state, key, stored_value)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_ldap_bind_password(
    state: &AppState,
    config: &StoredLdapModuleConfig,
) -> Result<Option<String>, GatewayError> {
    aether_system_config::decrypt_or_migrate_ldap_bind_password(state, config)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_identity_oauth_provider_client_secret(
    state: &AppState,
    provider: &StoredOAuthProviderConfig,
) -> Result<Option<String>, GatewayError> {
    aether_system_config::decrypt_or_migrate_identity_oauth_provider_client_secret(state, provider)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_auth_api_key_secret(
    state: &AppState,
    initial: &StoredAuthApiKeyExportRecord,
) -> Result<String, GatewayError> {
    aether_system_config::decrypt_or_migrate_auth_api_key_secret(state, initial)
        .await
        .map_err(GatewayError::from)
}
