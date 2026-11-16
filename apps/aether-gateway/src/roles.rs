//! Role names and the admin-console policy built on them live in
//! `aether-admin-users`.
//!
//! A single definition of "may access the admin console" matters: a second copy is
//! how `audit_admin` silently becomes a full admin on one of the two paths.
//!
//! The module stays declared in `lib.rs` so every `crate::roles::…` call site keeps
//! working unchanged.

pub(crate) use aether_admin_users::roles::{
    can_access_admin_console, can_write_admin_console, is_full_admin_role,
};
