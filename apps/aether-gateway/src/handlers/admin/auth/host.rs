//! `impl AuthHost for AppState`: the single place that says this process is the auth host.
//!
//! Each method delegates to an inherent `AppState` method, or to a leaf-crate function
//! that takes `self` as one of its ports, and narrows the error with
//! `GatewayError::into_contract_error`, which preserves `Client { status }`. The
//! fully-qualified form stops a future inherent method from being mistaken for the trait's.

use std::future::Future;

use aether_admin_auth::AuthHost;
use aether_contracts::ContractError;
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
}
