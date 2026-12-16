//! Public billing surfaces: plan list, the caller's entitlements and the
//! client-config switch payload.
//!
//! It owns no payload vocabulary; plan and entitlement shapes come from the
//! data contracts. No feature and no testkit seam: nothing here has
//! `cfg(test)` behaviour.

#![recursion_limit = "256"]

pub mod billing;
pub mod ccswitch;
pub mod host;

pub use self::host::BillingSurfaceHost;

/// The request context the control plane hands a handler.
///
/// An alias rather than a struct: `aether-gateway-control` owns the shape and the
/// app owns the decision payload, so handlers take the pair already joined.
pub type GatewayPublicRequestContext =
    aether_gateway_control::PublicRequestContext<aether_gateway_control::GatewayControlDecision>;
