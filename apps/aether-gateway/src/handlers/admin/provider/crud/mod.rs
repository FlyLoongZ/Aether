//! `/api/admin/providers` — a shim over `aether_admin_provider::crud`.
//!
//! The four route groups and their dispatcher live in the crate; this module is
//! the one path the rest of the app still spells
//! (`crate::handlers::admin::provider::crud::routes`).

#[cfg(test)]
pub(crate) use aether_admin_provider::crud::routes;
