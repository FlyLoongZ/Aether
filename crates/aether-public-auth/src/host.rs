//! The capabilities this family needs from the process it runs in.
//!
//! `H` is a generic on purpose: the only implementor is the gateway's
//! `AppState`, in an impl that lives in the app. Anything reachable through
//! [`AdminDataAccess`], `AdminHostCore::runtime` or `UsersHost` stays off this
//! trait, and handlers take `&H` rather than `AdminAppState<'_, H>`, whose `Deref`
//! would buy nothing here.
//!
//! What remains is what those cannot express: `cfg(test)` behaviour, invisible
//! across a crate boundary; host-local caches; process facts such as the HTTP
//! client and the Turnstile overrides; `jwt_secret`, one secret for the
//! rate-limit, email-key and token HMACs; and `redact_error_debug`.

use std::future::Future;
use std::time::Duration;

use aether_admin_api::AdminDataAccess;
use aether_domain_users::UsersHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
use aether_data_contracts::repository::wallet::StoredWalletSnapshot;
use aether_system_config::{
    LdapBindPasswordStore, SecretKeyRing, SecretOpener, SystemConfigSource,
};
use chrono::{DateTime, Utc};

use crate::auth_ldap::AuthLdapAuthenticatedUser;

/// What a public auth handler may ask of the process it runs in.
/// [`UsersHost`] is a supertrait, so `H: PublicAuthHost` also yields `runtime()`, the user
/// and session vocabulary and the system-config reads; [`AdminDataAccess`] adds the
/// `state.data()` lane the public routes are written in. Both are deliberately outside
/// [`AdminHostCore`](aether_admin_api::AdminHostCore), which names the admin routes'
/// data-layer operations one method at a time. Errors are [`ContractError`], converted
/// once at the app's impl.
pub trait PublicAuthHost:
    UsersHost
    + AdminDataAccess
    + SystemConfigSource
    + SecretKeyRing
    + SecretOpener
    + LdapBindPasswordStore
{
    // ---------------------------------------------------------------------
    // 1. Sessions and users with `cfg(test)` behaviour
    // ---------------------------------------------------------------------

    /// One session row, from the host's in-memory store in test builds.
    ///
    /// Not `data().find_user_session(..)`: a test build seeds `auth_session_store`
    /// and expects `/me`, `/refresh` and both logout paths to find the row there.
    fn find_user_session<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserSessionRecord>, ContractError>> + Send + 'a;

    /// Stamp `last_seen_at` on a session, at most once per touch interval.
    fn touch_user_session<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
        touched_at: DateTime<Utc>,
        ip_address: Option<&'a str>,
        user_agent: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Compare-and-swap the refresh-token hash, `false` when the row moved on.
    ///
    /// The eight arguments are the app's: the expected hash is what makes the
    /// rotation safe against two concurrent refreshes.
    #[allow(clippy::too_many_arguments)]
    fn rotate_user_session_refresh_token<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
        expected_refresh_token_hash: &'a str,
        next_refresh_token_hash: &'a str,
        rotated_at: DateTime<Utc>,
        expires_at: DateTime<Utc>,
        ip_address: Option<&'a str>,
        user_agent: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Insert a session, revoking this device's previous one.
    /// The "one live session per device" rule (`replaced_by_new_login`) is the app's
    /// test-build store's, and the production insert must agree, so both stay on the
    /// host.
    fn create_user_session<'a>(
        &'a self,
        session: StoredUserSessionRecord,
    ) -> impl Future<Output = Result<Option<StoredUserSessionRecord>, ContractError>> + Send + 'a;

    /// Insert a session only if the user's stored password hash still matches.
    ///
    /// Closes the window between "we verified this password" and "we created the
    /// session": a password reset in between must not mint a session.
    fn create_user_session_if_password_matches<'a>(
        &'a self,
        session: StoredUserSessionRecord,
        expected_password_hash: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserSessionRecord>, ContractError>> + Send + 'a;

    /// Record a successful login time.
    fn touch_auth_user_last_login<'a>(
        &'a self,
        user_id: &'a str,
        logged_in_at: DateTime<Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Find or provision the local account an LDAP bind authenticated.
    ///
    /// The created account carries the directory identity and the wallet the
    /// initial gift goes into, which is why this is not a `data()` call.
    #[allow(clippy::too_many_arguments)]
    fn get_or_create_ldap_auth_user<'a>(
        &'a self,
        email: String,
        username: String,
        ldap_dn: Option<String>,
        ldap_username: Option<String>,
        logged_in_at: DateTime<Utc>,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    /// Prove a registration with its password hash, telling the caller whether this
    /// call created the wallet.
    /// The `Option<(user, wallet, created)>` shape lets the registration path roll back
    /// a half-provisioned account.
    fn register_local_auth_user_with_wallet_outcome<'a>(
        &'a self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        password_hash: String,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> impl Future<
        Output = Result<Option<(StoredUserAuthRecord, StoredWalletSnapshot, bool)>, ContractError>,
    > + Send
           + 'a;

    // ---------------------------------------------------------------------
    // 2. Host-local caches
    // ---------------------------------------------------------------------

    /// A user's feature settings, through the host's read-through cache.
    ///
    /// `data().read_user_feature_settings(..)` returns the same value without
    /// the cache; `/api/auth/me` calls this on every render.
    fn read_user_feature_settings<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a;

    /// A wallet snapshot for the auth surfaces, through the cached loader.
    /// Adds the `auth_wallet_snapshot_cache` read-through and the
    /// `auth_snapshot_load_gate` permit taken before a miss may query; a zero
    /// `auth_capacity_cache_ttl` bypasses the cache.
    fn read_wallet_snapshot_for_auth<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        api_key_is_standalone: bool,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Process facts
    // ---------------------------------------------------------------------

    /// The HTTP client the Turnstile siteverify POST borrows.
    ///
    /// A field on the process: the pool's timeouts and proxy configuration are the
    /// gateway's, so the family must not build one of its own.
    fn http_client(&self) -> &reqwest::Client;

    /// The siteverify URL a test build points at a local endpoint, else `None`.
    ///
    /// `None` in production, always. It exists because the Turnstile tests stand
    /// an in-process endpoint up and cannot reach Cloudflare.
    fn turnstile_siteverify_url_override(&self) -> Option<&str>;

    /// The siteverify timeout a test build overrides, else `None`. Same reason.
    fn turnstile_siteverify_timeout_override(&self) -> Option<Duration>;

    /// The `(success, ...)` an in-process `mockldap://` endpoint answers, or
    /// `None` when this host has no stub for it. `None` in production, always.
    ///
    /// The LDAP login path cannot dial a directory in CI.
    fn mock_ldap_auth_user(
        &self,
        server_url: &str,
        identifier: &str,
        password: &str,
    ) -> Option<AuthLdapAuthenticatedUser>;

    /// Record one outbound auth email in the process's test sink.
    ///
    /// `true` means "recorded, do not open an SMTP connection". A behaviour
    /// switch, not a log: the verification-code tests must not dial.
    fn record_auth_email_delivery(&self, payload: serde_json::Value) -> bool;

    // ---------------------------------------------------------------------
    // 4. Secrets
    // ---------------------------------------------------------------------

    /// The local-auth signing secret, or why the process has none.
    ///
    /// One method for three keyed-HMAC users (rate-limit digests, email storage
    /// keys, tokens): they all key off the same secret.
    fn jwt_secret(&self) -> Result<String, String>;

    // ---------------------------------------------------------------------
    // 5. Logging
    // ---------------------------------------------------------------------
}
