//! Candidate planning for the public OpenAI Realtime WebSocket transport.

use axum::http::{HeaderValue, Method};
use serde_json::json;

use crate::ai_serving::{
    build_standard_stream_plan_from_decision, maybe_build_stream_decision_payload,
    AiExecutionDecision,
};
#[cfg(test)]
pub(crate) use crate::control::GatewayControlDecision;
use crate::{AppState, GatewayError};
use aether_http::request_headers::request_origin_from_headers_and_remote_addr;
use aether_privacy::RedactionSessionSlot;

pub(super) struct PlannedRealtimeCandidate {
    pub(super) execution: AiExecutionDecision,
    pub(super) admission_plan: aether_contracts::ExecutionPlan,
    pub(super) provider_id: String,
    pub(super) endpoint_id: String,
    pub(super) key_id: String,
    pub(super) provider_model: String,
    pub(super) lease: RealtimeLeaseGuard,
}

pub(super) struct RealtimeLeaseGuard;

impl RealtimeLeaseGuard {
    fn new(_state: &AppState, _decision: &AiExecutionDecision) -> Self {
        Self
    }

    pub(super) fn is_healthy(&self) -> bool {
        true
    }

    pub(super) async fn release(self) {}
}

pub(super) async fn plan_realtime_candidate(
    state: &AppState,
    context: &crate::handlers::proxy::websocket::ingress::WebSocketRequestContext,
    client_model: &str,
) -> Result<Option<PlannedRealtimeCandidate>, GatewayError> {
    let parts = realtime_planning_parts(context);
    let body = json!({"model": client_model});
    let Some(execution) = maybe_build_stream_decision_payload(
        state,
        &parts,
        context.trace_id.as_str(),
        &context.decision,
        &body,
        None,
    )
    .await?
    else {
        return Ok(None);
    };
    if execution
        .provider_api_format
        .as_deref()
        .map(crate::ai_serving::normalize_api_format_alias)
        .as_deref()
        != Some("openai:realtime")
    {
        return Ok(None);
    }

    let lease = RealtimeLeaseGuard::new(state, &execution);
    let Some(attempt) =
        build_standard_stream_plan_from_decision(&parts, &body, execution.clone(), false)?
    else {
        lease.release().await;
        return Ok(None);
    };
    let provider_id = execution.provider_id.clone().unwrap_or_default();
    let endpoint_id = execution.endpoint_id.clone().unwrap_or_default();
    let key_id = execution.key_id.clone().unwrap_or_default();
    let provider_model = execution
        .mapped_model
        .clone()
        .or_else(|| execution.model_name.clone())
        .unwrap_or_default();
    if provider_id.is_empty()
        || endpoint_id.is_empty()
        || key_id.is_empty()
        || provider_model.trim().is_empty()
        || execution.upstream_url.as_deref().is_none_or(str::is_empty)
    {
        lease.release().await;
        return Ok(None);
    }

    Ok(Some(PlannedRealtimeCandidate {
        execution,
        admission_plan: attempt.plan,
        provider_id,
        endpoint_id,
        key_id,
        provider_model,
        lease,
    }))
}

fn realtime_planning_parts(
    context: &crate::handlers::proxy::websocket::ingress::WebSocketRequestContext,
) -> http::request::Parts {
    let mut request = http::Request::builder()
        .method(Method::GET)
        .uri(context.uri.clone())
        .body(())
        .expect("the authenticated Realtime URI must remain valid");
    *request.headers_mut() = context.headers.clone();
    request.headers_mut().insert(
        http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    request
        .extensions_mut()
        .insert(request_origin_from_headers_and_remote_addr(
            &context.headers,
            &context.remote_addr,
        ));
    request
        .extensions_mut()
        .insert(RedactionSessionSlot::default());
    request.into_parts().0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realtime_planning_requires_the_explicit_realtime_route() {
        let request = http::Request::builder()
            .method(Method::GET)
            .uri("/v1/realtime?model=gpt-realtime")
            .body(())
            .unwrap();
        let (parts, _) = request.into_parts();
        let decision = GatewayControlDecision {
            public_path: "/v1/realtime".to_string(),
            public_query_string: Some("model=gpt-realtime".to_string()),
            route_class: Some("ai_public".to_string()),
            route_family: Some("openai".to_string()),
            route_kind: Some("realtime".to_string()),
            client_surface: None,
            api_operation: None,
            gateway_credential_carrier: None,
            request_auth_channel: None,
            auth_context: None,
            admin_principal: None,
            auth_endpoint_signature: None,
            execution_runtime_candidate: true,
            local_auth_rejection: None,
            model_directive_policy: Default::default(),
        };

        assert_eq!(
            aether_ai_formats::api::resolve_execution_runtime_stream_plan_kind_with_client_surface(
                decision.route_class.as_deref(),
                decision.route_family.as_deref(),
                decision.route_kind.as_deref(),
                decision.client_surface,
                decision.request_auth_channel.as_deref(),
                &parts.method,
                parts.uri.path(),
            ),
            Some(crate::ai_serving::OPENAI_REALTIME_STREAM_PLAN_KIND)
        );
    }
}
