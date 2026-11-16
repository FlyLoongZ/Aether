//! `impl PublicUsersHost for AppState`: the single place that says this process is
//! the public user-surface host. Every method delegates to an inherent `AppState`
//! method and narrows the error to the cross-crate contract once, with
//! `GatewayError::into_contract_error`, which preserves `Client { status }`. The
//! fully-qualified `AppState::x(self, …)` form stops a future inherent method from
//! being mistaken for the trait's.
//!
//! `list_user_sessions` also converts `GatewayUserSessionView` into
//! `StoredUserSessionRecord`; the `From` direction already exists in
//! `state/types.rs`. The rest are here rather than in the crate because `cfg(test)`
//! and `Arc<…Cache>` are invisible across the boundary: they touch the app's
//! in-memory user, session and capability stores, and caches the crate cannot name.

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::users::StoredUserSessionRecord;
use aether_public_users::PublicUsersHost;
use chrono::{DateTime, Utc};

use crate::{AppState, GatewayError};

impl PublicUsersHost for AppState {
    // --- cfg(test) behaviour ---------------------------------------------

    fn list_user_sessions<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredUserSessionRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::list_user_sessions(self, user_id)
                .await
                .map(|sessions| {
                    sessions
                        .into_iter()
                        .map(StoredUserSessionRecord::from)
                        .collect::<Vec<_>>()
                })
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_user_session_device_label<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
        device_label: &'a str,
        updated_at: DateTime<Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::update_user_session_device_label(
                self,
                user_id,
                session_id,
                device_label,
                updated_at,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn change_local_auth_password_and_revoke_sessions<'a>(
        &'a self,
        user_id: &'a str,
        current_session_id: &'a str,
        expected_password_hash: Option<&'a str>,
        next_password_hash: String,
        changed_at: DateTime<Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::change_local_auth_password_and_revoke_sessions(
                self,
                user_id,
                current_session_id,
                expected_password_hash,
                next_password_hash,
                changed_at,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    // --- capability settings behind the cache -----------------------------

    fn read_user_model_capability_settings<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a {
        async move {
            AppState::read_user_model_capability_settings(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_user_model_capability_settings<'a>(
        &'a self,
        user_id: &'a str,
        settings: Option<serde_json::Value>,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a {
        async move {
            AppState::update_user_model_capability_settings(self, user_id, settings)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- API keys ---------------------------------------------------------

    fn read_auth_api_key_feature_settings<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        is_standalone: bool,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a {
        async move {
            AppState::read_auth_api_key_feature_settings(self, user_id, api_key_id, is_standalone)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }
}
