//! `impl AuthHost for AppState`: the single place that says "this process is the
//! auth host".
//!
//! Every method delegates to an inherent `AppState` method — or to a leaf-crate
//! function that takes `self` as one of its ports — and narrows the error to the
//! cross-crate contract exactly once, with `GatewayError::into_contract_error`,
//! which preserves `Client { status }`. Reach for `AppState::x(self, …)` rather
//! than `self.x(…)` on purpose: the fully-qualified form keeps each delegation one
//! readable line and stops a future inherent method from being mistaken for the
//! trait's.
//!
//! Two methods are not forwards at all:
//!
//! * `decrypt_or_migrate_ldap_bind_password` calls the `aether-system-config`
//!   function whose bounds (`SystemConfigSource + SecretKeyRing +
//!   LdapBindPasswordStore`) `AppState` already satisfies; it needs no adapter
//!   because it already returns `ContractError`.
//! * `mock_ldap_connection_test` is the answer to a `cfg(test)` fact about the
//!   process — whether an in-process `mockldap://` endpoint exists — which is
//!   invisible across the crate boundary, so it lives here.

use std::future::Future;

use aether_admin_auth::AuthHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig;
use aether_data_contracts::repository::system::AdminSecurityBlacklistEntry;
use aether_data_contracts::repository::wallet::{
    InitializeAuthWalletOutcome, StoredWalletSnapshot, WalletLookupKey,
};

use crate::{AppState, GatewayError};

impl AuthHost for AppState {
    // --- wallet mutations with test seams --------------------------------

    fn delete_wallet_if_unreferenced<'a>(
        &'a self,
        wallet_id: &'a str,
        owner: WalletLookupKey<'a>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::delete_wallet_if_unreferenced(self, wallet_id, owner)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn initialize_auth_api_key_wallet_with_outcome<'a>(
        &'a self,
        api_key_id: &'a str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> impl Future<Output = Result<Option<InitializeAuthWalletOutcome>, ContractError>> + Send + 'a
    {
        async move {
            AppState::initialize_auth_api_key_wallet_with_outcome(
                self,
                api_key_id,
                initial_gift_usd,
                unlimited,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_auth_api_key_wallet_limit_mode<'a>(
        &'a self,
        api_key_id: &'a str,
        limit_mode: &'a str,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a {
        async move {
            AppState::update_auth_api_key_wallet_limit_mode(self, api_key_id, limit_mode)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- secrets that need a store --------------------------------------

    fn decrypt_or_migrate_ldap_bind_password<'a>(
        &'a self,
        config: &'a StoredLdapModuleConfig,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a {
        async move { aether_system_config::decrypt_or_migrate_ldap_bind_password(self, config).await }
    }

    // --- the LDAP probe's test stub -------------------------------------

    fn mock_ldap_connection_test(
        &self,
        server_url: &str,
        bind_password: &str,
    ) -> Option<(bool, String)> {
        // Unit and integration fixtures stand the endpoint up in-process, so the
        // probe must not dial. Kept here rather than in the crate because
        // `cfg(test)` does not cross a crate boundary.
        #[cfg(test)]
        if server_url.starts_with("mockldap://") {
            let succeeded = bind_password == "secret123";
            return Some((
                succeeded,
                if succeeded {
                    "连接成功".to_string()
                } else {
                    aether_admin_auth::ADMIN_LDAP_TEST_FAILURE_MESSAGE.to_string()
                },
            ));
        }
        let _ = (server_url, bind_password);
        None
    }

    // --- security blacklist / whitelist ---------------------------------
    //
    // Forwarded rather than reimplemented: these read and write
    // `RuntimeState` *and* the two `ValueCache`s whose keys the front-door
    // middleware reads, so both halves stay in `state/runtime/security.rs`.

    fn add_admin_security_blacklist<'a>(
        &'a self,
        ip_address: &'a str,
        reason: &'a str,
        ttl_seconds: Option<u64>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::add_admin_security_blacklist(self, ip_address, reason, ttl_seconds)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn remove_admin_security_blacklist<'a>(
        &'a self,
        ip_address: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::remove_admin_security_blacklist(self, ip_address)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_security_blacklist_stats<'a>(
        &'a self,
    ) -> impl Future<Output = Result<(bool, usize, Option<String>), ContractError>> + Send + 'a
    {
        async move {
            AppState::admin_security_blacklist_stats(self)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_security_blacklist<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<AdminSecurityBlacklistEntry>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_admin_security_blacklist(self)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn add_admin_security_whitelist<'a>(
        &'a self,
        ip_address: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::add_admin_security_whitelist(self, ip_address)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn remove_admin_security_whitelist<'a>(
        &'a self,
        ip_address: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::remove_admin_security_whitelist(self, ip_address)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_security_whitelist<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<String>, ContractError>> + Send + 'a {
        async move {
            AppState::list_admin_security_whitelist(self)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- logging ---------------------------------------------------------

    fn redact_error_debug(&self, error: &dyn std::fmt::Debug) -> String {
        // `redact_error_str` is the redactor without the re-formatting step, which
        // is what the app used to call: it was handed the error *value*, not the
        // rendered text. Formatting here and redacting there reproduces that byte
        // for byte — passing the rendered `String` to `redact_error_debug` instead
        // would quote it a second time.
        crate::error::redact_error_str(&format!("{error:?}"))
    }
}
