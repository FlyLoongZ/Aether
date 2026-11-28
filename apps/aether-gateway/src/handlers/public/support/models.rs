//! The models family's home in the app: the route-family shim and the host impl.
//!
//! `aether-public-catalog` owns the code. `host` holds `impl CatalogHost for
//! AppState`, the single place that says this process is the public catalogue
//! host. The re-exports below keep `support.rs` on the paths it already spells;
//! they are `use`s, not wrappers, and the entry point is generic over the host, so
//! `&AppState` still resolves.

#[path = "catalog/host.rs"]
mod host;

pub(super) use aether_public_catalog::models::{
    build_models_auth_error_response, maybe_build_local_models_response, models_api_format,
};
