//! Public catalogue and dashboard read surfaces: model listing and the user's
//! usage aggregates.
//!
//! The `/v1/models`, `/v1/models/{id}`, `/v1beta/models` and Responses-family model
//! listings (OpenAI, Claude, Gemini and the Codex remote catalogue) and the four
//! `/api/dashboard/**` reads (stats, daily series, recent requests, provider
//! status).
//!
//! The host is a generic (`state: &H where H: CatalogHost`); data-layer reads are
//! `state.data()` calls and the leaf helpers come from `aether_gateway_handler_support`,
//! `aether_gateway_cache`, `aether_model_fetch` and `aether_ai_formats`. `cfg(test)`
//! behaviour stays on the host, since a dependency never sees `cfg(test)`.

#![recursion_limit = "256"]

pub mod ai_public;
pub mod catalog_helpers;
pub mod dashboard;
pub mod host;
pub mod models;
pub mod system_modules;

pub use self::host::CatalogHost;
/// The "the handler already built the response" error.
/// A re-export, not a second type: the whole tree has one `ApiError`,
/// `aether_public_auth::ApiError`, and `aether_public_auth` re-exports that same type,
/// so handlers on either side of a `resolve_authenticated_local_user` call share it.
pub use aether_public_auth::ApiError;

/// The request context the control plane hands a handler.
/// An alias rather than a struct: `aether-gateway-control` owns the shape and the app
/// owns the decision payload, so handlers take the pair already joined.
pub type GatewayPublicRequestContext =
    aether_gateway_control::PublicRequestContext<aether_gateway_control::GatewayControlDecision>;
