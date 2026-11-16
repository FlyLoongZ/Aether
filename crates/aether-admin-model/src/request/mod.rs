//! The provider-model payload builders.
//!
//! These lived in `apps/aether-gateway/src/handlers/admin/request/models.rs` — an
//! `impl AppState` block, not a route family. Their only callers are the provider
//! family's host impl (eight methods, called as `AppState::<name>(self, …)`) and
//! this family's own routes, so they moved here as free functions and the app kept
//! the forwards.

pub mod models;
