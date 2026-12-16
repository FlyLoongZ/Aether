//! `impl PublicAuthHost for AppState`: the public auth host. Each method delegates to
//! an inherent `AppState` method, or to a leaf-crate function that takes `self` as
//! one of its ports, and narrows the error with `GatewayError::into_contract_error`,
//! which preserves `Client { status }`. The fully-qualified `AppState::x(self, …)`
//! form stops a future inherent method from being mistaken for the trait's.
//!
//! `find_user_session` and the two session creators convert `GatewayUserSessionView`
//! into `StoredUserSessionRecord`; both `From` directions already exist in
//! `state/types.rs`. `turnstile_siteverify_*_override` and
//! `record_auth_email_delivery` answer `cfg(test)` facts about the process, and
//! `jwt_secret` is `local_auth_token`'s resolver, whose `#[cfg(test)]` fallback is
//! why that file stayed in the app.

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
use aether_data_contracts::repository::wallet::StoredWalletSnapshot;
use aether_public_auth::PublicAuthHost;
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
        #[cfg(any(test, feature = "testkit"))]
        if let Some(url) = self.turnstile_siteverify_url_override.as_deref() {
            return Some(url);
        }
        None
    }

    fn turnstile_siteverify_timeout_override(&self) -> Option<std::time::Duration> {
        #[cfg(any(test, feature = "testkit"))]
        if let Some(timeout) = self.turnstile_siteverify_timeout_override {
            return Some(timeout);
        }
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
}
