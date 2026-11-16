//! Role names and the admin-console policy built on them now live in
//! `aether-admin-users`.
//!
//! `roles` is 56 lines of string comparison with no host dependency, and the
//! user-management family is its heaviest consumer (18 of this app's 44 call
//! sites). Moving it — rather than copying the three role literals down — keeps
//! one definition of "may access the admin console": a second copy is how
//! `audit_admin` silently becomes a full admin on one of the two paths.
//!
//! The module stays declared in `lib.rs` so every `crate::roles::…` call site
//! keeps working unchanged. Its two unit tests moved with it
//! (`aether_admin_users::roles::tests`).

pub(crate) use aether_admin_users::roles::{
    can_access_admin_console, can_write_admin_console, is_audit_admin_role, is_full_admin_role,
    normalize_assignable_user_role,
};
