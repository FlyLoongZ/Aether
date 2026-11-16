//! The admin system family's export/import payload builders.
//!
//! What is left of this module is the half of the family that shapes a *document*
//! rather than answering a route: `export.rs` builds the config/user/data
//! documents, `import.rs` restores them, and both are reachable only through
//! `SystemHost` from `aether-admin-system`.
//!
//! The four siblings that used to sit beside them (`adaptive`, `modules`,
//! `proxy_nodes`, `templates`) each held `AppState` methods whose only caller was
//! the system family's route dispatcher; they are free functions in the crate now.
//!
//! `SystemExportMode` is re-exported rather than defined here: the import side and
//! the crate's export projection both key their redaction decisions off it, so it
//! lives where both can name it.

mod export;
mod import;

const ADMIN_SYSTEM_DATA_EXPORT_VERSION: &str = "1.0";

pub(crate) use self::export::{
    is_interactive_export_private_system_config_key, SystemExportMode,
    ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED,
};
