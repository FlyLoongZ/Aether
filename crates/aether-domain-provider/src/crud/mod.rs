//! `/api/admin/providers` — the provider CRUD surface.
//!
//! The `providers_manage` route family hands every request to
//! [`routes::maybe_build_local_admin_providers_response`], which tries four
//! groups in order: writes, reads, the delete-task routes, then the pool
//! maintenance routes. Order matters — `create_provider` and `list_providers`
//! share a path and differ only by method, and the delete/pool routes are
//! sub-paths of `update_provider`'s.

pub mod delete_task;
pub mod pool;
pub mod reads;
mod responses;
pub mod routes;
pub mod writes;
