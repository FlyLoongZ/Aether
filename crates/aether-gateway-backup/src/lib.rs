//! S3 backup and restore: scoped snapshot/restore task, executor, store,
//! schedule and scope vocabulary.
//!
//! Everything that materializes a backup lives here: the scope vocabulary
//! ([`scopes`]), the S3 config document ([`config`]), the schedule slot
//! arithmetic ([`schedule`]), the object store ([`store`]), the envelope and
//! retention executor ([`executor`]), the background task that drives one run
//! ([`task`]) and the worker's schedule tick ([`worker`]).
//!
//! `apply_restored_backup`, which composes three import methods still inherent on
//! `AdminAppState`, and the worker's singleton-lease wiring stay in the app.
//! [`host::BackupHost`] is the only seam.

#![recursion_limit = "256"]

pub mod config;
pub mod executor;
pub mod host;
pub mod schedule;
pub mod scopes;
pub mod store;
pub mod task;
pub mod worker;

pub use executor::{
    restore_backup_json, BackupDecryptionKey, BackupRestoreError, BackupRestoreLimits,
    RestoredBackupJson, DEFAULT_BACKUP_MAX_ENCRYPTED_BYTES, DEFAULT_BACKUP_MAX_JSON_BYTES,
};
pub use host::BackupHost;

/// Which half of the instance a backup object carries: config, users, or data.
///
/// A restore is authenticated for exactly one scope (the authority travels in
/// the envelope's key derivation); see [`executor::RestoredBackupJson`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupRestoreScope {
    Config,
    Users,
    Data,
}

impl BackupRestoreScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Users => "users",
            Self::Data => "data",
        }
    }
}

pub const S3_BACKUP_ENABLED_KEY: &str = "backup_s3_enabled";
pub const S3_BACKUP_LAST_SLOT_KEY: &str = "backup_s3_last_slot";
