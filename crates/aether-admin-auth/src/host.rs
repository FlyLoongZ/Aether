//! The capabilities this family needs from the process it runs in.
//!
//! `H` is deliberately a generic: the only implementor is the gateway's
//! `AppState`, and that impl lives in
//! `apps/aether-gateway/src/handlers/admin/auth/host.rs` because only the binary
//! knows what a process is.
//!
//! # The rule, applied
//!
//! "Anything a handler can reach through `AdminHostCore::data` or
//! `AdminHostCore::runtime` does not go on this trait." This family called 36
//! distinct `state.*` methods (60 call sites) plus five raw-host reaches
//! (`state.app()`, `state.as_ref()`). The rule sends 20 of them to
//! `AdminHostCore::data`, because every one of those had an app-side body of
//! exactly one shape:
//!
//! ```ignore
//! self.data.<same_name>(..).await.map_err(|err| GatewayError::Internal(err.to_string()))
//! ```
//!
//! Those are listed in the crate docs rather than here: a trait method that
//! forwards to `data()` is a method every host has to answer for nothing.
//!
//! # What is left, and why
//!
//! Thirteen methods, in five groups:
//!
//! 1. **Wallet mutations the host answers with `cfg(test)` behaviour.**
//!    `AppState` keeps an in-memory `auth_wallet_store` for its own test builds
//!    and short-circuits `delete_wallet_if_unreferenced`,
//!    `initialize_auth_api_key_wallet_with_outcome` and
//!    `update_auth_api_key_wallet_limit_mode` to it. Routing those through
//!    `data()` would point them at an empty data layer and flip the outcome of
//!    the app's standalone-API-key tests; `cfg(test)` is invisible across a crate
//!    boundary, so the behaviour has to be the host's. (The same reason
//!    `UsersHost` keeps its own copy of `find_wallet`.)
//! 2. **Secrets that need a store, not just a ring.**
//!    `decrypt_or_migrate_ldap_bind_password` re-seals a legacy envelope under
//!    the current key and compare-and-swaps the row, so it needs
//!    `SystemConfigSource + SecretKeyRing + LdapBindPasswordStore` — three ports
//!    the app already implements on `AppState`. Everything else secret-shaped in
//!    this family (`seal_auth_api_key_secret`,
//!    `seal_identity_oauth_provider_client_secret`,
//!    `encrypt_ldap_bind_password`, `identity_oauth_provider_secret_binding_matches`,
//!    the LDAP validators) is a leaf function in `aether-system-config` that takes
//!    a `&dyn SecretKeyRing`, so those call `state.secret_key_ring()` and the
//!    trait never learns their names.
//! 3. **The LDAP connect probe's test stub.**
//!    `admin_ldap_test_connection` answers an in-process `mockldap://` endpoint
//!    without opening a socket, and only in test builds. The probe itself moved
//!    here; the stub is a `cfg(test)` fact about the process, so it is the one
//!    method — [`AuthHost::mock_ldap_connection_test`] — and returns `None` in
//!    production.
//! 4. **The security blacklist / whitelist mutations.**
//!    Seven methods, and the reason is not the data layer: they read and write
//!    `RuntimeState` *and* the two `ValueCache`s on `AppState`, whose keys
//!    (`ip:blacklist:*`, `ip:whitelist`) are shared with the middleware that
//!    rejects a request before routing. Splitting the writer into this crate while
//!    the reader stays in `state/runtime/security.rs` would put one key format in
//!    two crates, so the pair stays together and this family asks for the
//!    operation.
//! 5. **The log redactor.** `redact_error_debug` is the app's credential scrubber
//!    for error text; two `tracing::error!` sites in the standalone-API-key
//!    compensation path log through it. Logging the raw debug instead would put
//!    un-scrubbed connection strings in the log, so it is a host capability here
//!    exactly as it is on `AdminSystemHost` and `ProviderHost`.
//!
//! # Why the supertrait is `UsersHost`
//!
//! Not for symmetry: this family *is* the standalone half of the user API-key
//! surface. It renders key displays with
//! `aether_admin_users::masked_user_api_key_display`, opens a key with
//! `UsersHost::decrypt_or_migrate_auth_api_key_secret`, gates creation on
//! `UsersHost::has_auth_wallet_write_capability`, looks wallets up with
//! `UsersHost::find_wallet`, drops the caches with
//! `UsersHost::invalidate_auth_context_cache` after every key write, and tags
//! responses with `UsersHost::attach_admin_audit_response`. Seven reused
//! capabilities; restating any of them here would be a second answer to a
//! question the user family already owns.
//!
//! # Cost
//!
//! Thirteen methods on top of `UsersHost`'s 37. The only implementor is the
//! gateway's `AppState`, which already answers all 37.

use std::future::Future;

use aether_admin_users::UsersHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig;
use aether_data_contracts::repository::system::AdminSecurityBlacklistEntry;
use aether_data_contracts::repository::wallet::{
    InitializeAuthWalletOutcome, StoredWalletSnapshot, WalletLookupKey,
};

/// What an `auth` handler may ask of the process it runs in.
///
/// [`UsersHost`] is a supertrait, so `H: AuthHost` also gives this family
/// `state.data()`, the audit attach and the whole user/API-key vocabulary
/// without restating them.
///
/// Errors are [`ContractError`]. The app converts once, at its `impl`, with
/// `GatewayError::into_contract_error` — the variant is preserved, so a
/// `Client { status }` the app produced never comes back as a 500.
pub trait AuthHost: UsersHost {
    // ---------------------------------------------------------------------
    // 1. Wallet mutations with test seams
    // ---------------------------------------------------------------------

    /// Delete a wallet only if it is still exactly the untouched one that
    /// `owner` names; `false` when it is gone, funded or re-owned.
    ///
    /// The standalone-API-key create path rolls back through this, so the
    /// "refuse to delete a funded wallet" rule and the in-memory test store both
    /// have to be the host's.
    fn delete_wallet_if_unreferenced<'a>(
        &'a self,
        wallet_id: &'a str,
        owner: WalletLookupKey<'a>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Provision the wallet of a standalone API key, reporting whether this call
    /// created it.
    ///
    /// Used for both halves of the key lifecycle: creation needs `created`, and
    /// the limit-mode update discards it — one method rather than two because the
    /// host's test-build branch is the same code either way.
    fn initialize_auth_api_key_wallet_with_outcome<'a>(
        &'a self,
        api_key_id: &'a str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> impl Future<Output = Result<Option<InitializeAuthWalletOutcome>, ContractError>> + Send + 'a;

    /// Switch a standalone key's wallet between `finite` and `unlimited`.
    fn update_auth_api_key_wallet_limit_mode<'a>(
        &'a self,
        api_key_id: &'a str,
        limit_mode: &'a str,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. Secrets that need a store
    // ---------------------------------------------------------------------

    /// Decrypt the stored LDAP bind password, re-sealing it if it was written
    /// under the previous root key.
    ///
    /// A write, not a read: the migration re-seals under the current key and
    /// compare-and-swaps the module config row, which needs
    /// `LdapBindPasswordStore` in addition to the key ring.
    fn decrypt_or_migrate_ldap_bind_password<'a>(
        &'a self,
        config: &'a StoredLdapModuleConfig,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. The LDAP probe's test stub
    // ---------------------------------------------------------------------

    /// The `(success, message)` a test build answers for an in-process
    /// `mockldap://` endpoint, or `None` when this host has no stub for it.
    ///
    /// `None` in production, always. It exists because the LDAP connection probe
    /// cannot dial a real server in CI and the app's fixtures spell that endpoint
    /// as a `mockldap://` URL; the alternative would be a `testkit` feature on
    /// this crate that the probe then has to consult anyway.
    fn mock_ldap_connection_test(
        &self,
        server_url: &str,
        bind_password: &str,
    ) -> Option<(bool, String)>;

    // ---------------------------------------------------------------------
    // 4. Security blacklist / whitelist
    //
    // The keys these write (`ip:blacklist:*`, `ip:whitelist`) are read by the
    // gateway's front-door middleware, which stays in the app. Keeping both
    // halves in one file is what stops the two from disagreeing about the key
    // format, so the operation — not the key — crosses this boundary.
    // ---------------------------------------------------------------------

    /// Add `ip_address` to the blacklist for `ttl_seconds`, or permanently for
    /// `None`; `false` when the runtime store is unavailable.
    fn add_admin_security_blacklist<'a>(
        &'a self,
        ip_address: &'a str,
        reason: &'a str,
        ttl_seconds: Option<u64>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Remove one blacklist entry; `false` when it was not there.
    fn remove_admin_security_blacklist<'a>(
        &'a self,
        ip_address: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// `(available, total, error)` for the blacklist statistics view.
    fn admin_security_blacklist_stats<'a>(
        &'a self,
    ) -> impl Future<Output = Result<(bool, usize, Option<String>), ContractError>> + Send + 'a;

    /// Every blacklist entry, sorted by address.
    fn list_admin_security_blacklist<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<AdminSecurityBlacklistEntry>, ContractError>> + Send + 'a;

    fn add_admin_security_whitelist<'a>(
        &'a self,
        ip_address: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    fn remove_admin_security_whitelist<'a>(
        &'a self,
        ip_address: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    fn list_admin_security_whitelist<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<String>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 5. Logging
    // ---------------------------------------------------------------------

    /// Redact credentials from an error before it reaches a log line.
    ///
    /// The app owns the redaction rules (URL userinfo, credential prefixes, the
    /// 256-byte summary ceiling); restating them here would be a second policy.
    fn redact_error_debug(&self, error: &dyn std::fmt::Debug) -> String;
}
