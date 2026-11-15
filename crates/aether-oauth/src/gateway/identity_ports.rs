//! Ports the identity OAuth account flows need from the host.
//!
//! Extracted from `apps/aether-gateway/src/oauth/identity_repo.rs`. That file
//! took `&AppState` and reached 15 host operations across four unrelated
//! capabilities: provider configuration, user/identity persistence, wallet
//! provisioning, and system configuration. A single 15-method trait would force
//! every test stub to implement all of it, so the seam is cut where the host
//! capabilities are actually orthogonal — listing providers needs nothing from
//! the user repository, and listing a user's links needs nothing from the
//! provider source. [`IdentityOAuthHost`] bundles the four behind one parameter
//! object so the moved functions do not thread four references each; a caller
//! (or a test) may still supply narrow stubs because the traits themselves are
//! separate.
//!
//! Every method is non-generic, so `&dyn` use stays possible
//! (Rust API Guidelines C-OBJECT).

use aether_contracts::ContractError;
use aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig;
use aether_data_contracts::repository::users::{
    BindUserOAuthLinkOutcome, BindUserOAuthLinkSessionExpectation, DeleteUserOAuthLinkOutcome,
    ResolveOAuthLinkedUserOutcome, StoredUserAuthRecord, StoredUserOAuthLinkSummary,
};
use aether_data_contracts::repository::wallet::InitializeAuthWalletOutcome;
use async_trait::async_trait;
use chrono::{DateTime, Utc};

/// Configured identity OAuth providers, plus the client secret they carry.
///
/// `read_provider_client_secret` is part of this capability rather than a
/// separate port because the secret is a property of the provider record: the
/// host implementation must decrypt *and* migrate the stored envelope, and
/// callers never need one without the other.
#[async_trait]
pub trait IdentityOAuthProviderSource: Send + Sync {
    async fn list_oauth_provider_configs(
        &self,
    ) -> Result<Vec<StoredOAuthProviderConfig>, ContractError>;

    async fn get_oauth_provider_config(
        &self,
        provider_type: &str,
    ) -> Result<Option<StoredOAuthProviderConfig>, ContractError>;

    /// Decrypts the provider's client secret, migrating the stored envelope if
    /// it was written under a retired key.
    ///
    /// `Ok(None)` means the provider stores no secret; `Err` means the stored
    /// envelope could not be opened.
    async fn read_provider_client_secret(
        &self,
        provider: &StoredOAuthProviderConfig,
    ) -> Result<Option<String>, ContractError>;
}

/// Raw system-configuration values by key.
///
/// Deliberately untyped: the identity flows read `enable_registration`,
/// `default_user_initial_gift_usd` and `module.oauth.enabled`, and each call
/// site decides how to coerce. A typed accessor per key would put knowledge of
/// these keys in the port, which is exactly the coupling this extraction
/// removes.
#[async_trait]
pub trait SystemConfigJsonSource: Send + Sync {
    async fn read_system_config_json_value(
        &self,
        key: &str,
    ) -> Result<Option<serde_json::Value>, ContractError>;
}

/// Wallet provisioning for a user created by an OAuth registration.
///
/// Separate from [`IdentityOAuthUserRepository`] because it is the only part of
/// the flow that touches balances, and because the rollback compensation pair
/// must be able to fail independently of the user record write.
#[async_trait]
pub trait IdentityOAuthWalletProvisioner: Send + Sync {
    /// `Ok(None)` means wallets are not configured, which the flow treats as
    /// "provisioning unavailable" and compensates by rolling the user back.
    async fn initialize_auth_user_wallet_with_outcome(
        &self,
        user_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<InitializeAuthWalletOutcome>, ContractError>;

    async fn rollback_provisional_auth_user_with_wallet(
        &self,
        user_id: &str,
        wallet_id: Option<&str>,
    ) -> Result<(), ContractError>;
}

/// User and OAuth-link persistence.
///
/// These mirror the gateway's data-state methods of the same name one-to-one, so
/// the host implementation is a straight delegation and the moved logic reads
/// the same as it did against `AppState`.
#[async_trait]
pub trait IdentityOAuthUserRepository: Send + Sync {
    async fn list_user_oauth_links(
        &self,
        user_id: &str,
    ) -> Result<Vec<StoredUserOAuthLinkSummary>, ContractError>;

    async fn find_user_auth_by_username(
        &self,
        username: &str,
    ) -> Result<Option<StoredUserAuthRecord>, ContractError>;

    async fn find_active_user_auth_by_email_ci(
        &self,
        email: &str,
    ) -> Result<Option<StoredUserAuthRecord>, ContractError>;

    /// Resolves an existing link, honouring the provider's enabled snapshot.
    ///
    /// `extra_data` stays an argument even though the identity flow always
    /// passes `None`: the data layer's signature is the contract, and dropping
    /// it here would make the host implementation guess.
    #[allow(clippy::too_many_arguments)]
    async fn resolve_enabled_oauth_linked_user(
        &self,
        provider_type: &str,
        provider_user_id: &str,
        provider_username: Option<&str>,
        provider_email: Option<&str>,
        extra_data: Option<serde_json::Value>,
        verified_email: Option<&str>,
        touched_at: DateTime<Utc>,
        provider_enabled_snapshot: bool,
    ) -> Result<ResolveOAuthLinkedUserOutcome, ContractError>;

    async fn create_oauth_auth_user(
        &self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        created_at: DateTime<Utc>,
    ) -> Result<Option<StoredUserAuthRecord>, ContractError>;

    #[allow(clippy::too_many_arguments)]
    async fn bind_user_oauth_link(
        &self,
        user_id: &str,
        provider_type: &str,
        provider_user_id: &str,
        provider_username: Option<&str>,
        provider_email: Option<&str>,
        extra_data: Option<serde_json::Value>,
        linked_at: DateTime<Utc>,
        provider_enabled_snapshot: bool,
        session_expectation: Option<&BindUserOAuthLinkSessionExpectation>,
    ) -> Result<BindUserOAuthLinkOutcome, ContractError>;

    async fn delete_user_oauth_link(
        &self,
        user_id: &str,
        provider_type: &str,
        local_password_login_allowed: bool,
        enabled_provider_types_snapshot: &[String],
    ) -> Result<DeleteUserOAuthLinkOutcome, ContractError>;

    async fn upgrade_oauth_email_verification_if_matches(
        &self,
        user_id: &str,
        verified_email: &str,
        verified_at: DateTime<Utc>,
    ) -> Result<bool, ContractError>;

    async fn assign_default_group_to_self_registered_user(
        &self,
        user_id: &str,
    ) -> Result<(), ContractError>;
}

/// The four host capabilities, bundled so a function signature stays one
/// parameter.
pub struct IdentityOAuthHost<'a> {
    pub providers: &'a dyn IdentityOAuthProviderSource,
    pub users: &'a dyn IdentityOAuthUserRepository,
    pub wallets: &'a dyn IdentityOAuthWalletProvisioner,
    pub system_config: &'a dyn SystemConfigJsonSource,
}
