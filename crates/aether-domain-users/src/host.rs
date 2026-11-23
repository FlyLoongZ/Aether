//! What the user-management handler family needs from the process it runs in.
//!
//! The rule: anything reachable through [`AdminHostCore`] or `runtime` does not go here, so
//! the one-line forwards are the host methods `AdminHostCore` already names. What remains: reads `AppState`
//! answers from its in-memory stores under `cfg(test)`; host-local caches and the 30-second
//! read-through; multi-step orchestration such as `effective_default_user_group_id`; the key
//! ring, and a migration that also compare-and-swaps the row; and the wallet mutations with
//! test seams. The crate cannot name the app's session view, so `list_user_sessions` returns
//! [`AdminUserSessionView`]. The wallet mutation outcome needs no local shape at all: it is the
//! data layer's `LocalMutationOutcome`.

use std::future::Future;

use aether_admin_api::AdminHostCore;
use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::{
    CreateUserApiKeyRecord, StoredAuthApiKeyExportRecord,
};
use aether_data_contracts::repository::users::{
    StoredUserAuthRecord, StoredUserGroup, StoredUserSummary,
};
use aether_data_contracts::repository::wallet::{
    AdminWalletPaymentOrderRecord, AdminWalletTransactionRecord, InitializeAuthWalletOutcome,
    StoredWalletSnapshot, WalletLookupKey,
};
use aether_gateway_data::LocalMutationOutcome;
use aether_system_config::ports::SecretKeyRing;
use chrono::{DateTime, Utc};
use std::collections::BTreeMap;

/// A data-layer failure, in the contract's vocabulary.
///
/// Re-exported from `aether-admin-observability` rather than restated, so the rule lives
/// once: every `DataLayerError` becomes `ContractError::Internal`, which is a 500.
pub use aether_admin_observability::host::data_layer_error;

/// One admin-visible session row.
///
/// The app's `GatewayUserSessionView` carries 16 fields for the session *runtime*; the
/// admin list renders eight, so this crate gets its own view.
#[derive(Debug, Clone, PartialEq)]
pub struct AdminUserSessionView {
    pub id: String,
    pub device_label: Option<String>,
    pub ip_address: Option<String>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub revoke_reason: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// The result of crediting one payment order.
///
/// The data layer's [`LocalMutationOutcome`] with the payload the wallet path produces: the
/// credited order row, plus whether the credit actually moved anything. The four cases stay
/// distinct because they drive four different HTTP answers, and that classification belongs to
/// the wallet subsystem, not to this crate.
pub type AdminCreditPaymentOrderOutcome =
    LocalMutationOutcome<(AdminWalletPaymentOrderRecord, bool)>;

/// What a user-management handler may ask of the process it runs in.
///
/// [`AdminHostCore`] is a supertrait, so `H: UsersHost` also gives the family the
/// data-layer forwards and the four wallet-batch operations. Errors are [`ContractError`].
pub trait UsersHost: AdminHostCore + aether_contracts::SystemConfigJsonReader {
    // ---------------------------------------------------------------------
    // 1. Reads and writes the host answers with `cfg(test)` behaviour
    // ---------------------------------------------------------------------

    /// Whether user rows are writable in this process.
    ///
    /// Not `has_user_reader()`: in test builds a seeded `AppState` answers `true`
    /// before any data backend exists, and the writers all gate on this.
    fn has_auth_user_write_capability(&self) -> bool;

    /// Whether wallets are writable in this process. Same test-build caveat.
    fn has_auth_wallet_write_capability(&self) -> bool;

    fn find_user_auth_by_id<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    fn find_user_auth_by_identifier<'a>(
        &'a self,
        identifier: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    /// Summaries for a set of ids, filled from the user reader first and the auth store
    /// second. Not two data-layer reads: a test build's users live in the auth store, and a
    /// production user may exist in only one of the two.
    fn resolve_auth_user_summaries_by_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<BTreeMap<String, StoredUserSummary>, ContractError>> + Send + 'a;

    fn count_active_admin_users<'a>(
        &'a self,
    ) -> impl Future<Output = Result<u64, ContractError>> + Send + 'a;

    fn count_user_pending_refunds<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<u64, ContractError>> + Send + 'a;

    fn count_user_pending_payment_orders<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<u64, ContractError>> + Send + 'a;

    fn is_other_user_auth_email_taken<'a>(
        &'a self,
        email: &'a str,
        user_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    fn is_other_user_auth_username_taken<'a>(
        &'a self,
        username: &'a str,
        user_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    fn create_local_auth_user_with_settings<'a>(
        &'a self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        password_hash: String,
        role: String,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    fn update_local_auth_user_profile<'a>(
        &'a self,
        user_id: &'a str,
        email_present: bool,
        email: Option<String>,
        email_verified: Option<bool>,
        username: Option<String>,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    fn update_local_auth_user_admin_fields<'a>(
        &'a self,
        user_id: &'a str,
        role: Option<String>,
        is_active: Option<bool>,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    fn reset_local_auth_user_password_and_revoke_sessions<'a>(
        &'a self,
        user_id: &'a str,
        password_hash: String,
        changed_at: DateTime<Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    fn delete_local_auth_user<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Undo a half-provisioned account: purge the guarded wallet, then the user.
    ///
    /// One method rather than two deletes because the ordering is the point: wallets
    /// reference the user with `SET NULL`, and a funded wallet must not be deleted.
    fn rollback_provisional_auth_user_with_wallet<'a>(
        &'a self,
        user_id: &'a str,
        wallet_id: Option<&'a str>,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. Host-local caches
    // ---------------------------------------------------------------------

    /// Drop every auth-derived cache after a mutation. Clears `auth_context_cache`,
    /// `auth_snapshot_cache` and the data layer's API-key read cache together. The writes
    /// whose app wrapper used to do it are plain data-layer forwards, which is why this is a trait
    /// method and they are not.
    fn invalidate_auth_context_cache(&self);

    /// A user's groups, through the host's 30-second read-through cache.
    ///
    /// A plain data-layer read returns the same rows; dropping this would
    /// quietly add a query to every admin user read.
    fn list_user_groups_for_user<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredUserGroup>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Default-group orchestration
    // ---------------------------------------------------------------------

    /// The group a self-registered user joins: the configured group when it exists, else the
    /// builtin one, else none. A dangling config key is an error here rather than an empty
    /// answer, and that decision plus the key itself stay in the app.
    fn effective_default_user_group_id<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a;

    /// Apply the default-group policy to a requested set of groups for `role`.
    fn include_default_user_group_ids_for_role<'a>(
        &'a self,
        group_ids: &'a [String],
        role: &'a str,
    ) -> impl Future<Output = Result<Vec<String>, ContractError>> + Send + 'a;

    /// Point the configured default group at `group_id`, or clear it when `None`.
    ///
    /// The crate asks for the intent, not for the key: the config key, its
    /// description and the write-through cache update all stay in the app.
    fn set_default_user_group_id<'a>(
        &'a self,
        group_id: Option<&'a str>,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a;

    /// Add every non-admin export user that has no other group to `group_id`.
    fn add_all_users_to_group<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 4. Sessions
    // ---------------------------------------------------------------------

    /// A user's sessions, narrowed to what the admin list renders.
    fn list_admin_user_sessions<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Vec<AdminUserSessionView>, ContractError>> + Send + 'a;

    /// Whether this session exists and belongs to this user.
    fn has_user_session<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    fn revoke_user_session<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
        revoked_at: DateTime<Utc>,
        reason: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    fn revoke_all_user_sessions<'a>(
        &'a self,
        user_id: &'a str,
        revoked_at: DateTime<Utc>,
        reason: &'a str,
    ) -> impl Future<Output = Result<u64, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 5. Wallets
    // ---------------------------------------------------------------------

    fn find_wallet<'a>(
        &'a self,
        lookup: WalletLookupKey<'a>,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a;

    /// Provision a wallet if the user has none.
    fn initialize_auth_user_wallet<'a>(
        &'a self,
        user_id: &'a str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a;

    /// As above, but also reports whether this call is the one that created the
    /// wallet — `create_user` needs that to know what to roll back.
    fn initialize_auth_user_wallet_with_outcome<'a>(
        &'a self,
        user_id: &'a str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> impl Future<Output = Result<Option<InitializeAuthWalletOutcome>, ContractError>> + Send + 'a;

    fn update_auth_user_wallet_limit_mode<'a>(
        &'a self,
        user_id: &'a str,
        limit_mode: &'a str,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a;

    /// Adjust one wallet's balance and record the transaction.
    #[allow(clippy::too_many_arguments)]
    fn admin_adjust_wallet_balance<'a>(
        &'a self,
        wallet_id: &'a str,
        amount_usd: f64,
        balance_type: &'a str,
        operator_id: Option<&'a str>,
        description: Option<&'a str>,
        clamp_deduction_to_available_balance: bool,
    ) -> impl Future<
        Output = Result<
            Option<(StoredWalletSnapshot, Option<AdminWalletTransactionRecord>)>,
            ContractError,
        >,
    > + Send
           + 'a;

    /// Credit one payment order, reporting through
    /// [`AdminCreditPaymentOrderOutcome`].
    #[allow(clippy::too_many_arguments)]
    fn admin_credit_payment_order<'a>(
        &'a self,
        order_id: &'a str,
        gateway_order_id: Option<&'a str>,
        pay_amount: Option<f64>,
        pay_currency: Option<&'a str>,
        exchange_rate: Option<f64>,
        gateway_response_patch: Option<serde_json::Value>,
        operator_id: Option<&'a str>,
    ) -> impl Future<Output = Result<AdminCreditPaymentOrderOutcome, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 6. API keys
    // ---------------------------------------------------------------------

    /// Create a user API key, returning the stored export record.
    fn create_user_api_key<'a>(
        &'a self,
        record: CreateUserApiKeyRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 7. System config (read-only)
    // ---------------------------------------------------------------------

    // ---------------------------------------------------------------------
    // 8. Secrets
    // ---------------------------------------------------------------------

    /// The host's encryption-key ring. One method rather than "open this key" / "seal this
    /// key": the crate already depends on `aether_system_config::{open,seal}_auth_api_key_secret`,
    /// which take a `&dyn SecretKeyRing`.
    fn secret_key_ring(&self) -> &dyn SecretKeyRing;

    /// Decrypt one API key's plaintext, migrating the envelope if needed.
    ///
    /// A write, not a read: the migration re-seals under the current key and
    /// compare-and-swaps the row, which needs the secret store.
    fn decrypt_or_migrate_auth_api_key_secret<'a>(
        &'a self,
        record: &'a StoredAuthApiKeyExportRecord,
    ) -> impl Future<Output = Result<String, ContractError>> + Send + 'a;
}
