//! Control-route resolution: the imperative shell around route classification.
//!
//! Path and shape classification itself is pure and lives in
//! `aether_gateway_control::route_classification`. What remains here are the two
//! steps that need host state:
//!
//! * `resolve_control_route` attaches the query string, loads the
//!   model-directive policy snapshot for AI-public routes, and resolves the
//!   authentication context.
//! * `classify_control_route` composes the four classifiers and then reads the
//!   gateway credential carrier out of the request headers.

use axum::http::Uri;

use crate::{AppState, GatewayError};

use super::auth::{
    resolve_control_decision_auth, resolve_gateway_credential_carrier,
    ControlDecisionAuthResolution,
};

pub(super) use aether_gateway_control::control_pure::detect_public_models_auth_signature;

// The four `classify_*` entry points `classify_control_route` calls, re-exported
// so the rest of `control/` keeps naming them through this module.
pub(super) use aether_gateway_control::route_classification::{
    classify_admin_route, classify_ai_public_route, classify_oauth_route,
    classify_public_support_route,
};
pub(crate) use aether_gateway_control::GatewayControlDecision;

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

    let classified =
        classify_public_support_route(method, &normalized_path, &public_models_auth_signature)
            .or_else(|| classify_oauth_route(method, &normalized_path))
            .or_else(|| classify_admin_route(method, &normalized_path))
            .or_else(|| classify_ai_public_route(method, &normalized_path, uri.query(), headers))?;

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
