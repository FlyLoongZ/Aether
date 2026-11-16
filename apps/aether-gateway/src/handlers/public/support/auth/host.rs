//! `impl PublicAuthHost for AppState`: the single place that says "this process
//! is the public auth host".
//!
//! Every method delegates to an inherent `AppState` method — or to a leaf-crate
//! function that takes `self` as one of its ports — and narrows the error to the
//! cross-crate contract exactly once, with `GatewayError::into_contract_error`,
//! which preserves `Client { status }`. The fully-qualified `AppState::x(self, …)`
//! form keeps each delegation one readable line and stops a future inherent
//! method from being mistaken for the trait's.
//!
//! Five methods are not plain forwards:
//!
//! * `find_user_session` / `create_user_session` /
//!   `create_user_session_if_password_matches` translate between
//!   `GatewayUserSessionView` (the app's 16-field session view) and
//!   `StoredUserSessionRecord` (the `aether-data-contracts` row). Both `From`
//!   directions already exist in `state/types.rs`; nothing new is decided here.
//! * `turnstile_siteverify_*_override` and `mock_ldap_auth_user` and
//!   `record_auth_email_delivery` answer `cfg(test)` facts about the process —
//!   the local siteverify endpoint, the `mockldap://` fixtures and the in-memory
//!   delivery sink — which are invisible across the crate boundary.
//! * `jwt_secret` is `local_auth_token`'s resolver, whose `#[cfg(test)]` fallback
//!   is exactly why that file stayed in the app.
//! * `redact_error_debug` is the app's credential scrubber; see
//!   `impl AuthHost for AppState` for the same one-liner and the same reason
//!   (`redact_error_str` rather than `redact_error_debug`, because the caller
//!   hands over the value, not the rendered text).

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
use aether_data_contracts::repository::wallet::StoredWalletSnapshot;
use aether_public_auth::{AuthLdapAuthenticatedUser, PublicAuthHost};
use chrono::{DateTime, Utc};

use crate::{AppState, GatewayError};

impl PublicAuthHost for AppState {
    // --- sessions and users with cfg(test) behaviour ---------------------

    fn find_user_session<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserSessionRecord>, ContractError>> + Send + 'a
    {
        async move {
            AppState::find_user_session(self, user_id, session_id)
                .await
                .map(|session| session.map(StoredUserSessionRecord::from))
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn touch_user_session<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
        touched_at: DateTime<Utc>,
        ip_address: Option<&'a str>,
        user_agent: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::touch_user_session(
                self, user_id, session_id, touched_at, ip_address, user_agent,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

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
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::rotate_user_session_refresh_token(
                self,
                user_id,
                session_id,
                expected_refresh_token_hash,
                next_refresh_token_hash,
                rotated_at,
                expires_at,
                ip_address,
                user_agent,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn create_user_session<'a>(
        &'a self,
        session: StoredUserSessionRecord,
    ) -> impl Future<Output = Result<Option<StoredUserSessionRecord>, ContractError>> + Send + 'a
    {
        async move {
            AppState::create_user_session(self, crate::GatewayUserSessionView::from(session))
                .await
                .map(|session| session.map(StoredUserSessionRecord::from))
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn create_user_session_if_password_matches<'a>(
        &'a self,
        session: StoredUserSessionRecord,
        expected_password_hash: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserSessionRecord>, ContractError>> + Send + 'a
    {
        async move {
            AppState::create_user_session_if_password_matches(
                self,
                crate::GatewayUserSessionView::from(session),
                expected_password_hash,
            )
            .await
            .map(|session| session.map(StoredUserSessionRecord::from))
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn touch_auth_user_last_login<'a>(
        &'a self,
        user_id: &'a str,
        logged_in_at: DateTime<Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::touch_auth_user_last_login(self, user_id, logged_in_at)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn get_or_create_ldap_auth_user<'a>(
        &'a self,
        email: String,
        username: String,
        ldap_dn: Option<String>,
        ldap_username: Option<String>,
        logged_in_at: DateTime<Utc>,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::get_or_create_ldap_auth_user(
                self,
                email,
                username,
                ldap_dn,
                ldap_username,
                logged_in_at,
                initial_gift_usd,
                unlimited,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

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
           + 'a {
        async move {
            AppState::register_local_auth_user_with_wallet_outcome(
                self,
                email,
                email_verified,
                username,
                password_hash,
                initial_gift_usd,
                unlimited,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    // --- host-local caches -----------------------------------------------

    fn read_user_feature_settings<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a {
        async move {
            AppState::read_user_feature_settings(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn read_wallet_snapshot_for_auth<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        api_key_is_standalone: bool,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a {
        async move {
            AppState::read_wallet_snapshot_for_auth(
                self,
                user_id,
                api_key_id,
                api_key_is_standalone,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    // --- process facts ----------------------------------------------------

    fn http_client(&self) -> &reqwest::Client {
        &self.client
    }

    fn turnstile_siteverify_url_override(&self) -> Option<&str> {
        // The siteverify tests stand an in-process endpoint up and cannot reach
        // Cloudflare. Kept here rather than in the crate because `cfg(test)` does
        // not cross a crate boundary.
        #[cfg(test)]
        if let Some(url) = self.turnstile_siteverify_url_override.as_deref() {
            return Some(url);
        }
        None
    }

    fn turnstile_siteverify_timeout_override(&self) -> Option<std::time::Duration> {
        #[cfg(test)]
        if let Some(timeout) = self.turnstile_siteverify_timeout_override {
            return Some(timeout);
        }
        None
    }

    fn mock_ldap_auth_user(
        &self,
        server_url: &str,
        identifier: &str,
        password: &str,
    ) -> Option<AuthLdapAuthenticatedUser> {
        // Unit and integration fixtures stand the directory up in-process, so the
        // bind must not dial. The two fixture identities and the password are the
        // ones the auth and front-door tests spell.
        #[cfg(test)]
        if server_url.starts_with("mockldap://") && password == "secret123" {
            let normalized =
                aether_public_auth::auth_helpers::normalize_auth_login_identifier(identifier);
            let fixture = match normalized.as_str() {
                "alice" | "alice@example.com" => (
                    "alice".to_string(),
                    "alice@example.com".to_string(),
                    "Alice LDAP".to_string(),
                ),
                "bob" | "bob@example.com" => (
                    "bob".to_string(),
                    "bob@example.com".to_string(),
                    "Bob LDAP".to_string(),
                ),
                _ => return None,
            };
            let (username, email, display_name) = fixture;
            return Some(AuthLdapAuthenticatedUser {
                ldap_dn: format!("cn={username},dc=example,dc=com"),
                ldap_username: username.clone(),
                username,
                email,
                display_name,
            });
        }
        let _ = (server_url, identifier, password);
        None
    }

    fn record_auth_email_delivery(&self, payload: serde_json::Value) -> bool {
        // `true` means "recorded, do not open an SMTP connection". A `cfg(test)`
        // fact about the process and a behaviour switch, not a log line.
        #[cfg(test)]
        {
            if let Some(store) = self.auth_email_delivery_store.as_ref() {
                store
                    .lock()
                    .expect("auth email delivery store should lock")
                    .push(payload);
                return true;
            }
        }
        let _ = payload;
        false
    }

    // --- secrets ----------------------------------------------------------

    fn jwt_secret(&self) -> Result<String, String> {
        // `local_auth_token` stayed in the app precisely because of this
        // resolver: its `#[cfg(test)]` fallback is a fact about the binary being
        // compiled, and the crate cannot see it.
        crate::local_auth_token::local_auth_jwt_secret()
    }

    // --- logging ----------------------------------------------------------

    fn redact_error_debug(&self, error: &dyn std::fmt::Debug) -> String {
        crate::error::redact_error_str(&format!("{error:?}"))
    }
}
