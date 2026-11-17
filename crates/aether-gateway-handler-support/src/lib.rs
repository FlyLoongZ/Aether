//! Shared helpers behind the gateway's HTTP handlers.
//!
//! The handler-facing vocabulary several handlers must agree on, with no access
//! to the gateway's state: provider-key presentation ([`catalog`]), direct
//! payment calls ([`payment_direct`]), response shape ([`admin_proxy`],
//! [`public_support`], [`internal_metadata`]), request shape
//! ([`request_utils`], [`stateless_policy`]) and the pool-score row a key is
//! ranked by ([`pool_scores`]).
//!
//! Two rules keep the boundary honest. No `AppState`: the host implements
//! [`ports::PaymentDirectHost`], `SecretKeyRing` and `SystemConfigSource`, errors
//! are [`aether_contracts::ContractError`]. Leaf dependencies only: no
//! `aether-gateway-data`, `aether-notification` or `handlers::admin` here.

pub mod admin_audit;
pub mod admin_proxy;
pub mod api_keys;
pub mod catalog;
pub mod email_templates;
pub mod external_models;
pub mod internal_metadata;
pub mod management_tokens;
pub mod multipart;
pub mod normalize;
pub mod oauth_local_refresh;
pub mod payment_currency;
pub mod payment_direct;
pub mod payment_gateway_config;
pub mod pool_scores;
pub mod ports;
pub mod provider_key_auth;
pub mod public_support;
pub mod request_utils;
pub mod response_finalize;
pub mod stateless_policy;

/// The request context the control plane hands a handler.
///
/// An alias, not a struct: `aether-gateway-control` owns the shape and the app
/// owns the decision payload, so helpers take the pair already joined.
pub type GatewayPublicRequestContext =
    aether_gateway_control::PublicRequestContext<aether_gateway_control::GatewayControlDecision>;
