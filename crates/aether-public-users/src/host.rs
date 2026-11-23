//! The capabilities this family needs from the process it runs in.
//!
//! `H` is a generic: the only implementor is the gateway's `AppState`, whose impl
//! lives in the app. Anything reachable through `AdminDataAccess` (`state.data()`),
//! `runtime` or a supertrait stays off this trait; `data()` forwards are narrowed
//! with `data_layer_error`, and the writes whose app wrapper also dropped the
//! auth-context cache stay in the crate, where `UsersHost` performs the drop.
//!
//! Three groups remain: `cfg(test)` stores, which a crate compiled as a dependency
//! never sees; two read-through caches with a 30-second TTL; and the session and
//! preference rows, which cross as `StoredUserSessionRecord` and
//! `StoredUserPreferenceRecord` because the app's view types are private.

use std::future::Future;

use aether_domain_endpoint::EndpointHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::users::StoredUserSessionRecord;
use aether_public_auth::PublicAuthHost;
use chrono::{DateTime, Utc};

/// What a `/api/users/me/**` handler may ask of the process it runs in.
/// [`PublicAuthHost`] and [`EndpointHost`] are supertraits, so `H` also gives
/// `state.data()`, the bearer-token guard, the auth error body and the
/// envelope-opening catalogue reads. Errors are [`ContractError`].
pub trait PublicUsersHost: PublicAuthHost + EndpointHost {
    // ---------------------------------------------------------------------
    // 1. Sessions, credentials and capability settings with `cfg(test)`
    //    behaviour
    // ---------------------------------------------------------------------

    /// A user's live sessions, from the host's in-memory store in test builds.
    ///
    /// Not `data().list_user_sessions(..)`: a test build seeds `auth_session_store`
    /// and expects the session list and the mutations to find the rows there.
    fn list_user_sessions<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredUserSessionRecord>, ContractError>> + Send + 'a;

    /// Rename one device, `false` when the session does not exist.
    ///
    /// Same `cfg(test)` store as [`Self::list_user_sessions`]; the app's body also
    /// truncates the label to 120 characters.
    fn update_user_session_device_label<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
        device_label: &'a str,
        updated_at: DateTime<Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Change a password and revoke every other session, atomically.
    ///
    /// `expected_password_hash` is the compare-and-swap: `None` means the account
    /// had no password yet (the OAuth/LDAP case).
    #[allow(clippy::too_many_arguments)]
    fn change_local_auth_password_and_revoke_sessions<'a>(
        &'a self,
        user_id: &'a str,
        current_session_id: &'a str,
        expected_password_hash: Option<&'a str>,
        next_password_hash: String,
        changed_at: DateTime<Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. Capability settings behind the host's cache
    // ---------------------------------------------------------------------

    /// A user's `model_capability_settings`, through the host's read-through cache.
    /// Two things make this more than a `data()` call: the 30-second
    /// `user_model_capability_settings_cache`, and the in-memory store a test build
    /// seeds.
    fn read_user_model_capability_settings<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a;

    /// Store a user's `model_capability_settings`, `None` clearing them.
    ///
    /// `cfg(test)`-only in the app: a test build writes the seeded store instead of
    /// the user row.
    fn update_user_model_capability_settings<'a>(
        &'a self,
        user_id: &'a str,
        settings: Option<serde_json::Value>,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. API keys
    // ---------------------------------------------------------------------

    /// One API key's `feature_settings`, through the host's read-through cache.
    ///
    /// `PUT /api/users/me/api-keys/{id}` reads the current selection before
    /// validating a new `routing_group_id`. Not the user's feature settings.
    fn read_auth_api_key_feature_settings<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        is_standalone: bool,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a;

    // `create_user_api_key` is *not* redeclared here: `UsersHost` already has it
    // with the same argument and answer. A second declaration would make every
    // call site ambiguous.
}
