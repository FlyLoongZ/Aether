//! Admin model family: global models, provider model routing, external model cache.
//!
//! Everything an operator does to the *model* layer rather than to a provider or a
//! user: the global models and their CRUD pages, the routing preview and the
//! assign-to-providers batch, the external models catalogue behind a TTL'd runtime
//! KV cache, and the provider-model payload builders.
//!
//! The PATCH-presence vocabulary behind these payloads is `aether-domain-provider`'s: this crate
//! imports it rather than keeping a second copy. One look-alike is not a copy:
//! `resolve_admin_global_model_by_id_or_err` exists twice because its two callers render the
//! data-layer error differently, and one hides it behind a generic message.

#![recursion_limit = "256"]
// Admin route handlers return `Response<Body>` as their error type; boxing it would
// ripple through every route signature for no runtime benefit.
#![allow(clippy::result_large_err)]

pub mod catalog_routes;
pub mod external_cache;
pub mod global;
pub mod global_models;
pub mod host;
pub mod payloads;
pub mod request;
pub mod routes;
pub mod routing;
pub mod shared;
pub mod write;
