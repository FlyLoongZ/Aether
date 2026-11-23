//! What the system-transfer document may ask of the process it runs in.
//!
//! The rule: anything reachable through [`AdminHostCore`](aether_admin_api::AdminHostCore) —
//! which names the data-layer operations this family used to spell `state.data()` —
//! `SystemConfigSource`, `SecretOpener`, `SecretKeyRing`, `ProviderHost`, `SystemHost`,
//! `UsersHost`, `ModelHost` or `AuthHost` does not go on this trait. A write that was a data
//! write plus `UsersHost::invalidate_auth_context_cache` stays one crate-local function.
//!
//! Ten methods are left: the in-process stores the app's test builds seed and their
//! `cfg(test)`-empty production twins, the auth-user overlay, `upsert_oauth_provider_config` with
//! its refusal to disable the last login provider, and
//! `open_identity_oauth_provider_client_secret`, which re-seals a legacy envelope and CASes the
//! row.

use std::future::Future;

use aether_admin_api::AdminHostCore;
use aether_admin_auth::host::AuthHost;
use aether_admin_model::host::ModelHost;
use aether_domain_provider::host::ProviderHost;
use aether_domain_system::SystemHost;
use aether_domain_users::UsersHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::oauth_providers::{
    StoredOAuthProviderConfig, UpsertOAuthProviderConfigRecord,
};
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserExportRow};
use aether_data_contracts::repository::wallet::{StoredWalletSnapshot, WalletLookupKey};
use aether_system_config::{
    LdapBindPasswordStore, SecretKeyRing, SecretOpener, SystemConfigSource,
};
use serde_json::Value;

/// What a system-transfer handler may ask of its process. The four supertraits cover what this
/// document reads and writes: the provider catalogue and its models, the system settings and proxy
/// nodes, the user lifecycle, and the global-model catalogue.
pub trait SystemTransferHost:
    AdminHostCore
    + SystemConfigSource
    + SecretKeyRing
    + SecretOpener
    + ProviderHost
    + SystemHost
    + UsersHost
    + ModelHost
    + AuthHost
    + LdapBindPasswordStore
{
    // ---------------------------------------------------------------------
    // 1. Records the host answers with `cfg(test)` behaviour
    // ---------------------------------------------------------------------

    /// A user's `model_capability_settings`.
    ///
    /// Not a plain data read: a test build reads `auth_user_model_capability_store`, and every
    /// build reads through the 30-second `user_model_capability_settings_cache`.
    fn read_user_model_capability_settings(
        &self,
        user_id: &str,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send;

    /// Writes a user wallet's imported snapshot.
    ///
    /// A test build writes `auth_wallet_store` instead of the wallet repository.
    #[allow(clippy::too_many_arguments)]
    fn update_auth_user_wallet_snapshot(
        &self,
        user_id: &str,
        balance: f64,
        gift_balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_recharged: f64,
        total_consumed: f64,
        total_refunded: f64,
        total_adjusted: f64,
        updated_at: Option<u64>,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send;

    /// Writes a standalone API key's wallet imported snapshot.
    ///
    /// Same `cfg(test)` store as [`Self::update_auth_user_wallet_snapshot`].
    #[allow(clippy::too_many_arguments)]
    fn update_auth_api_key_wallet_snapshot(
        &self,
        api_key_id: &str,
        balance: f64,
        gift_balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_recharged: f64,
        total_consumed: f64,
        total_refunded: f64,
        total_adjusted: f64,
        updated_at: Option<u64>,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send;

    /// Restores a wallet only if it still equals `before`, owner-checked.
    ///
    /// `false` is a lost race, not a failure: the rollback keeps going and reports
    /// the conflict.
    fn restore_wallet_if_snapshot_matches(
        &self,
        before: &StoredWalletSnapshot,
        after: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send;

    /// Deletes a wallet only if it still equals `expected` and nothing references it.
    ///
    /// Wallet-id compensation is refused: the owner predicate is what stops a
    /// rollback from destroying a wallet another writer re-created.
    fn delete_wallet_if_snapshot_matches_and_unreferenced(
        &self,
        expected: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send;

    /// Compare-and-restores a user's auth row, export row and two settings columns.
    ///
    /// Eight arguments because the compare and the write are one operation per
    /// column: `false` is "another writer moved it, skipped".
    #[allow(clippy::too_many_arguments)]
    fn restore_local_auth_user_state_if_matches(
        &self,
        expected_auth: &StoredUserAuthRecord,
        restored_auth: &StoredUserAuthRecord,
        expected_export: &StoredUserExportRow,
        restored_export: &StoredUserExportRow,
        expected_model_capability_settings: Option<&Value>,
        restored_model_capability_settings: Option<Value>,
        expected_feature_settings: Option<&Value>,
        restored_feature_settings: Option<Value>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send;

    /// Compare-and-restores one user's password hash.
    ///
    /// Split from `restore_local_auth_user_state_if_matches` because a nullable password hash
    /// has its own compare-and-write, and because the write bumps `security_version`.
    fn restore_local_auth_user_password_hash_if_matches(
        &self,
        user_id: &str,
        expected_password_hash: Option<&str>,
        password_hash: Option<String>,
        updated_at: chrono::DateTime<chrono::Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send;

    // ---------------------------------------------------------------------
    // 2. The auth-user overlay, as data
    // ---------------------------------------------------------------------

    /// The auth users this host answers `find_user_auth_by_id` from outside its data layer. `None`
    /// in every production build; `Some(rows)` for a host keeping an in-process overlay, as the
    /// gateway's test builds do. The rollback journal synthesises an export row whenever the host
    /// has one.
    fn host_local_auth_users(&self) -> Option<Vec<StoredUserAuthRecord>>;

    // ---------------------------------------------------------------------
    // 3. A process-wide lock
    // ---------------------------------------------------------------------

    /// Opens one identity-OAuth provider's stored client secret, migrating it.
    ///
    /// The migration re-seals a legacy envelope under the current key and compare-and-swaps the
    /// provider row, which needs `OAuthProviderSecretStore`, a store rather than a ring.
    fn open_identity_oauth_provider_client_secret(
        &self,
        provider: &StoredOAuthProviderConfig,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send;

    /// Inserts or replaces one identity-OAuth provider. `None` means no OAuth provider store; a
    /// `409` `ContractError::Client` means disabling the row would lock out users who can only log
    /// in through it. The app holds the identity lock across both decisions.
    fn upsert_oauth_provider_config(
        &self,
        record: &UpsertOAuthProviderConfigRecord,
    ) -> impl Future<Output = Result<Option<StoredOAuthProviderConfig>, ContractError>> + Send;
}
