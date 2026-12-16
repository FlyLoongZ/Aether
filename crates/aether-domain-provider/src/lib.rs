#![recursion_limit = "256"]
// Axum/HTTP handlers return `Response<Body>` as their error type; boxing it would
// ripple through every route signature for no runtime benefit.
#![allow(clippy::result_large_err)]
//! The admin provider handler family, below the gateway binary.
//!
//! It holds the provider route families (CRUD, models, endpoints and endpoint keys, the pool
//! and Provider Ops surfaces, the OAuth dispatch and the quota probes) and the request bodies
//! they call, with their payload shaping and pure helpers.
//!
//! Every entry point takes `&AdminAppState<'_, H>` where `H: ProviderHost + ?Sized`, and
//! `AdminAppState` derefs to `H`, so `state.<trait method>()` resolves through the deref. The
//! data lane is the named `AdminHostCore` forwards and the runtime lane `state.runtime().<x>()`.
//!
//! The app keeps `impl ProviderHost for AppState`, where `GatewayError` becomes `ContractError`,
//! plus the process-specific bodies and the integration tests that construct `AppState`.
pub mod crud;
// The background provider delete and its mapping preview. `crud::delete_task` is the route
// pair (`DELETE` plus task status); this is the body that route queues.
pub mod delete_task;
// `/api/admin/endpoints/keys/**`, the provider-key routes.
pub mod endpoint_keys;
// `/api/admin/endpoints/**`, the endpoint routes.
pub mod endpoints_admin;
pub mod host;
pub mod models;
// The provider-OAuth dispatch surface, its duplicate/error vocabulary and its protocol
// step. See the module docs for why it is here and not with `oauth_quota`.
pub mod oauth;
// The per-provider quota probes, plus OAuth credential provisioning and the runtime
// endpoint it runs against. The `oauth` module docs say which calls cross and how.
pub mod oauth_quota;
pub mod ops;
pub mod pool;
pub mod pool_admin;
mod pure;
pub mod query;
// The bodies the other families call, the three OAuth ephemeral stores and the family's
// three dispatchers.
pub mod request;
pub mod shared;
pub mod strategy;
pub mod summary;
pub mod write;

pub use self::crud::routes::maybe_build_local_admin_providers_response;
pub use self::host::ProviderHost;
pub use self::models::maybe_build_local_admin_provider_models_response;
