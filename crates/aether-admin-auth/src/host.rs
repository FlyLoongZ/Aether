//! The capabilities this family needs from the process it runs in.
//!
//! The only implementor is the gateway's `AppState`, inside the binary. The rule: anything
//! reachable through [`AdminHostCore`](aether_admin_api::AdminHostCore) — whose data-layer
//! forwards are the plain reads and writes this family used to spell `state.data()` — or
//! `runtime` does not belong here. What remains are things the host must answer itself:
//! wallet mutations with `cfg(test)` behaviour, invisible across a crate boundary; the LDAP
//! bind-password migration, which compare-and-swaps a row and so needs a store as well as a
//! key ring; the LDAP probe's test stub; and the security blacklist/whitelist mutations, whose
//! `RuntimeState` keys (`ip:blacklist:*`, `ip:whitelist`) the app's front-door
//! middleware also reads, so writer and reader stay together. [`UsersHost`] is the
//! supertrait because this family is the standalone half of the user API-key surface.

use std::future::Future;

use aether_domain_users::UsersHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig;
use aether_data_contracts::repository::system::AdminSecurityBlacklistEntry;
use aether_data_contracts::repository::wallet::{
    InitializeAuthWalletOutcome, StoredWalletSnapshot, WalletLookupKey,
};

/// What an `auth` handler may ask of the process it runs in.
///
/// Errors are [`ContractError`]; the app converts once at its `impl`, which preserves the
/// variant, so a `Client { status }` never comes back as a 500.
pub trait AuthHost: UsersHost {
    // ---------------------------------------------------------------------
    // 1. Wallet mutations with test seams
    // ---------------------------------------------------------------------

    /// Delete a wallet only if it is still exactly the untouched one that `owner` names;
    /// `false` when it is gone, funded or re-owned. The create path rolls back through
    /// this, so refusing to delete a funded wallet has to be the host's rule, next to its
    /// in-memory test store.
    fn delete_wallet_if_unreferenced<'a>(
        &'a self,
        wallet_id: &'a str,
        owner: WalletLookupKey<'a>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Provision the wallet of a standalone API key, reporting whether this call created
    /// it. Both halves of the key lifecycle use it: creation needs `created`, the limit-mode
    /// update discards it.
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

    /// Decrypt the stored LDAP bind password, re-sealing it if it was written under the
    /// previous root key. A write, not a read: it compare-and-swaps the module config row,
    /// so `LdapBindPasswordStore` is needed as well as the key ring.
    fn decrypt_or_migrate_ldap_bind_password<'a>(
        &'a self,
        config: &'a StoredLdapModuleConfig,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. The LDAP probe's test stub
    // ---------------------------------------------------------------------

    /// The `(success, message)` a test build answers for an in-process `mockldap://`
    /// endpoint, or `None` when this host has no stub for it. Always `None` in production:
    /// a `testkit` feature was the alternative, but the probe would still have to ask the
    /// host.
    fn mock_ldap_connection_test(
        &self,
        server_url: &str,
        bind_password: &str,
    ) -> Option<(bool, String)>;

    // ---------------------------------------------------------------------
    // 4. Security blacklist / whitelist: `ip:blacklist:*` and `ip:whitelist` are also
    // read by the app's front-door middleware, so the operation, not the key, crosses.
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
}
