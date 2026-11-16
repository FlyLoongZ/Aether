//! Shim onto `aether-public-catalog`'s `system_modules` module.
//!
//! `apps/aether-gateway/src/handlers/public/system_modules_helpers/` moved there
//! whole (`capabilities.rs`, `keys_grouped.rs`, `modules.rs`, plus the
//! `module_switch.rs` that used to be `handlers/shared/module_status.rs`). What is
//! left here is the path: `handlers/admin/provider/mod.rs` spells
//! `crate::handlers::public::system_modules_helpers::build_admin_keys_grouped_by_format_payload`,
//! and `handlers/public/mod.rs` re-exports the two status payload builders.
//!
//! A `use`, not a wrapper: every one of these is a `pub` item of the crate, and
//! the three functions are generic over the host, so `&AppState` still resolves.

pub(crate) use aether_public_catalog::system_modules::{
    build_admin_keys_grouped_by_format_payload, build_public_auth_modules_status_payload,
    build_public_user_modules_status_payload,
};
