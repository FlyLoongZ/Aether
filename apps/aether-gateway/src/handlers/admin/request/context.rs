//! The admin request context now lives in `aether-admin-api`.
//!
//! Kept as a module so the two `use` paths that existed before the move still
//! resolve: `crate::handlers::admin::request::AdminRequestContext` (through
//! `mod.rs`) and `crate::handlers::admin::request::context::AdminRequestContext`.

pub(crate) use aether_admin_api::AdminRequestContext;
