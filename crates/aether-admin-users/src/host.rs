//! What the user-management handler family needs from the process it runs in.
//!
//! # The rule, applied
//!
//! "Anything a handler can reach through [`AdminHostCore::data`] or
//! [`AdminHostCore::runtime`] does not go on this trait." The family called 62
//! distinct `state.*` methods, plus five `state.app().<billing>` ones. The rule
//! sends 24 of the 62 — and all five of the billing calls — to `state.data()`.
//! Every one of them was app-side body of the exact shape
//!
//! ```ignore
//! self.data.<same_name>(..).await.map_err(|err| GatewayError::Internal(err.to_string()))
//! ```
//!
//! and is now `state.data().<same_name>(..)`. Two more
//! (`upsert_system_config_json_value` and `delete_system_config_value`) merge
//! into [`UsersHost::set_default_user_group_id`], and four
//! (`prepare`/`get`/`record`_admin_user_wallet_balance_batch_*,
//! `adjust_admin_user_wallet_balance_batch_user`) were already on
//! [`AdminHostCore`]. Those are listed in the crate docs rather than here,
//! because a trait method that forwards to `data()` is a method every host has
//! to answer for nothing.
//!
//! # What is left, and why
//!
//! 37 methods: 33 of the 62, plus four this family needs but never spelled
//! `state.<x>()` (`invalidate_auth_context_cache`, `secret_key_ring`,
//! `decrypt_or_migrate_auth_api_key_secret`, `attach_admin_audit_response`). They
//! fall into six groups:
//!
//! 1. **Reads the host answers with `cfg(test)` behaviour.** `AppState` keeps
//!    in-memory user / wallet / session / API-key stores for its own test builds
//!    and short-circuits 20 operations to them: `find_user_auth_by_id` returns
//!    the seeded record, `has_auth_user_write_capability` is `true` for a fresh
//!    `AppState::new()`, `find_wallet` reads `auth_wallet_store`,
//!    `admin_adjust_wallet_balance` mutates it. Routing any of those through
//!    `data()` would point them at an empty data layer and flip the outcome of
//!    the app's own `users` test suite (3,690 lines across
//!    `src/tests/control/admin/users.rs`, `users_batch.rs` and
//!    `src/control/tests/admin_users.rs`). This is the same boundary
//!    `ObservabilityHost` drew, for the same reason: `cfg(test)` is invisible
//!    across a crate boundary, so the behaviour has to be the host's.
//! 2. **Host-local caches.** `invalidate_auth_context_cache` drops four caches
//!    that live on `AppState` (`auth_context_cache`, `auth_snapshot_cache`, the
//!    data layer's API-key read cache, and the user-groups-for-user cache).
//!    `list_user_groups_for_user` reads one of them through a 30-second
//!    read-through cache. Neither is expressible as `data()`.
//! 3. **Multi-step orchestration the host already owns.**
//!    `effective_default_user_group_id` joins a cached system-config read with a
//!    group existence check and turns a dangling key into a `500`;
//!    `include_default_user_group_ids_for_role` is the role-to-group policy built
//!    on top of it; `add_all_users_to_group` is a read-modify-write loop over the
//!    export-user reader; `set_default_user_group_id` writes the config key
//!    through the write-through cache. The config key itself stays in the app —
//!    the crate asks for "make this the default group", not for
//!    `"default_user_group_id"`.
//! 4. **Secrets.** `secret_key_ring` is what `open_auth_api_key_secret` and
//!    `seal_auth_api_key_secret` take (both are leaf functions in
//!    `aether-system-config`, so exposing the ring keeps the envelope policy in
//!    one crate). `decrypt_or_migrate_auth_api_key_secret` is a write: it
//!    re-seals under the current key and compare-and-swaps the row, so it needs
//!    the secret *store*, not just the ring.
//! 5. **Audit attach.** `attach_admin_audit_response` inserts the app's own
//!    `AdminAuditEvent` into the response extensions and the middleware drains it
//!    later. The type never leaves the binary.
//! 6. **Wallet mutations with test seams.** `admin_credit_payment_order` and the
//!    wallet-batch trio check `auth_wallet_batch_store_for_tests` and
//!    `auth_wallet_batch_failure_record_error_for_tests` before touching the data
//!    layer. The batch trio is already on [`AdminHostCore`]; only
//!    `admin_credit_payment_order` is new here.
//!
//! # Two shapes that had to change
//!
//! The crate cannot name two app-local types, so two methods return a crate-side
//! shape instead of the app's:
//!
//! * `list_user_sessions` used to hand back `Vec<GatewayUserSessionView>`, a
//!    16-field app struct of which the handler reads 8. It now hands back
//!    [`AdminUserSessionView`]; `has_user_session` replaces `find_user_session`
//!    for the one caller that only asked `.is_none()`.
//! * `admin_credit_payment_order` used to return the app-local
//!    `AdminWalletMutationOutcome`. It now returns
//!    [`AdminCreditPaymentOrderOutcome`], which the app maps variant-for-variant
//!    at its `impl`.
//!
//! # Cost
//!
//! 37 methods: 0 testkit-only seams, because every `cfg(test)` behaviour stays on
//! the app side of the boundary. Each method is one more thing a host — including
//! a crate-side test host — must answer.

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
use aether_system_config::ports::SecretKeyRing;
use axum::body::Body;
use axum::response::Response;
use chrono::{DateTime, Utc};
use std::collections::BTreeMap;

/// A data-layer failure, in the contract's vocabulary.
///
/// Re-exported from `aether-admin-observability` rather than restated: two
/// copies of "a data error is a 500 with the same text" is two opinions waiting
/// to disagree. Every `state.data().<x>()` call in this family maps through it,
/// which reproduces the `ContractError::Internal(err.to_string())` the app used
/// to write at each of those call sites.
pub use aether_admin_observability::host::data_layer_error;

/// One admin-visible session row.
///
/// The app's `GatewayUserSessionView` carries 16 fields because the session
/// *runtime* needs them; the admin list renders eight. Handing the crate the
/// view would mean moving a runtime type below the gateway for a payload nobody
/// reads.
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
/// Mirrors the app's `AdminWalletMutationOutcome` for the one operation this
/// family uses. The mapping is done once, in the app's `impl`, because the four
/// variants drive four different HTTP answers (`503`, `404`, `409`, `503`) and
/// that classification belongs to the side that owns the wallet subsystem.
#[derive(Debug, Clone, PartialEq)]
pub enum AdminCreditPaymentOrderOutcome {
    Applied(AdminWalletPaymentOrderRecord, bool),
    NotFound,
    Invalid(String),
    Unavailable,
}

/// What a user-management handler may ask of the process it runs in.
///
/// [`AdminHostCore`] is a supertrait, so `H: UsersHost` also gives the family
/// `state.data()` and the four wallet-batch operations without restating them.
///
/// Errors are [`ContractError`]. The app converts once, at its `impl`, with
/// `GatewayError::into_contract_error` — the variant is preserved, so a
/// `Client { status }` the app produced never comes back as a 500.
pub trait UsersHost: AdminHostCore {
    // ---------------------------------------------------------------------
    // 1. Reads and writes the host answers with `cfg(test)` behaviour
    // ---------------------------------------------------------------------

    /// Whether user rows are writable in this process.
    ///
    /// Not `data().has_user_reader()`: in test builds a seeded `AppState`
    /// answers `true` before any data backends exist, and `create_user` /
    /// `update_user` / the group writers all gate on this.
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

    /// Summaries for a set of ids, filled from the user reader first and the auth
    /// store second.
    ///
    /// Not two `data()` calls: the second pass exists because a test build's
    /// users live in the auth store, and because a production user may exist in
    /// only one of the two.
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
    /// One method rather than two deletes because the ordering is the point —
    /// wallets reference the user with `SET NULL`, and the app's version refuses
    /// to delete a wallet that a concurrent call already funded.
    fn rollback_provisional_auth_user_with_wallet<'a>(
        &'a self,
        user_id: &'a str,
        wallet_id: Option<&'a str>,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. Host-local caches
    // ---------------------------------------------------------------------

    /// Drop every auth-derived cache after a mutation.
    ///
    /// The app's version clears `auth_context_cache`, `auth_snapshot_cache` and
    /// the data layer's API-key read cache together. The crate calls this after
    /// the writes whose app wrapper used to do it
    /// (`create/update/delete_user_group`, `replace_user_group_members`,
    /// `replace_user_groups_for_user`, `delete_user_api_key`,
    /// `update_user_api_key_basic`, `set_user_api_key_locked`,
    /// `update_user_feature_settings`, an applied
    /// `revoke_user_plan_entitlement`), which is why those nine are
    /// `data()` calls and this is a trait method.
    fn invalidate_auth_context_cache(&self);

    /// A user's groups, through the host's 30-second read-through cache.
    ///
    /// `data().list_user_groups_for_user(..)` returns the same rows; this stays
    /// on the trait because the cache is a load decision the app made, and
    /// dropping it here would quietly add a query to every admin user read.
    fn list_user_groups_for_user<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredUserGroup>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Default-group orchestration
    // ---------------------------------------------------------------------

    /// The group a self-registered user joins: the configured group when it
    /// exists, else the builtin one, else none.
    ///
    /// A dangling config key is an error here, not an empty answer — that
    /// decision, and the config key it reads, stay in the app.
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

    /// One system-config value, through the host's cache windows.
    ///
    /// Read-only on purpose: the family reads `password_policy_level` and
    /// `default_user_initial_gift_usd`, and its one *write* is
    /// [`UsersHost::set_default_user_group_id`], which keeps the key local.
    fn read_system_config_json_value<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 8. Secrets
    // ---------------------------------------------------------------------

    /// The host's encryption-key ring.
    ///
    /// One method rather than "open this key" / "seal this key": the crate
    /// already depends on `aether_system_config::{open,seal}_auth_api_key_secret`,
    /// which take a `&dyn SecretKeyRing`, so exposing the ring keeps the envelope
    /// policy in the crate that owns it.
    fn secret_key_ring(&self) -> &dyn SecretKeyRing;

    /// Decrypt one API key's plaintext, migrating the envelope if needed.
    ///
    /// A write, not a read: the migration re-seals under the current key and
    /// compare-and-swaps the row, which needs the secret store.
    fn decrypt_or_migrate_auth_api_key_secret<'a>(
        &'a self,
        record: &'a StoredAuthApiKeyExportRecord,
    ) -> impl Future<Output = Result<String, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 9. Audit
    // ---------------------------------------------------------------------

    /// Tag `response` with an admin audit event the middleware drains later.
    ///
    /// The event type is the app's, so this cannot be a value the crate builds.
    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body>;
}
