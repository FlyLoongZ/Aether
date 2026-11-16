//! Public-surface route classification policies.
//!
//! Both halves have moved below the app: the buffered-body predicate stays with
//! the control-decision vocabulary, and the "no local handler" body now lives
//! next to the admin proxy's identical one in
//! [`aether_gateway_handler_support::public_support`]. What is left here is the
//! re-export that keeps `crate::control::public_support_policy::*` resolving for
//! the call sites in `handlers::public::support` and the proxy.

// `ai_public_local_requires_buffered_body` is a pure predicate over the control
// decision, so it lives with the decision vocabulary instead of here.
pub(crate) use aether_gateway_control::control_pure::ai_public_local_requires_buffered_body;
pub(crate) use aether_gateway_handler_support::public_support::build_unhandled_public_support_response;
