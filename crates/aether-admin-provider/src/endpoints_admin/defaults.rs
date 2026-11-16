//! `GET /api/admin/endpoints/defaults/{api_format}/body-rules` — the console's
//! "fill in the defaults" button.
//!
//! Stateless: it reads no catalogue and no process state (hence the unused `state`
//! parameter), and the `?provider_type=` it accepts is passed to the defaults lookup
//! rather than consulted here.
//!
//! `admin_default_body_rules_for_signature` is a second copy of the app's function:
//! importing the private one in `write::provider::endpoint` would widen that module
//! for a single call site. It normalizes the signature through
//! `aether_ai_formats::admin_endpoint`, then ignores `provider_type` and answers no
//! rules.

use super::extractors::admin_default_body_rules_api_format;
use crate::host::ProviderHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::handler_values::query_param_value;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// The default body rules a new endpoint of this format starts with.
fn admin_default_body_rules_for_signature(
    api_format: &str,
    provider_type: Option<&str>,
) -> Option<(String, Vec<serde_json::Value>)> {
    let normalized_api_format =
        aether_ai_formats::admin_endpoint::normalize_admin_endpoint_signature(api_format)?
            .to_string();
    let _ = provider_type;
    Some((normalized_api_format, Vec::new()))
}

pub(super) async fn maybe_handle<H: ProviderHost + ?Sized>(
    _state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    _request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() != Some("endpoints_manage")
        || decision.route_kind.as_deref() != Some("default_body_rules")
        || !request_context
            .path()
            .starts_with("/api/admin/endpoints/defaults/")
        || !request_context.path().ends_with("/body-rules")
    {
        return Ok(None);
    }

    let Some(api_format) = admin_default_body_rules_api_format(request_context.path()) else {
        return Ok(Some(
            (
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": "无效的 api_format" })),
            )
                .into_response(),
        ));
    };
    let provider_type = query_param_value(request_context.query_string(), "provider_type");

    Ok(Some(
        match admin_default_body_rules_for_signature(&api_format, provider_type.as_deref()) {
            Some((normalized_api_format, body_rules)) => Json(json!({
                "api_format": normalized_api_format,
                "body_rules": body_rules,
            }))
            .into_response(),
            None => (
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": format!("无效的 api_format: {api_format}") })),
            )
                .into_response(),
        },
    ))
}
