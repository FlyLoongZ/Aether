//! `/api/admin/providers/{id}/models` — a shim over `aether_admin_provider::models`.
//!
//! The nine handlers and their `provider_models_manage` dispatcher now live in
//! the crate. This module is one re-export, kept because the private `mod models;`
//! in `provider/mod.rs` is what `provider/routes.rs` names:
//!
//! ```ignore
//! models::maybe_build_local_admin_provider_models_response(&request.state(), …).await?
//! ```
//!
//! `request.state()` is `AdminAppState<'_, AppState>`, so the crate's `H`
//! parameter is inferred from it; the `?` converts `ContractError` through the
//! app's `From` impl.
