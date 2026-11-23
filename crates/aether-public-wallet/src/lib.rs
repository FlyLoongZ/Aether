//! Public wallet and payment surfaces: balance and usage views, recharge, refunds,
//! redeem codes and the provider callbacks.
//!
//! The `/api/wallet/**` route kinds (balance, today's cost, transactions, the merged
//! flow, recharge options and orders, refunds, redeem) and the `/api/payment/**`
//! callbacks (EPay notify and return, Alipay, WeChat Pay, the Stripe webhook and the
//! generic HMAC callback), plus the balance, checkout and EPay payload builders that
//! `ccswitch`, `dashboard_filters` and `billing` read.
//!
//! The in-process scaffolds sit behind `#[cfg(any(test, feature = "testkit"))]`: the
//! app's unit test build compiles this crate as a dependency, where `cfg(test)` is
//! false, so the feature keeps its front-door wallet suite answering instead of 503.

#![recursion_limit = "256"]

pub mod host;
pub mod payment;
pub mod wallet;

pub use self::host::PublicWalletHost;
/// The "the handler already built the response" error.
/// A re-export, not a second type: the whole tree has one `ApiError`,
/// `aether_public_auth::ApiError`, and `aether_public_auth` re-exports that same type,
/// so handlers on either side of a `resolve_authenticated_local_user` call share it.
pub use aether_public_auth::ApiError;

/// The request context the control plane hands a handler.
/// An alias rather than a struct: `aether-gateway-control` owns the shape and the app
/// owns the decision payload, so handlers take the pair already joined.
pub type GatewayPublicRequestContext =
    aether_gateway_control::PublicRequestContext<aether_gateway_control::GatewayControlDecision>;
