//! Gateway control-plane contracts and request metadata.
//!
//! Concrete authentication, persistence, and handlers remain adapters. This
//! crate owns the request context passed between those adapters, plus the pure
//! predicates they consult.

pub mod admin_gemini_files_paths;
pub mod auth_credentials;
pub mod auth_predicates;
pub mod control_pure;
pub mod decision;
pub mod management_token_permissions;
pub mod public;
pub mod route_classification;

pub use decision::{
    GatewayAdminPrincipalContext, GatewayControlAuthContext, GatewayControlDecision,
    GatewayCredentialCarrier, GatewayLocalAuthRejection, VerifiedApiKeyHash,
};
pub use public::PublicRequestContext;
pub use route_classification::{
    classified, classified_with_request_auth_channel, classify_admin_route,
    classify_ai_public_route, classify_oauth_route, classify_public_support_route, ClassifiedRoute,
};
