//! Public billing surfaces: plan purchase checkout and the client-config switch payload.
//!
//! The `/api/billing/**` route kinds (plan list, the caller's entitlements, plan
//! checkout for both EPay and the three direct gateways) plus `/api/ccswitch/usage`,
//! the single-line usage header the client-config switcher renders.
//!
//! It owns no payload vocabulary: the plan, order and entitlement shapes are private,
//! and the pieces it composes (EPay config and checkout URL, direct checkout adapters,
//! the stored-gateway-response projection, the balance and usage builders) are
//! `aether-public-wallet`'s. No feature and no testkit seam: nothing here has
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
