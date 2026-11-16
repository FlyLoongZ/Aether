//! S3 backup and restore: the app half of the module.
//!
//! Everything that materializes, encrypts, uploads or restores a backup object
//! lives in `aether-gateway-backup`. This module is the re-export shim, so every
//! `crate::backup::…` path still names the item it named before the move.
//!
//! Two items are the app's and stay here:
//!
//! * [`host`]: `impl BackupHost for AppState` and `apply_restored_backup`.
//! * [`worker`]: the singleton-lease wiring of the backup schedule worker. All
//!   gateway workers are spawned through `crate::task_runtime::spawn_singleton_worker`,
//!   which binds the process `RuntimeState`, supervisor metrics and instance id;
//!   the loop body is `aether_gateway_backup::worker::s3_backup_schedule_loop`.

mod host;

pub(crate) use aether_gateway_backup::S3_BACKUP_ENABLED_KEY;
pub(crate) use aether_gateway_backup::{config, executor, task};
pub use aether_gateway_backup::{
    restore_backup_json, BackupDecryptionKey, BackupRestoreError, BackupRestoreLimits,
    BackupRestoreScope, RestoredBackupJson, DEFAULT_BACKUP_MAX_ENCRYPTED_BYTES,
    DEFAULT_BACKUP_MAX_JSON_BYTES,
};
pub use host::{apply_restored_backup, BackupApplyError};

#[cfg(test)]
mod tests;

/// The scheduled-backup worker, in the two halves the extraction split it into.
pub(crate) mod worker {
    use tokio::task::JoinHandle;

    pub(crate) use aether_gateway_backup::worker::S3_BACKUP_WORKER_TASK_KEY;

    use crate::AppState;

    /// Spawn the schedule loop under this process's singleton lease, or `None`
    /// when the node has no system-config store to read the S3 settings from.
    pub(crate) fn spawn_s3_backup_worker(app: AppState) -> Option<JoinHandle<()>> {
        if !app.data.has_system_config_store() {
            return None;
        }

        Some(crate::task_runtime::spawn_singleton_worker(
            app,
            S3_BACKUP_WORKER_TASK_KEY,
            |app| aether_gateway_backup::worker::s3_backup_schedule_loop(app),
        ))
    }
}
