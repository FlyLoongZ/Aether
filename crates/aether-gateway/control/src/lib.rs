//! Gateway control-plane contracts and request metadata.
//!
//! Concrete authentication, persistence, and handlers remain adapters. This
//! crate owns the request context passed between those adapters, plus the pure
//! predicates they consult.

pub mod auth_predicates;
pub mod control_pure;
pub mod decision;
pub mod management_token_permissions;
pub mod public;

pub use decision::{
    GatewayAdminPrincipalContext, GatewayControlAuthContext, GatewayControlDecision,
    GatewayCredentialCarrier, GatewayLocalAuthRejection, VerifiedApiKeyHash,
};
pub use public::PublicRequestContext;
