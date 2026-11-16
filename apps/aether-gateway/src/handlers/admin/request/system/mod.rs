//! `impl SystemTransferHost for AppState`, plus the three restore entry points.
//!
//! `export.rs` and `import.rs` moved to `aether-admin-system-transfer` (9,227 lines),
//! and this file is what is left of the family in the binary: the process's answer to
//! the crate's host port, and the three entry points the S3 restore calls.
//!
//! # Why the nine forwards
//!
//! Each is `cfg(test)` behaviour or a process-wide lock; see
//! `aether_admin_system_transfer::host` for the per-method reason. Every body here is
//! one delegation plus [`GatewayError::into_contract_error`], the only conversion that
//! preserves a `Client { status }`. Reach for `AppState::x(self, …)` rather than
//! `self.x(…)`: the fully-qualified form stops a future inherent method from being
//! mistaken for the trait's, and several of these names exist on both (`upsert_oauth_provider_config`,
//! `restore_wallet_if_snapshot_matches`, `read_user_model_capability_settings`).
//!
//! # Why the three `restore_*_backup` entry points stayed
//!
//! `backup::host::apply_restored_backup` calls them with a
//! `crate::backup::executor::BackupRestoreAuthority`, whose only job is to prove the
//! caller came through the restore authorization. That type is the backup subsystem's,
//! and the crate has no business naming it — so the three one-line wrappers over
//! `import_admin_system_*_in_mode(.., SystemImportMode::RecoveryBackup)` live here and
//! the authority stays where it is checked.
//!
//! # Why two export builders stay as `AppState` methods
//!
//! `tests/control/admin/system.rs` — a file this move may not edit — calls
//! `AdminAppState::new(&state).build_admin_system_config_export_payload(..)` without
//! importing `SystemHost`, so an inherent method has to keep answering that name.
//! They delegate to the crate and nothing else.

use std::future::Future;

use aether_admin_system_transfer::{SystemImportMode, SystemTransferHost};
use aether_contracts::ContractError;
use aether_data_contracts::repository::oauth_providers::{
    StoredOAuthProviderConfig, UpsertOAuthProviderConfigRecord,
};
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserExportRow};
use aether_data_contracts::repository::wallet::{StoredWalletSnapshot, WalletLookupKey};
use axum::body::Bytes;
use axum::http::StatusCode;
use serde_json::Value;

use crate::{AppState, GatewayError};

/// `AppState` is the system-transfer host.
impl SystemTransferHost for AppState {
    // --- records this process answers with `cfg(test)` behaviour ----------

    fn read_user_model_capability_settings(
        &self,
        user_id: &str,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send {
        async move {
            AppState::read_user_model_capability_settings(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_auth_user_wallet_snapshot(
        &self,
        user_id: &str,
        balance: f64,
        gift_balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_recharged: f64,
        total_consumed: f64,
        total_refunded: f64,
        total_adjusted: f64,
        updated_at: Option<u64>,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send {
        async move {
            AppState::update_auth_user_wallet_snapshot(
                self,
                user_id,
                balance,
                gift_balance,
                limit_mode,
                currency,
                status,
                total_recharged,
                total_consumed,
                total_refunded,
                total_adjusted,
                updated_at,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_auth_api_key_wallet_snapshot(
        &self,
        api_key_id: &str,
        balance: f64,
        gift_balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_recharged: f64,
        total_consumed: f64,
        total_refunded: f64,
        total_adjusted: f64,
        updated_at: Option<u64>,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send {
        async move {
            AppState::update_auth_api_key_wallet_snapshot(
                self,
                api_key_id,
                balance,
                gift_balance,
                limit_mode,
                currency,
                status,
                total_recharged,
                total_consumed,
                total_refunded,
                total_adjusted,
                updated_at,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn restore_wallet_if_snapshot_matches(
        &self,
        before: &StoredWalletSnapshot,
        after: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send {
        async move {
            AppState::restore_wallet_if_snapshot_matches(self, before, after, owner)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn delete_wallet_if_snapshot_matches_and_unreferenced(
        &self,
        expected: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send {
        async move {
            AppState::delete_wallet_if_snapshot_matches_and_unreferenced(self, expected, owner)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn restore_local_auth_user_state_if_matches(
        &self,
        expected_auth: &StoredUserAuthRecord,
        restored_auth: &StoredUserAuthRecord,
        expected_export: &StoredUserExportRow,
        restored_export: &StoredUserExportRow,
        expected_model_capability_settings: Option<&Value>,
        restored_model_capability_settings: Option<Value>,
        expected_feature_settings: Option<&Value>,
        restored_feature_settings: Option<Value>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send {
        async move {
            AppState::restore_local_auth_user_state_if_matches(
                self,
                expected_auth,
                restored_auth,
                expected_export,
                restored_export,
                expected_model_capability_settings,
                restored_model_capability_settings,
                expected_feature_settings,
                restored_feature_settings,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn restore_local_auth_user_password_hash_if_matches(
        &self,
        user_id: &str,
        expected_password_hash: Option<&str>,
        password_hash: Option<String>,
        updated_at: chrono::DateTime<chrono::Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send {
        async move {
            AppState::restore_local_auth_user_password_hash_if_matches(
                self,
                user_id,
                expected_password_hash,
                password_hash,
                updated_at,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    // --- the auth-user overlay, as data ----------------------------------

    fn host_local_auth_users(&self) -> Option<Vec<StoredUserAuthRecord>> {
        #[cfg(test)]
        if let Some(store) = self.auth_user_store.as_ref() {
            return Some(
                store
                    .lock()
                    .expect("auth user store should lock")
                    .values()
                    .cloned()
                    .collect(),
            );
        }
        None
    }

    // --- a process-wide lock ---------------------------------------------

    fn open_identity_oauth_provider_client_secret(
        &self,
        provider: &StoredOAuthProviderConfig,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send {
        async move {
            crate::handlers::shared::decrypt_or_migrate_identity_oauth_provider_client_secret(
                self, provider,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn upsert_oauth_provider_config(
        &self,
        record: &UpsertOAuthProviderConfigRecord,
    ) -> impl Future<Output = Result<Option<StoredOAuthProviderConfig>, ContractError>> + Send {
        async move {
            AppState::upsert_oauth_provider_config(self, record)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }
}

/// The two export builders a test file outside this module names.
///
/// `tests/control/admin/system.rs` cannot be edited by this move and does not import
/// `SystemHost`, so an inherent method has to answer both names. Test-only: the
/// routes go through the `SystemHost` impl above, which calls the crate directly.
#[cfg(test)]
impl AppState {
    pub(crate) async fn build_admin_system_config_export_payload(
        &self,
        mode: aether_admin_system_transfer::SystemExportMode,
    ) -> Result<Value, GatewayError> {
        aether_admin_system_transfer::build_admin_system_config_export_payload(self, mode)
            .await
            .map_err(GatewayError::from)
    }

    pub(crate) async fn build_admin_system_users_export_payload(
        &self,
        mode: aether_admin_system_transfer::SystemExportMode,
    ) -> Result<Value, GatewayError> {
        aether_admin_system_transfer::build_admin_system_users_export_payload(self, mode)
            .await
            .map_err(GatewayError::from)
    }
}

impl AppState {
    /// Restore a config document from an authenticated backup.
    pub(crate) async fn restore_admin_system_config_backup(
        &self,
        request_body: &Bytes,
        _authority: crate::backup::executor::BackupRestoreAuthority,
    ) -> Result<Result<Value, (StatusCode, Value)>, GatewayError> {
        aether_admin_system_transfer::import_admin_system_config_in_mode(
            self,
            request_body,
            SystemImportMode::RecoveryBackup,
        )
        .await
        .map_err(GatewayError::from)
    }

    /// Restore a users document from an authenticated backup.
    pub(crate) async fn restore_admin_system_users_backup(
        &self,
        request_body: &Bytes,
        operator_id: Option<&str>,
        _authority: crate::backup::executor::BackupRestoreAuthority,
    ) -> Result<Result<Value, (StatusCode, Value)>, GatewayError> {
        aether_admin_system_transfer::import_admin_system_users_in_mode(
            self,
            request_body,
            operator_id,
            SystemImportMode::RecoveryBackup,
        )
        .await
        .map_err(GatewayError::from)
    }

    /// Restore an aggregate config+users document from an authenticated backup.
    pub(crate) async fn restore_admin_system_data_backup(
        &self,
        request_body: &Bytes,
        operator_id: Option<&str>,
        _authority: crate::backup::executor::BackupRestoreAuthority,
    ) -> Result<Result<Value, (StatusCode, Value)>, GatewayError> {
        aether_admin_system_transfer::import_admin_system_data_in_mode(
            self,
            request_body,
            operator_id,
            SystemImportMode::RecoveryBackup,
        )
        .await
        .map_err(GatewayError::from)
    }
}

#[cfg(test)]
mod transfer_tests;
