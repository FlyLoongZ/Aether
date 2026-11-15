//! Route classification: the pure path and shape classifiers.
//!
//! Every function here maps request metadata (method, normalized path, query
//! string, headers) to a [`ClassifiedRoute`] and nothing else: no `async`, no
//! `AppState`, no credential resolution, no policy snapshot. Those steps stay in
//! the binary, the imperative shell around this core. The binary keeps
//! `resolve_control_route` (policy snapshot plus credential carrier) and
//! `classify_control_route` (their composition), the two steps needing host state.
//!
//! Ordering matters: public support first, then OAuth, then the admin surface,
//! then the AI public surface. Each classifier is total over the paths it owns and
//! returns `None` otherwise, so the first match wins.

use aether_ai_formats::{ApiOperation, ClientSurface};

use crate::GatewayControlDecision;

mod admin;
mod ai;
mod oauth;
mod public_support;

pub use admin::classify_admin_route;
pub use ai::classify_ai_public_route;
pub use oauth::classify_oauth_route;
pub use public_support::classify_public_support_route;

/// A route recognized by the classifiers, before host state is consulted.
/// The fields are the control-decision dimensions path shape determines; the
/// binary fills in credential carrier, auth context, admin principal and model
/// directive policy after authentication.
#[derive(Debug, Clone)]
pub struct ClassifiedRoute {
    route_class: &'static str,
    route_family: &'static str,
    route_kind: &'static str,
    request_auth_channel: Option<&'static str>,
    client_surface: Option<ClientSurface>,
    api_operation: Option<ApiOperation>,
    auth_endpoint_signature: String,
    execution_runtime_candidate: bool,
}

pub fn classified(
    route_class: &'static str,
    route_family: &'static str,
    route_kind: &'static str,
    auth_endpoint_signature: impl Into<String>,
    execution_runtime_candidate: bool,
) -> ClassifiedRoute {
    ClassifiedRoute {
        route_class,
        route_family,
        route_kind,
        request_auth_channel: None,
        client_surface: None,
        api_operation: None,
        auth_endpoint_signature: auth_endpoint_signature.into(),
        execution_runtime_candidate,
    }
}

pub fn classified_with_request_auth_channel(
    route_class: &'static str,
    route_family: &'static str,
    route_kind: &'static str,
    request_auth_channel: &'static str,
    auth_endpoint_signature: impl Into<String>,
    execution_runtime_candidate: bool,
) -> ClassifiedRoute {
    ClassifiedRoute {
        route_class,
        route_family,
        route_kind,
        request_auth_channel: Some(request_auth_channel),
        client_surface: None,
        api_operation: None,
        auth_endpoint_signature: auth_endpoint_signature.into(),
        execution_runtime_candidate,
    }
}

impl ClassifiedRoute {
    pub fn with_client_surface(mut self, client_surface: ClientSurface) -> Self {
        self.client_surface = Some(client_surface);
        self
    }

    pub fn with_api_operation(mut self, api_operation: ApiOperation) -> Self {
        self.api_operation = Some(api_operation);
        self
    }
}

impl ClassifiedRoute {
    /// Lower a classified route into a control decision.
    ///
    /// `public_path` is passed in because the caller owns path normalization
    /// (the binary prefixes a missing leading slash before classifying).
    pub fn into_decision(self, public_path: String) -> GatewayControlDecision {
        GatewayControlDecision {
            public_path,
            public_query_string: None,
            route_class: Some(self.route_class.to_string()),
            route_family: Some(self.route_family.to_string()),
            route_kind: Some(self.route_kind.to_string()),
            client_surface: self.client_surface,
            api_operation: self.api_operation,
            gateway_credential_carrier: None,
            request_auth_channel: self.request_auth_channel.map(str::to_string),
            auth_endpoint_signature: Some(self.auth_endpoint_signature),
            execution_runtime_candidate: self.execution_runtime_candidate,
            auth_context: None,
            admin_principal: None,
            local_auth_rejection: None,
            model_directive_policy: Default::default(),
        }
    }
}
