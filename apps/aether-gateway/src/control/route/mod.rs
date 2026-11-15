use axum::http::Uri;

use crate::ai_serving::{ApiOperation, ClientSurface};
use crate::{AppState, GatewayError};

mod admin;
mod ai;
mod oauth;
mod public_support;

use super::auth::{
    resolve_control_decision_auth, resolve_gateway_credential_carrier,
    ControlDecisionAuthResolution,
};

pub(super) use aether_gateway_control::control_pure::{
    detect_claude_client_surface, detect_public_models_auth_signature, is_gemini_models_route,
    is_gemini_operation_route,
};
pub(crate) use aether_gateway_control::GatewayControlDecision;

#[derive(Debug, Clone)]
pub(super) struct ClassifiedRoute {
    route_class: &'static str,
    route_family: &'static str,
    route_kind: &'static str,
    request_auth_channel: Option<&'static str>,
    client_surface: Option<ClientSurface>,
    api_operation: Option<ApiOperation>,
    auth_endpoint_signature: String,
    execution_runtime_candidate: bool,
}

pub(super) fn classified(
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

pub(super) fn classified_with_request_auth_channel(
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
    pub(super) fn with_client_surface(mut self, client_surface: ClientSurface) -> Self {
        self.client_surface = Some(client_surface);
        self
    }

    pub(super) fn with_api_operation(mut self, api_operation: ApiOperation) -> Self {
        self.api_operation = Some(api_operation);
        self
    }
}

impl ClassifiedRoute {
    fn into_decision(self, public_path: String) -> GatewayControlDecision {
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

pub(crate) async fn resolve_control_route(
    state: &AppState,
    method: &http::Method,
    uri: &Uri,
    headers: &http::HeaderMap,
    trace_id: &str,
) -> Result<Option<GatewayControlDecision>, GatewayError> {
    let Some(mut decision) = classify_control_route(method, uri, headers) else {
        return Ok(None);
    };
    decision.public_query_string = uri.query().map(ToOwned::to_owned);
    if decision.route_class.as_deref() == Some("ai_public") {
        decision.model_directive_policy =
            crate::system_features::load_model_directive_policy_snapshot(state).await;
    }

    match resolve_control_decision_auth(state, headers, uri, trace_id, decision).await? {
        ControlDecisionAuthResolution::Resolved(decision) => Ok(Some(decision)),
    }
}

pub(crate) fn classify_control_route(
    method: &http::Method,
    uri: &Uri,
    headers: &http::HeaderMap,
) -> Option<GatewayControlDecision> {
    let path = uri.path();
    let normalized_path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };

    let public_models_auth_signature = detect_public_models_auth_signature(uri, headers);

    let classified = public_support::classify_public_support_route(
        method,
        &normalized_path,
        &public_models_auth_signature,
    )
    .or_else(|| oauth::classify_oauth_route(method, &normalized_path))
    .or_else(|| admin::classify_admin_route(method, &normalized_path))
    .or_else(|| ai::classify_ai_public_route(method, &normalized_path, uri.query(), headers))?;

    let mut decision = classified.into_decision(normalized_path);
    if let Some(signature) = decision.auth_endpoint_signature.as_deref() {
        decision.gateway_credential_carrier =
            resolve_gateway_credential_carrier(headers, uri, signature);
    }
    if decision.route_family.as_deref() == Some("claude") {
        if let Some(carrier) = decision.gateway_credential_carrier {
            decision.request_auth_channel = Some(carrier.request_auth_channel().to_string());
        }
    }
    Some(decision)
}
