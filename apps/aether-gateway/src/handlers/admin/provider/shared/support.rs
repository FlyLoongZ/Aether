//! The constants and pure helpers of `aether-admin-provider::shared::support`.
//!
//! The glob re-export keeps every `provider::shared::support::…` import inside
//! the app working.
//!
//! `build_admin_provider_delete_task_payload` moved with `crud/`; the crate's
//! version takes the crate's `AdminProviderDeleteTask` mirror, so it is not the
//! function this module used to export.

pub(crate) use aether_admin_provider::shared::support::*;
