//! Config/user/data export projection.
//!
//! Two things live here: the [`SystemExportMode`] the three export payloads are
//! projected through (it moved in from `handlers/admin/request/system/export.rs`,
//! because both the export and the import side key their redaction decisions off
//! it), and the provider sub-tree projection the config export needs.

mod providers;
mod support;

pub use self::providers::build_admin_system_export_providers_payload;
pub use self::support::{
    project_admin_system_export_json, project_admin_system_export_optional_url,
    project_admin_system_export_url, ADMIN_SYSTEM_EXPORT_PAGE_LIMIT,
};

/// The marker a redacted credential field carries.
pub const ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED: &str = "not_exported";

/// How much of a config document an export carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemExportMode {
    InteractiveDownload,
    RecoveryBackup,
    /// Internal checkpoint used by aggregate imports. It keeps operational enabled/disabled
    /// flags while retaining the interactive export's credential redaction guarantees.
    RollbackCheckpoint,
}

impl SystemExportMode {
    pub fn credentials_are_exported(self) -> bool {
        self == Self::RecoveryBackup
    }

    pub fn preserves_active_state(self) -> bool {
        matches!(self, Self::RecoveryBackup | Self::RollbackCheckpoint)
    }

    /// The schema version every users export stamps.
    pub fn users_export_version(self) -> &'static str {
        aether_domain_values::system::ADMIN_SYSTEM_USERS_EXPORT_VERSION
    }

    pub fn credential_state(self) -> Option<String> {
        (!self.credentials_are_exported())
            .then(|| ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::SystemExportMode;

    #[test]
    fn only_a_recovery_backup_carries_credentials() {
        assert!(!SystemExportMode::InteractiveDownload.credentials_are_exported());
        assert!(SystemExportMode::RecoveryBackup.credentials_are_exported());
        assert!(!SystemExportMode::RollbackCheckpoint.credentials_are_exported());
    }

    #[test]
    fn operational_flags_survive_a_backup_and_a_checkpoint_only() {
        assert!(!SystemExportMode::InteractiveDownload.preserves_active_state());
        assert!(SystemExportMode::RecoveryBackup.preserves_active_state());
        assert!(SystemExportMode::RollbackCheckpoint.preserves_active_state());
    }

    #[test]
    fn a_redacted_export_marks_every_credential_field() {
        assert_eq!(
            SystemExportMode::InteractiveDownload
                .credential_state()
                .as_deref(),
            Some(super::ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED)
        );
        assert!(SystemExportMode::RecoveryBackup
            .credential_state()
            .is_none());
    }
}
