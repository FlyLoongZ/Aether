//! Admin model family: global models, provider model routing, external model cache.
//!
//! Everything an operator does to the *model* layer rather than to a provider or a
//! user: the global models and their CRUD pages, the routing preview and the
//! assign-to-providers batch, the external models catalogue behind a TTL'd runtime
//! KV cache, and the provider-model payload builders.
//!
//! [`shared::patch`] is a deliberate copy of the admin tree's PATCH-presence vocabulary, which
//! has no leaf-crate home yet. Two look-alikes are not copies:
//! `resolve_admin_global_model_by_id_or_err` exists twice because its two callers render the
//! data-layer error differently, and one hides it behind a generic message.

#![recursion_limit = "256"]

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
