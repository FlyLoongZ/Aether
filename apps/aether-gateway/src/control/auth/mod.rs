// Credential extraction lives in `aether-gateway-control` (it only reads headers,
// the query string, the body and the path). The module name stays a re-export so
// the eleven sibling imports keep their paths.
pub(super) use aether_gateway_control::auth_credentials as credentials;
mod gate;
mod principal;
mod resolution;
use aether_gateway_control::auth_credentials::types;

pub(super) use aether_gateway_control::auth_credentials::resolve_gateway_credential_carrier;
pub(crate) use gate::{
    estimate_execution_plan_cost_upper_bound_usd, execution_plan_balance_capacity_rejection,
    request_model_local_rejection, should_buffer_request_for_local_auth,
    trusted_auth_local_rejection, GatewayLocalAuthRejection,
};
pub(crate) use resolution::{
    refresh_execution_runtime_auth_context_with_snapshot, resolve_local_admin_session_principal,
    GatewayAdminPrincipalContext, GatewayControlAuthContext,
};
pub(super) use resolution::{resolve_control_decision_auth, ControlDecisionAuthResolution};
pub(crate) use types::GatewayCredentialCarrier;
