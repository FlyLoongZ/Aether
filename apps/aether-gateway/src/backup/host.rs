//! `impl BackupHost for AppState`, and the one backup entry point that is the
//! app's rather than the crate's.
//!
//! [`BackupHost`] has no methods. Every call the backup crate makes is answered by
//! `SystemHost` (and its `AdminHostCore` supertrait), `AdminDataAccess` for the two
//! `state.data()` reads, `SystemConfigSource` / `SecretKeyRing` or
//! `BackgroundTaskJournal`, so the impl below is deliberately empty; and
//! `impl AdminDataAccess for AppState` — the lane those two reads need — is the app's,
//! in `crate::admin_api`.
//!
//! [`apply_restored_backup`] stays here because it composes
//! `restore_admin_system_{config,users,data}_backup`, three methods still
//! inherent to this app's `AdminAppState`, under the app's system-import lease.
//! A host trait that does not own those three cannot express it.

use axum::body::Bytes;
use serde_json::Value;

use aether_gateway_backup::{BackupHost, BackupRestoreScope, RestoredBackupJson};

use crate::AppState;

impl BackupHost for AppState {}

#[derive(Debug, thiserror::Error)]
#[error("backup database apply failed: {0}")]
pub struct BackupApplyError(String);

pub async fn apply_restored_backup(
    app: &AppState,
    restored: RestoredBackupJson,
    scope: BackupRestoreScope,
    operator_id: Option<&str>,
) -> Result<Result<Value, (http::StatusCode, Value)>, BackupApplyError> {
    let (json_bytes, authority) = restored.into_authenticated_parts();
    if authority.scope() != scope {
        return Err(BackupApplyError(format!(
            "authenticated {} backup cannot be applied to {} scope",
            authority.scope().as_str(),
            scope.as_str(),
        )));
    }
    let request_body = Bytes::from(json_bytes);
    let state = crate::admin_api::AdminAppState::new(app);
    let result = crate::admin_api::execute_admin_system_import_exclusively(app, async {
        match scope {
            BackupRestoreScope::Config => {
                state
                    .restore_admin_system_config_backup(&request_body, authority)
                    .await
            }
            BackupRestoreScope::Users => {
                state
                    .restore_admin_system_users_backup(&request_body, operator_id, authority)
                    .await
            }
            BackupRestoreScope::Data => {
                state
                    .restore_admin_system_data_backup(&request_body, operator_id, authority)
                    .await
            }
        }
    })
    .await
    .map_err(|error| {
        let message = match error {
            crate::admin_api::AdminSystemImportLockError::Conflict => {
                "another system import or restore is already running"
            }
            crate::admin_api::AdminSystemImportLockError::Unavailable => {
                "system import coordination is unavailable"
            }
            crate::admin_api::AdminSystemImportLockError::Lost => {
                "system import coordination lease was lost; restore was cancelled and may have partially applied changes"
            }
        };
        BackupApplyError(message.to_string())
    })?;
    result.map_err(|error| BackupApplyError(error.into_message()))
}
