//! Public catalogue and dashboard read surfaces: model listing and the user's
//! usage aggregates.
//!
//! `apps/aether-gateway/src/handlers/public/support/{models.rs,models/*.rs,
//! dashboard.rs,dashboard_filters.rs}` moved out of the binary whole — every
//! function body is the app's, byte for byte, with four kinds of spelling
//! change:
//!
//! - `state: &AppState` became `state: &H where H: CatalogHost`, so every
//!   existing app call site keeps its spelling;
//! - `state.<method>()` became the port that already answers it
//!   (`state.data().<x>()`, `BillingHost::find_wallet`,
//!   `BillingHost::list_provider_catalog_providers`,
//!   `state.dashboard_response_cache()`, `state.spawn_codex_catalog_refresh`);
//! - `crate::control::<x>`, `crate::handlers::shared::<x>`, `crate::cache::<x>`
//!   and `crate::model_fetch::<x>` became the leaf they were forwarding to
//!   (`aether_gateway_handler_support`, `aether_gateway_cache`,
//!   `aether_model_fetch`, `aether_ai_formats`, `aether_public_auth`);
//! - `pub(super)` on the two entry points became `pub`, and the three names
//!   `support.rs` reads through the app shim became `pub` re-exports.
//!
//! The directory shape is the app's: [`models`] holds the route switch plus the
//! payload builders and the authorization filters it shares, and [`dashboard`]
//! holds the route-kind switch plus `dashboard_filters` behind its `#[path]`
//! declaration.
//!
//! # What this family is
//!
//! The `/v1/models`, `/v1/models/{id}`, `/v1beta/models` and Responses-family
//! `models` listings (OpenAI, Claude, Gemini and the Codex remote catalogue)
//! and the four `/api/dashboard/**` read endpoints (stats, daily series, recent
//! requests, provider status).
//!
//! # What stayed in the app
//!
//! * [`CatalogHost`]'s implementation, plus the family's `AppState` tests:
//!   `support/catalog/host.rs`.
//! * The two shims that keep `support.rs` resolving its old paths:
//!   `support/models.rs` and `support/dashboard.rs`.
//!
//! # The `cfg(test)` decisions
//!
//! Two, and both are the host's answer rather than the crate's:
//!
//! * `has_auth_user_data_reader` — `AppState` short-circuits its own test build
//!   to `auth_user_store`, and the recent-requests handler uses the predicate to
//!   decide whether to fall back to the audit row's stale `username`. A crate
//!   compiled as a dependency never sees `cfg(test)`, so the predicate has to be
//!   a port.
//! * the Codex catalogue — `CodexCatalogRuntime::codex_catalog_timings` is the
//!   app's `#[cfg(test)]` compressed timing table, and the background refresh has
//!   to be spawned from a `'static` handle, which is `spawn_codex_catalog_refresh`.
//!
//! `MODELS_ROUTE_READ_TIMEOUT` keeps its `#[cfg(test)]` arm for the crate's own
//! test build; the app's test build now gets the five-second production value
//! (no app test depends on the one-second one — every read it wraps answers from
//! an in-memory repository).

#![recursion_limit = "256"]

pub mod dashboard;
pub mod host;
pub mod models;

pub use self::host::CatalogHost;
/// The "the handler already built the response" error.
///
/// Re-exported from `aether-public-auth` rather than copied: the two crates are
/// on both sides of every `resolve_authenticated_local_user` call, and two
/// `ApiError` types would not convert into each other.
pub use aether_public_auth::ApiError;

/// The request context the control plane hands a handler.
///
/// An alias rather than a struct: `aether-gateway-control` owns the shape and the
/// app owns the decision payload, so every handler here takes the pair already
/// joined. Same alias as `handler_support::GatewayPublicRequestContext`.
pub type GatewayPublicRequestContext =
    aether_gateway_control::PublicRequestContext<aether_gateway_control::GatewayControlDecision>;
