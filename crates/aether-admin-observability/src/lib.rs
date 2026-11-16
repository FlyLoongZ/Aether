//! The observability handler family, below the gateway binary.
//!
//! The largest self-contained admin family that is almost a leaf: it reads the data
//! layer and the process's caches and writes almost nothing. Nothing here needs the
//! gateway's router, middleware or error type; the family reaches the process only
//! through [`ObservabilityHost`].
//!
//! Entry points take `&AdminAppState<'_, H>` with `H: ObservabilityHost + ?Sized`, so
//! `state.<method>()` resolves through the deref. The `impl ObservabilityHost for
//! AppState` stays in the app, which converts `GatewayError` once at the boundary.

pub mod host;
pub mod monitoring;
pub mod overview;
pub mod stats;
pub mod usage;

mod quota_scope;
mod routes;
mod usage_counter;

pub use self::host::{data_layer_error, ObservabilityHost};
pub use self::quota_scope::{
    resolve_usage_group_provider_names, resolve_usage_user_group_scope, ungrouped_usage_users,
    usage_group_provider_names, UNGROUPED_USAGE_ID,
};
pub use self::routes::maybe_build_local_admin_observability_response;
pub use self::usage_counter::build_admin_usage_counter_health_payload;
