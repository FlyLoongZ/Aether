//! App-side implementations of the `aether-oauth` gateway ports.
//!
//! `aether_oauth::gateway` cannot name `AppState` or `AdminAppState` (the app
//! depends on the crate, never the other way round), so the identity OAuth state
//! store and the proxy resolver are parameterised by the narrow traits declared
//! in `aether_oauth::gateway::ports`. This file is the single place where those
//! traits meet the gateway.
//!
//! Every fallible method maps `GatewayError` onto `aether_contracts::ContractError`
//! with `GatewayError::into_contract_error()`. The reverse conversion lives in
//! `crate::error` as `impl From<ContractError> for GatewayError`; the orphan rule
//! forbids the `From<GatewayError> for ContractError` direction, and adding it
//! would drag the crate back into depending on the app.
//!
//! NOTE: `aether_oauth::gateway::state_store` accepts `impl OAuthStateKv +
//! OAuthStateSecretSealer` and `aether_oauth::gateway::proxy` accepts
//! `impl OAuthProxyResolver`, so no blanket impls or `Box<dyn _>` are needed.
//!
//! The one thing this file no longer holds is the app-side facade over the
//! identity account flows (`list_enabled_identity_oauth_providers`,
//! `identity_oauth_host` and five siblings). Their only caller was
//! `handlers/public/support/oauth.rs`, which is now `aether_public_auth`'s `oauth`
//! module and calls `aether_oauth::gateway::*` with the host it was handed
//! directly. The port impls stay because `tests/frontdoor/oauth.rs`,
//! `state/oauth.rs` and `handlers/admin/provider/mod.rs` still need them.

use aether_contracts::{ContractError, ProxySnapshot};
use aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig;
use aether_data_contracts::repository::users::{
    BindUserOAuthLinkOutcome, BindUserOAuthLinkSessionExpectation, DeleteUserOAuthLinkOutcome,
    ResolveOAuthLinkedUserOutcome, StoredUserAuthRecord, StoredUserOAuthLinkSummary,
};
use aether_data_contracts::repository::wallet::InitializeAuthWalletOutcome;
use aether_oauth::gateway::{
    IdentityOAuthProviderSource, IdentityOAuthUserRepository, IdentityOAuthWalletProvisioner,
    OAuthProxyResolver, OAuthStateKv, OAuthStateSecretSealer, SystemConfigJsonSource,
};
use async_trait::async_trait;
use serde_json::Value;

use crate::secrets_gateway::decrypt_or_migrate_identity_oauth_provider_client_secret;
use crate::{AppState, GatewayError};
use aether_system_config::{open_runtime_secret_payload, seal_runtime_secret_payload};

/// Runtime KV used to hold the pending identity OAuth state.
///
/// The delegate is `AppState::runtime_kv_setex` / `runtime_kv_get` /
/// `runtime_kv_getdel`, i.e. the `RuntimeState` backend (memory or Redis)
/// directly — not the data layer — because the record is a 10-minute cache
/// entry, not durable state.
#[async_trait]
impl OAuthStateKv for AppState {
    async fn kv_get(&self, key: &str) -> Result<Option<String>, ContractError> {
        AppState::runtime_kv_get(self, key)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn kv_getdel(&self, key: &str) -> Result<Option<String>, ContractError> {
        AppState::runtime_kv_getdel(self, key)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn kv_setex(
        &self,
        key: &str,
        value: &str,
        ttl_seconds: u64,
    ) -> Result<(), ContractError> {
        AppState::runtime_kv_setex(self, key, value, ttl_seconds)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}

/// Runtime secret envelope used to seal the stored state.
///
/// `open_runtime_secret_payload` already tries the current root key and then the
/// previous one, which is what the state store relies on for a rolling key
/// rotation; it also logs failures with the purpose family only.
impl OAuthStateSecretSealer for AppState {
    fn seal_secret(&self, purpose: &str, plaintext: &str) -> Option<String> {
        seal_runtime_secret_payload(self, purpose, plaintext)
    }

    fn open_secret(&self, purpose: &str, stored: &str) -> Option<String> {
        open_runtime_secret_payload(self, purpose, stored)
    }
}

/// System proxy only — enough for identity OAuth login/bind redirects.
#[async_trait]
impl OAuthProxyResolver for AppState {
    async fn resolve_system_proxy_snapshot(&self) -> Option<ProxySnapshot> {
        AppState::resolve_system_proxy_snapshot(self).await
    }

    async fn resolve_configured_proxy_snapshot(
        &self,
        raw: Option<&Value>,
    ) -> Option<ProxySnapshot> {
        AppState::resolve_configured_proxy_snapshot(self, raw).await
    }

    async fn resolve_proxy_node_snapshot(&self, node_id: Option<&str>) -> Option<ProxySnapshot> {
        AppState::resolve_proxy_node_snapshot(self, node_id).await
    }
}

/// Admin provider OAuth operations resolve proxies through the same host: the
/// temporary-node lookup they add is `AppState::resolve_proxy_node_snapshot`,
/// which is exactly what this impl already does, so there is no second impl.
/// An `AdminAppState<'_>` reaches this one through its `Deref<Target = AppState>`.

// ---------------------------------------------------------------------------
// Identity OAuth account flows (`aether_oauth::gateway::identity_ports`).
//
// `identity_repo.rs` used to live in this directory and reach 19 host
// operations straight off `AppState`. It now lives in the crate, so the same
// operations arrive through four capability traits. The split follows the
// traits, not the call sites: listing providers must not require a user
// repository, and provisioning a wallet must not require the provider source.
// ---------------------------------------------------------------------------

/// `aether-data` failures carry no HTTP status; they are all internal.
fn data_error(error: aether_data::DataLayerError) -> ContractError {
    ContractError::Internal(error.to_string())
}

#[async_trait]
impl IdentityOAuthProviderSource for AppState {
    async fn list_oauth_provider_configs(
        &self,
    ) -> Result<Vec<StoredOAuthProviderConfig>, ContractError> {
        AppState::list_oauth_provider_configs(self)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn get_oauth_provider_config(
        &self,
        provider_type: &str,
    ) -> Result<Option<StoredOAuthProviderConfig>, ContractError> {
        AppState::get_oauth_provider_config(self, provider_type)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn read_provider_client_secret(
        &self,
        provider: &StoredOAuthProviderConfig,
    ) -> Result<Option<String>, ContractError> {
        // Decryption *and* envelope migration: a record written under a retired
        // key is re-sealed here, which is why this cannot be a pure read.
        decrypt_or_migrate_identity_oauth_provider_client_secret(self, provider)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}

#[async_trait]
impl SystemConfigJsonSource for AppState {
    async fn read_system_config_json_value(
        &self,
        key: &str,
    ) -> Result<Option<Value>, ContractError> {
        AppState::read_system_config_json_value(self, key)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}

#[async_trait]
impl IdentityOAuthWalletProvisioner for AppState {
    async fn initialize_auth_user_wallet_with_outcome(
        &self,
        user_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<InitializeAuthWalletOutcome>, ContractError> {
        AppState::initialize_auth_user_wallet_with_outcome(
            self,
            user_id,
            initial_gift_usd,
            unlimited,
        )
        .await
        .map_err(GatewayError::into_contract_error)
    }

    async fn rollback_provisional_auth_user_with_wallet(
        &self,
        user_id: &str,
        wallet_id: Option<&str>,
    ) -> Result<(), ContractError> {
        AppState::rollback_provisional_auth_user_with_wallet(self, user_id, wallet_id)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}

#[async_trait]
impl IdentityOAuthUserRepository for AppState {
    async fn list_user_oauth_links(
        &self,
        user_id: &str,
    ) -> Result<Vec<StoredUserOAuthLinkSummary>, ContractError> {
        self.data
            .list_user_oauth_links(user_id)
            .await
            .map_err(data_error)
    }

    async fn find_user_auth_by_username(
        &self,
        username: &str,
    ) -> Result<Option<StoredUserAuthRecord>, ContractError> {
        self.data
            .find_user_auth_by_username(username)
            .await
            .map_err(data_error)
    }

    async fn find_active_user_auth_by_email_ci(
        &self,
        email: &str,
    ) -> Result<Option<StoredUserAuthRecord>, ContractError> {
        self.data
            .find_active_user_auth_by_email_ci(email)
            .await
            .map_err(data_error)
    }

    async fn resolve_enabled_oauth_linked_user(
        &self,
        provider_type: &str,
        provider_user_id: &str,
        provider_username: Option<&str>,
        provider_email: Option<&str>,
        extra_data: Option<Value>,
        verified_email: Option<&str>,
        touched_at: chrono::DateTime<chrono::Utc>,
        provider_enabled_snapshot: bool,
    ) -> Result<ResolveOAuthLinkedUserOutcome, ContractError> {
        self.data
            .resolve_enabled_oauth_linked_user(
                provider_type,
                provider_user_id,
                provider_username,
                provider_email,
                extra_data,
                verified_email,
                touched_at,
                provider_enabled_snapshot,
            )
            .await
            .map_err(data_error)
    }

    async fn create_oauth_auth_user(
        &self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        created_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<Option<StoredUserAuthRecord>, ContractError> {
        self.data
            .create_oauth_auth_user(email, email_verified, username, created_at)
            .await
            .map_err(data_error)
    }

    async fn bind_user_oauth_link(
        &self,
        user_id: &str,
        provider_type: &str,
        provider_user_id: &str,
        provider_username: Option<&str>,
        provider_email: Option<&str>,
        extra_data: Option<Value>,
        linked_at: chrono::DateTime<chrono::Utc>,
        provider_enabled_snapshot: bool,
        session_expectation: Option<&BindUserOAuthLinkSessionExpectation>,
    ) -> Result<BindUserOAuthLinkOutcome, ContractError> {
        self.data
            .bind_user_oauth_link(
                user_id,
                provider_type,
                provider_user_id,
                provider_username,
                provider_email,
                extra_data,
                linked_at,
                provider_enabled_snapshot,
                session_expectation,
            )
            .await
            .map_err(data_error)
    }

    async fn delete_user_oauth_link(
        &self,
        user_id: &str,
        provider_type: &str,
        local_password_login_allowed: bool,
        enabled_provider_types_snapshot: &[String],
    ) -> Result<DeleteUserOAuthLinkOutcome, ContractError> {
        self.data
            .delete_user_oauth_link(
                user_id,
                provider_type,
                local_password_login_allowed,
                enabled_provider_types_snapshot,
            )
            .await
            .map_err(data_error)
    }

    async fn upgrade_oauth_email_verification_if_matches(
        &self,
        user_id: &str,
        verified_email: &str,
        verified_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool, ContractError> {
        self.data
            .upgrade_oauth_email_verification_if_matches(user_id, verified_email, verified_at)
            .await
            .map_err(data_error)
    }

    async fn assign_default_group_to_self_registered_user(
        &self,
        user_id: &str,
    ) -> Result<(), ContractError> {
        AppState::assign_default_group_to_self_registered_user(self, user_id)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}
