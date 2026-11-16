//! The capabilities this family needs from the process it runs in.
//!
//! `H` is deliberately a generic: the only implementor is the gateway's
//! `AppState`, and that impl lives in
//! `apps/aether-gateway/src/handlers/public/support/auth/host.rs` because only
//! the binary knows what a process is.
//!
//! # The rule, applied
//!
//! "Anything a handler can reach through [`aether_admin_api::AdminHostCore::data`],
//! [`aether_admin_api::AdminHostCore::runtime`] or [`UsersHost`] does not go on this trait."
//!
//! `UsersHost` already answers eight of the calls this family makes, and they
//! are reused verbatim rather than restated here:
//!
//! * `find_user_auth_by_id` (four call sites: `/me`, `/refresh`, and both logout
//!   paths), `find_user_auth_by_identifier` (three: login, registration's email
//!   and username availability checks),
//!   `rollback_provisional_auth_user_with_wallet` (three: the two registration
//!   compensation paths and the default-group assignment),
//!   `effective_default_user_group_id` (the default group a self-registration
//!   joins), `revoke_user_session` (three), `invalidate_auth_context_cache`
//!   (after the group membership write), `read_system_config_json_value` (28
//!   sites across login, registration, verification, LDAP, Turnstile and the two
//!   settings payloads) and `secret_key_ring` (through the
//!   `aether-system-config` leaf functions listed below).
//!
//! `AdminHostCore` covers two more groups without a method of their own:
//! `data()` for the pure forwards (see "What did not become a method"), and
//! `runtime()` for the five runtime-KV calls behind the email verification
//! challenge and the usage-limit check behind the rate limiter.
//!
//! # Why five supertraits
//!
//! The secret stack in this family is not one port: the SMTP delivery config is
//! `SystemConfigSource + SecretOpener`, the Turnstile secret and the session
//! HMAC secret are `SystemConfigSource + SecretKeyRing`, and the LDAP bind
//! password is `SystemConfigSource + SecretKeyRing + LdapBindPasswordStore`.
//! Each of those is a leaf function in `aether-system-config` whose only job is
//! to decide *when* to re-seal an envelope, so the family asks the host for the
//! traits those functions take instead of re-deriving their names as methods.
//! `AppState` already implements all four (in `handlers/shared/mod.rs`), which is
//! why this costs the app nothing.
//!
//! # What is left, and why
//!
//! Seventeen methods in five groups. Every one of them is a real port — a fact
//! about this process that `data()`, `runtime()` or `UsersHost` cannot express.
//!
//! 1. **`cfg(test)` behaviour.** Eight methods. `AppState` keeps in-memory user,
//!    wallet and session stores for its own test builds and short-circuits the
//!    session and provisioning writes to them (`find_user_session`,
//!    `touch_user_session`, `rotate_user_session_refresh_token`,
//!    `create_user_session`, `create_user_session_if_password_matches`,
//!    `touch_auth_user_last_login`, `get_or_create_ldap_auth_user`,
//!    `register_local_auth_user_with_wallet_outcome`). `cfg(test)` is invisible
//!    across a crate boundary, so the behaviour has to be the host's — the same
//!    boundary `UsersHost` drew for its own twenty `cfg(test)` reads.
//! 2. **Host-local caches.** Two methods. `read_user_feature_settings` reads the
//!    app's `user_feature_settings_cache`; `read_wallet_snapshot_for_auth` reads
//!    `auth_wallet_snapshot_cache` behind
//!    `frontdoor_runtime_guards.auth_capacity_cache_ttl` and
//!    `auth_snapshot_load_gate`. `data()` answers the same rows uncached, which
//!    would turn every `/api/auth/me` into two extra queries and let the
//!    load-gate policy drift.
//! 3. **Process facts that are not state.** Five methods. `http_client` is the
//!    pool the Turnstile POST borrows; `turnstile_siteverify_url_override` and
//!    `turnstile_siteverify_timeout_override` are the two `#[cfg(test)]` fields
//!    the siteverify tests point at a local endpoint; `record_auth_email_delivery`
//!    is the in-memory sink that stands in for the SMTP connection. The fifth,
//!    `mock_ldap_auth_user`, is the same kind of fact for LDAP: an in-process
//!    `mockldap://` endpoint, and the precedent is
//!    `aether_admin_auth::AuthHost::mock_ldap_connection_test`.
//! 4. **Secrets the crate cannot resolve itself.** `jwt_secret`. One method for
//!    three HMAC users (the rate-limit subject digests, the email storage-key
//!    digests, the access/refresh tokens) because they all key off the *same*
//!    secret: `apps/aether-gateway/src/local_auth_token.rs` resolves it, and its
//!    test-build fallback (`#[cfg(test)]` → a fixed literal) is a fact about the
//!    binary that a crate cannot see. Splitting it into three methods would let
//!    the three disagree.
//! 5. **The log redactor.** `redact_error_debug`. Ten `tracing` sites in this
//!    family log an error through it; the app owns the rules (URL userinfo,
//!    credential prefixes, the 256-byte ceiling), and logging the raw debug
//!    instead would put un-scrubbed connection strings in the log. It is a host
//!    capability here for the same reason it is on `AuthHost`,
//!    `AdminSystemHost` and `ProviderHost`.
//!
//! # What did *not* become a method
//!
//! Three groups stayed `state.data()` calls, in the crate, because the app's
//! wrapper was one line of data-layer work plus an error narrowing:
//!
//! * `get_ldap_module_config` (three sites: the two settings payloads and the
//!   LDAP runtime config).
//! * The referral cluster behind registration: `has_referral_data_backend`,
//!   `validate_referral_invite_code`, `settle_registration_referral_rewards`,
//!   `record_user_privacy_policy_acceptance` and
//!   `register_local_auth_user_with_referral` (the last one needs
//!   `aether_gateway_data::state::LocalAuthRegistration`, which is a crate type,
//!   and the `unlimited: false` override its app wrapper applies).
//! * `add_user_to_group`, which the default-group assignment composes with
//!   `UsersHost::effective_default_user_group_id` and
//!   `UsersHost::invalidate_auth_context_cache`.
//!
//! The one error shape that is *not* `data_layer_error` is the referral
//! projection: `DataLayerError::InvalidInput` is a user-visible 400/409 with a
//! whitelisted sentence, everything else is a 500. That projection is
//! [`crate::referrals::referral_data_error`] and lives here, because the
//! alternative — sending it through `data_layer_error` — would turn every
//! "邀请码无效" into a 500.
//!
//! # The two shapes that changed
//!
//! The crate cannot name `GatewayUserSessionView` (a `pub(crate)` struct in
//! `state/types.rs`), so the five session methods speak
//! [`StoredUserSessionRecord`] — the `aether-data-contracts` row with the same
//! sixteen fields and the same `new` / `with_security_version` /
//! `hash_refresh_token` / `verify_refresh_token` / `is_revoked` / `is_expired` /
//! `should_touch` surface. The app converts in both directions at its `impl`
//! (`From<GatewayUserSessionView>` and the reverse already exist in
//! `state/types.rs`), which is why no handler body moved.

use std::future::Future;
use std::time::Duration;

use aether_admin_users::UsersHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
use aether_data_contracts::repository::wallet::StoredWalletSnapshot;
use aether_system_config::{
    LdapBindPasswordStore, SecretKeyRing, SecretOpener, SystemConfigSource,
};
use chrono::{DateTime, Utc};

use crate::auth_ldap::AuthLdapAuthenticatedUser;

/// What a public auth handler may ask of the process it runs in.
///
/// [`UsersHost`] is a supertrait, so `H: PublicAuthHost` also gives this family
/// `state.data()`, `state.runtime()`, the user and session vocabulary and the
/// system-config reads without restating them.
///
/// Errors are [`ContractError`]. The app converts once, at its `impl`, with
/// `GatewayError::into_contract_error` — the variant is preserved, so a
/// `Client { status }` the app produced never comes back as a 500.
///
/// Handlers take the host itself (`state: &H where H: PublicAuthHost`)
/// rather than `AdminAppState<'_, H>`. The admin handle exists to hang the
/// admin extensions off a `Deref`; here every method this family calls is either
/// on `H` or on a supertrait of it, so the wrapper would buy a `Deref` and cost
/// every existing app call site (`wallet::reads`, `user_me_*`,
/// `handlers::proxy`'s admin rate limit, …) a `AdminAppState::new(state)`
/// adapter it does not want.
pub trait PublicAuthHost:
    UsersHost + SystemConfigSource + SecretKeyRing + SecretOpener + LdapBindPasswordStore
{
    // ---------------------------------------------------------------------
    // 1. Sessions and users with `cfg(test)` behaviour
    // ---------------------------------------------------------------------

    /// One session row, from the host's in-memory store in test builds.
    ///
    /// Not `data().find_user_session(..)`: a test build seeds
    /// `auth_session_store` and expects `/api/auth/me`, `/api/auth/refresh` and
    /// both logout paths to find the row there, plus the two fixed
    /// `TEST_ADMIN_SESSION_ID` sessions the front-door fixtures mint tokens for.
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
    ///
    /// The "one live session per device" rule — `replaced_by_new_login` — is the
    /// app's test-build store's, and the production row insert has to agree with
    /// it, so both sides of the branch stay on the host.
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
    /// Seven arguments because the account it creates carries the directory
    /// identity *and* the wallet the initial gift goes into; the app's body also
    /// mirrors the write into its in-memory user and wallet stores and records
    /// the gift transaction, which is why it is not a `data()` call.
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

    /// Prove a registration with its password hash, telling the caller whether
    /// this call is the one that created the wallet.
    ///
    /// The `Option<(user, wallet, created)>` shape is what lets the registration
    /// path roll back a half-provisioned account; the same in-memory dual write
    /// as [`Self::get_or_create_ldap_auth_user`] keeps the test builds honest.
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
    ///
    /// Two things make this more than `UsersHost::find_wallet`: the
    /// `auth_wallet_snapshot_cache` read-through keyed by
    /// `user:`/`api_key:`, and the `auth_snapshot_load_gate` permit taken before
    /// a miss is allowed to query — the stampede protection the front door relies
    /// on. An `auth_capacity_cache_ttl` of zero bypasses the cache, which is the
    /// host's decision too.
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
    /// A field on the process, not on the data or runtime lanes, and not
    /// something the family may build for itself: the pool's timeouts and proxy
    /// configuration are the gateway's.
    fn http_client(&self) -> &reqwest::Client;

    /// The siteverify URL a test build points at a local endpoint, else `None`.
    ///
    /// `None` in production, always. It exists because the Turnstile tests stand
    /// an in-process endpoint up and cannot reach Cloudflare.
    fn turnstile_siteverify_url_override(&self) -> Option<&str>;

    /// The siteverify timeout a test build overrides, else `None`. Same reason.
    fn turnstile_siteverify_timeout_override(&self) -> Option<Duration>;

    /// The `(success, ...)` an in-process `mockldap://` endpoint answers, or
    /// `None` when this host has no stub for it.
    ///
    /// `None` in production, always. The LDAP login path cannot dial a directory
    /// in CI and the app's fixtures spell the endpoint as `mockldap://`; the
    /// precedent is `aether_admin_auth::AuthHost::mock_ldap_connection_test`.
    fn mock_ldap_auth_user(
        &self,
        server_url: &str,
        identifier: &str,
        password: &str,
    ) -> Option<AuthLdapAuthenticatedUser>;

    /// Record one outbound auth email in the process's test sink.
    ///
    /// `true` means "recorded, do not open an SMTP connection". A `cfg(test)`
    /// fact — the sink is an in-memory `Vec` on `AppState` — and a behaviour
    /// switch, not a log: the verification-code tests assert on the payload and
    /// must not dial.
    fn record_auth_email_delivery(&self, payload: serde_json::Value) -> bool;

    // ---------------------------------------------------------------------
    // 4. Secrets
    // ---------------------------------------------------------------------

    /// The local-auth signing secret, or why the process has none.
    ///
    /// One method for three keyed-HMAC users — the rate-limit subject digests,
    /// the email storage-key digests and the access/refresh tokens — because
    /// they key off the same secret and `local_auth_token.rs` is where the
    /// test-build fallback lives.
    fn jwt_secret(&self) -> Result<String, String>;

    // ---------------------------------------------------------------------
    // 5. Logging
    // ---------------------------------------------------------------------

    /// Redact credentials from an error before it reaches a log line.
    ///
    /// The app owns the rules (URL userinfo, credential prefixes, the 256-byte
    /// summary ceiling); restating them here would be a second policy.
    fn redact_error_debug(&self, error: &dyn std::fmt::Debug) -> String;
}
