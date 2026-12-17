//! `/api/admin/providers` — the provider CRUD surface.
//!
//! The `providers_manage` route family hands every request to
//! [`routes::maybe_build_local_admin_providers_response`], which tries three
//! groups in order: writes, reads, then the delete-task routes. Order matters —
//! `create_provider` and `list_providers` share a path and differ only by
//! method, and the delete route is a sub-path of `update_provider`'s.

pub mod delete_task;
pub mod reads;
mod responses;
pub mod routes;
pub mod writes;
