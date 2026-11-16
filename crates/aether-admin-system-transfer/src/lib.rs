#![recursion_limit = "256"]
//! The gateway's system-transfer document, below the binary.
//!
//! One thing in two halves: turn this gateway's configuration, users and data into a document,
//! and back. `export` walks the catalogues, settings, identity records, proxy nodes, users,
//! wallets, keys and usage aggregates into one JSON object; `import` parses such a document back
//! into rows, sealing each plaintext credential against its destination.
//!
//! The two cannot be separated: the import journals every row it touches, so a failure half way
//! composes a compensation, and it replays a redacted checkpoint through the export path.
//!
//! Every entry point takes `&AdminAppState<'_, H>` with `H: SystemTransferHost`; the app keeps
//! `impl SystemTransferHost for AppState` and the three `restore_*_backup` entry points.

pub mod export;
pub mod host;
pub mod import;

pub use self::export::{
    build_admin_system_config_export_payload, build_admin_system_data_export_payload,
    build_admin_system_users_export_payload, is_interactive_export_private_system_config_key,
    list_all_admin_global_models_for_system_transfer,
    list_all_admin_global_models_for_system_transfer_with_page_limit,
    list_all_admin_provider_models_for_system_transfer,
    list_all_admin_provider_models_for_system_transfer_with_page_limit, SystemExportMode,
    ADMIN_SYSTEM_DATA_EXPORT_VERSION, ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED,
};
pub use self::host::SystemTransferHost;
pub use self::import::{
    import_admin_system_config, import_admin_system_config_in_mode, import_admin_system_data,
    import_admin_system_data_in_mode, import_admin_system_users, import_admin_system_users_in_mode,
    seed_imported_oauth_pool_score, ImportOutcome, SystemImportMode,
};
