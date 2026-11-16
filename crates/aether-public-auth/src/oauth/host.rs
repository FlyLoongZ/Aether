//! The host an `oauth` route runs in.
//!
//! The `aether_oauth::gateway` port traits composed here are declared in
//! `aether-oauth` and all implemented for `AppState`, so this file is a composition:
//! one bound on fifty signatures reads better than ten, and a sealed composition
//! cannot drift from its parts. `Clone` is on the list because the executor owns its
//! host.
//!
//! Three method names exist on two supertraits at once:
//! `initialize_auth_user_wallet_with_outcome`,
//! `rollback_provisional_auth_user_with_wallet` and
//! `read_system_config_json_value`. A direct call needs UFCS.

use aether_oauth::gateway::{
    ExecutionRuntimeHost, IdentityOAuthHost, IdentityOAuthProviderSource,
    IdentityOAuthUserRepository, IdentityOAuthWalletProvisioner, OAuthProxyResolver, OAuthStateKv,
    OAuthStateSecretSealer, SystemConfigJsonSource,
};

use crate::host::PublicAuthHost;

/// What an `oauth` route may ask of the process it runs in. [`PublicAuthHost`] is
/// a supertrait, so `H: PublicOAuthHost` also gives the user and session
/// vocabulary, the system-config reads and the bearer guard. Handlers take `&H`,
/// not `AdminAppState<'_, H>`.
pub trait PublicOAuthHost:
    PublicAuthHost
    + IdentityOAuthProviderSource
    + IdentityOAuthUserRepository
    + IdentityOAuthWalletProvisioner
    + SystemConfigJsonSource
    + OAuthStateKv
    + OAuthStateSecretSealer
    + OAuthProxyResolver
    + ExecutionRuntimeHost
    + Clone
{
}

impl<T> PublicOAuthHost for T where
    T: PublicAuthHost
        + IdentityOAuthProviderSource
        + IdentityOAuthUserRepository
        + IdentityOAuthWalletProvisioner
        + SystemConfigJsonSource
        + OAuthStateKv
        + OAuthStateSecretSealer
        + OAuthProxyResolver
        + ExecutionRuntimeHost
        + Clone
{
}

/// The four identity capabilities the account flows take, bundled.
///
/// The crate cannot name `AppState`, so it reads the same four `&dyn` fields off
/// whatever host it was handed.
pub(super) fn identity_oauth_host<H>(host: &H) -> IdentityOAuthHost<'_>
where
    H: PublicOAuthHost,
{
    IdentityOAuthHost {
        providers: host,
        users: host,
        wallets: host,
        system_config: host,
    }
}
