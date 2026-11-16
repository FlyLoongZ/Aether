//! The models family's home in the app: the route-family shim and the host impl.
//!
//! `aether-public-catalog` owns the code. `host` holds `impl CatalogHost for
//! AppState`, the single place that says this process is the public catalogue
//! host. The re-exports below keep `support.rs` and `tests/frontdoor/ai.rs` on the
//! paths they already spell; they are `use`s, not wrappers, and the entry point is
//! generic over the host, so `&AppState` still resolves.
//!
//! `filter_eligible_model_rows` is `#[cfg(test)]` here because the app's front-door
//! test is its only reader, while the crate exports it unconditionally: the app's
//! test build compiles the crate as an ordinary dependency, where `cfg(test)` is
//! false.

#[path = "catalog/host.rs"]
mod host;

#[cfg(test)]
pub(crate) use aether_public_catalog::models::filter_eligible_model_rows;
pub(super) use aether_public_catalog::models::{
    build_models_auth_error_response, maybe_build_local_models_response, models_api_format,
};
