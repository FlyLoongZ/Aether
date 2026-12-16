//! The admin system handler family, below the gateway binary.
//!
//! Everything an operator does to the *instance* rather than to a user or a provider: the system
//! settings and config document, the export/import pairs, the in-place self-update, the module
//! registry, the proxy nodes, the management tokens, adaptive RPM, email templates, maintenance.
//! They look like ten families but share one vocabulary: the `system_manage` route
//! family and the config document, so a change to one reaches the others (an export
//! must redact what the config endpoint writes).
//! The dispatcher chains into three other admin families at fixed positions, so that
//! composition stays in the app where those families are nameable. Errors are
//! [`aether_contracts::ContractError`], narrowed once by the app's `impl`.

// Axum handlers return `Response<Body>` as their error type; boxing it would ripple
// through every route signature for no runtime benefit.
#![allow(clippy::result_large_err)]

pub mod adaptive;
pub mod cleanup;
pub mod configs;
pub mod export;
pub mod host;
pub mod import_lock;
pub mod management_tokens;
pub mod modules;
pub mod paths;
pub mod proxy_error;
pub mod proxy_nodes;
pub mod settings;
pub mod smtp;
pub mod system_routes;
pub mod templates;
pub mod update;

mod pure;

pub use self::cleanup::{
    ManualUsageCleanupMode, ManualUsageCleanupOptions, ManualUsageCleanupPreview,
};
pub use self::configs::{apply_admin_system_config_update, is_sensitive_admin_system_config_key};
pub use self::export::{
    build_admin_system_export_providers_payload, project_admin_system_export_json,
    project_admin_system_export_optional_url, project_admin_system_export_url, SystemExportMode,
    ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED, ADMIN_SYSTEM_EXPORT_PAGE_LIMIT,
};
pub use self::host::{
    data_layer_error, ManualUsageCleanupStartError, ManualUsageCleanupStarted,
    ProviderOpsCredentialSnapshot, PurgeTaskStarted, SystemCleanupReport, SystemHost,
    SystemPurgeTaskKind,
};
pub use self::import_lock::{
    execute_admin_system_import_exclusively, release_admin_system_import_lease,
    try_acquire_admin_system_import_lease, AdminSystemImportLockError,
};
pub use self::settings::current_aether_version;
