//! The type-level surface of the gateway's admin handlers.
//!
//! The vocabulary every admin handler shares: host handle, request context,
//! route bundle, result types. No behaviour lives here; `apps/aether-gateway`
//! still owns `AppState`, `state.*` calls and `cfg(test)` behaviour. Views are
//! `&`-wrappers, all `Copy`. Result types take the error as a parameter, so this
//! crate names [`aether_contracts::ContractError`], the app `GatewayError`.
//!
//! [`AdminHostCore`] stays narrow: two data-layer handles plus four wallet-batch
//! operations, family capabilities on their own traits. The handle derefs to the host;
//! an inherent impl across the app's type alias is `E0116`, so extensions live on `AppState`.

mod api_error;
mod context;
mod host;
mod route_request;
mod state;

pub use api_error::ApiError;
pub use context::AdminRequestContext;
pub use host::{AdminData, AdminHostCore};
pub use route_request::AdminRouteRequest;
pub use state::{AdminAppState, AdminRouteResponse, AdminRouteResult};

/// The request context the control plane hands a handler.
///
/// `aether-gateway-control` owns the shape and the decision payload.
pub type GatewayPublicRequestContext =
    aether_gateway_control::PublicRequestContext<aether_gateway_control::GatewayControlDecision>;
