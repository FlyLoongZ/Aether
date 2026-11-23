//! Admin endpoint family: key health, RPM state and health summary views.
//!
//! One dispatcher ([`maybe_build_local_admin_endpoints_response`]) over four
//! prefixes under `/api/admin/endpoints/`: `health/**` and `rpm/**` are served
//! here, `keys/**` and the endpoint routes go to `aether-domain-provider`.
//! That hand-off is why [`EndpointHost`] requires `ProviderHost`: that crate owns
//! those routes, and a second answer to "which keys exist" is what we avoid.
//! The four health-monitor views render payloads the *public* catalogue builds, so
//! they are host methods; a copy would let the console and the public site disagree
//! about the same window. Errors are [`aether_contracts::ContractError`]; data-layer
//! reads flatten to `Option`, since "not configured" and "failed" are both `503`.

#![recursion_limit = "256"]

mod extractors;
mod health;
mod health_builders;
pub mod host;
mod routes;
mod rpm;

pub use self::health_builders::{
    build_admin_endpoint_health_status_payload, build_admin_health_summary_payload,
    build_admin_key_health_payload, build_admin_key_rpm_payload, recover_admin_key_health,
    recover_all_admin_key_health,
};
pub use self::host::EndpointHost;
pub use self::routes::maybe_build_local_admin_endpoints_response;
// Re-exported from `aether_gateway_data::health_options`, the layer that owns them;
// the console and the public catalogue pass the same types, so nothing converts.
pub use aether_gateway_data::health_options::{
    ApiFormatHealthMonitorOptions, HealthMonitorRelationDimension, ModelHealthMonitorOptions,
};
