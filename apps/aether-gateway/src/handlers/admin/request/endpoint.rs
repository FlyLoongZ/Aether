//! Emptied: the six `impl AppState` forwards that used to live here.
//!
//! `build_admin_health_summary_payload`, `build_admin_key_health_payload`,
//! `build_admin_key_rpm_payload`, `build_admin_endpoint_health_status_payload`,
//! `recover_admin_key_health` and `recover_all_admin_key_health` were one-line
//! forwards that made the bodies in `handlers/admin/endpoint/health_builders/`
//! reachable as `state.<name>(..)` through `AdminAppState`'s deref. Those six
//! call sites were the only ones, and they are in the files that moved to
//! `aether-admin-endpoint`; the crate's routes call the functions directly now, so
//! the forwards had no caller left and were deleted with them.
//!
//! The module itself has to stay: `handlers/admin/request/mod.rs` declares
//! `mod endpoint;` and that file belongs to another wave.
//!
//! The one name from that block that is still spelled outside the family —
//! `build_admin_endpoint_health_status_payload`, which `crate::admin_api` and the
//! `/users/me` dashboard call — is re-exported by
//! `handlers/admin/endpoint/mod.rs` as a crate function, not as an `AppState`
//! method: nothing in this process ever needed it on the handle.
