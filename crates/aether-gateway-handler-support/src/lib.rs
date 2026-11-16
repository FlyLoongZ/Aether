//! Shared helpers behind the gateway's HTTP handlers.
//!
//! This is the second half of what used to be
//! `apps/aether-gateway/src/handlers/shared/`. The first half — config reads and
//! the stored-secret envelope stack — is `aether-system-config`. What is left
//! over is the handler-facing vocabulary that several handlers have to agree on
//! and that has nothing to do with the gateway's state:
//!
//! - **Provider-key presentation.** [`catalog`] turns a stored catalog key into
//!   the status/quota/oauth snapshot the admin UI renders. It is a pure function
//!   of the stored row plus, for the masking paths, one credential open.
//! - **Direct payment gateways.** [`payment_direct`] speaks Alipay, WeChat Pay
//!   and Stripe directly: signed checkout creation, notify verification, close
//!   and refund. It reads two things from its host ([`ports::PaymentDirectHost`])
//!   and everything else is request/response shape.
//! - **Response shape.** [`admin_proxy`], [`public_support`] and
//!   [`internal_metadata`] decide what an operator-facing error body, a public
//!   support "no handler here" body and an internal-metadata header may
//!   contain. [`response_finalize`] is the one place a response actually leaves
//!   through: it writes the control headers, the access log line and, via
//!   [`admin_audit`], the admin audit event from the same decision.
//! - **Request shape.** [`request_utils`] answers which requests must be
//!   buffered before a handler runs, and [`stateless_policy`] owns the wording of
//!   the two lanes that reject server-side state.
//! - **Admin surface helpers.** [`management_tokens`], [`email_templates`],
//!   [`api_keys`], [`external_models`], [`payment_gateway_config`],
//!   [`payment_currency`], [`normalize`] and [`multipart`] are the value-level
//!   pieces those handlers keep re-deriving.
//!
//! Two rules keep the boundary honest:
//!
//! - **No `AppState`.** The host answers [`ports::PaymentDirectHost`] and
//!   `aether_system_config::ports::SecretKeyRing` /
//!   `aether_system_config::ports::SystemConfigSource`; the app implements them
//!   once in `handlers/shared/mod.rs`. Errors are
//!   [`aether_contracts::ContractError`].
//! - **Leaf dependencies only.** Nothing here may name `aether-gateway-data`,
//!   `aether-notification`, or a `crate::handlers::admin::*` module: those either
//!   depend on the gateway or are the gateway itself, and this crate sits below
//!   it.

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
pub mod payment_currency;
pub mod payment_direct;
pub mod payment_gateway_config;
pub mod ports;
pub mod provider_key_auth;
pub mod public_support;
pub mod request_utils;
pub mod response_finalize;
pub mod stateless_policy;

/// The request context the control plane hands a handler.
///
/// An alias rather than a struct: `aether-gateway-control` owns the shape and
/// the app owns the decision payload, so every helper here takes the pair
/// already joined.
pub type GatewayPublicRequestContext =
    aether_gateway_control::PublicRequestContext<aether_gateway_control::GatewayControlDecision>;
