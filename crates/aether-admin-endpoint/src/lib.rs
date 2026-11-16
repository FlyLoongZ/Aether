//! Admin endpoint family: key health, RPM state and health summary views.
//!
//! Extracted from `apps/aether-gateway/src/handlers/admin/endpoint/` (1,242
//! lines across 8 files) plus `handlers/admin/request/endpoint.rs` (65 lines of
//! `impl AppState` forwards whose only callers were those 8 files). The family
//! keeps its own host trait ([`host`]) because "what this process can do" is not
//! shared with any other family; see [`host`] for the method-by-method argument.
//!
//! # What the family is
//!
//! `/api/admin/endpoints/**` — four prefixes, one dispatcher
//! ([`maybe_build_local_admin_endpoints_response`]):
//!
//! | prefix | owner | content |
//! | --- | --- | --- |
//! | `/api/admin/endpoints/health/**` | this crate, `health` | summary, one key, two recovery forms, five health views, api-format status |
//! | `/api/admin/endpoints/rpm/**` | this crate, `rpm` | one key's current RPM, and the reset that zeroes it |
//! | `/api/admin/endpoints/keys/**` | `aether-admin-provider` | the provider-key routes |
//! | `/api/admin/endpoints/**` | `aether-admin-provider` | the endpoint routes |
//!
//! The last two are a hand-off, not a re-implementation: the provider crate moved
//! both directories in its wave 5, and this family's dispatcher simply tries them
//! after its own prefixes. That is the whole reason [`EndpointHost`] requires
//! `ProviderHost` — see [`host`].
//!
//! # Where the app's 1,307 lines went
//!
//! | app file | lines | now |
//! | --- | --- | --- |
//! | `endpoint/health.rs` | 315 | `health` |
//! | `endpoint/health_builders/keys.rs` | 408 | `health_builders::keys` — the six builders below |
//! | `endpoint/health_builders/status.rs` | 326 | `health_builders::status` — the six builders below |
//! | `endpoint/rpm.rs` | 94 | `rpm` |
//! | `endpoint/routes.rs` | 48 | `routes` |
//! | `endpoint/extractors.rs` | 29 | `extractors` |
//! | `endpoint/health_builders/mod.rs` | 9 | `health_builders` |
//! | `endpoint/mod.rs` | 13 | this file's re-exports + the app's shim |
//! | `request/endpoint.rs` | 65 | **deleted** — six forwards, six call sites, all inside the files above |
//!
//! The 65-line `impl AppState` block is the only net deletion, and it deletes
//! itself: those methods existed so `handlers/admin/endpoint/**` could spell
//! `state.build_admin_key_health_payload(..)` through `AdminAppState`'s deref.
//! Once the bodies are crate functions the routes call them directly, and the
//! forwards have no caller left.
//!
//! # The two things this family reads that it does not own
//!
//! 1. **The four public health-monitor views.** `health/api-formats`,
//!    `health/models`, `health/providers` and `health/related` render payloads
//!    built by `apps/aether-gateway/src/handlers/public/catalog_helpers.rs`, the
//!    *public* catalogue's module. Four [`EndpointHost`] methods, because two
//!    copies would let the console and the public site disagree about the same
//!    window. The two option structs and the relation enum they take are mirrored
//!    in [`options`].
//! 2. **The public health timeline.** `api_format_display_name`,
//!    `build_public_health_timeline` and `build_public_health_timeline_details` —
//!    pure functions over `PublicHealthTimelineBucket` — are *copied* into the
//!    private `public_views` module rather than crossing as capabilities: a port
//!    whose only implementation is a pure function is not a port.
//!
//! Both are blocked on the same module. `catalog_helpers.rs` is `pub(crate)` and
//! lives in the binary, so this wave can neither import it nor move it; the
//! eventual home for all of it is `aether-gateway-data`, next to the read models
//! those payloads project. `options.rs` and `public_views.rs` carry the note.
//!
//! # How a handler reaches the host
//!
//! Every entry point takes `&AdminAppState<'_, H>` where `H: EndpointHost + ?Sized`.
//! `AdminAppState` derefs to `H`, so `state.<capability>()` resolves through the
//! deref and the spelled name did not change. The *structural* accesses are the
//! ones that did: `state.has_provider_catalog_data_reader()` became
//! `state.data().has_provider_catalog_reader()`, and the four envelope-opening
//! catalogue reads resolve on `ProviderHost` instead.
//!
//! # Errors
//!
//! [`aether_contracts::ContractError`] throughout — the app converts once at its
//! boundary. There is no `DataLayerError → ContractError` conversion point in
//! this family (see `Cargo.toml`): every data-layer read is flattened to
//! `Option`, because "the layer is not configured" and "the layer failed" are the
//! same `503` to this route surface.

#![recursion_limit = "256"]

mod extractors;
mod health;
mod health_builders;
pub mod host;
pub mod options;
mod public_views;
mod routes;
mod rpm;

pub use self::health_builders::{
    build_admin_endpoint_health_status_payload, build_admin_health_summary_payload,
    build_admin_key_health_payload, build_admin_key_rpm_payload, recover_admin_key_health,
    recover_all_admin_key_health,
};
pub use self::host::EndpointHost;
pub use self::options::{
    ApiFormatHealthMonitorOptions, HealthMonitorRelationDimension, ModelHealthMonitorOptions,
};
pub use self::routes::maybe_build_local_admin_endpoints_response;
