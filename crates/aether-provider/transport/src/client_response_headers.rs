//! Final client response header preparation.
//!
//! This module owns the last step before a response reaches the client:
//! align the representation headers with the body the gateway actually sends,
//! apply the endpoint's operator-configured response header rules, and then run
//! the client-facing boundary filter.
//!
//! It used to live in `aether-gateway`'s `execution_runtime`, which made
//! `ai_serving` and `execution_runtime` reference each other. Both sides now
//! depend on this crate instead.

use std::collections::BTreeMap;

use aether_contracts::{ContractError, ExecutionPlan};
use async_trait::async_trait;
use serde_json::Value;
use tracing::warn;

use crate::rules::{apply_local_header_rules, validate_response_header_rule};

const RESPONSE_HEADER_RULE_PROTECTED_KEYS: &[&str] = &["content-length", "content-encoding"];

/// Describes the body the gateway will actually send to the client.
///
/// Representation headers (`content-type`, `content-encoding`, `content-length`)
/// describe the bytes, not the request outcome. Normalizing them from the final
/// body shape lets success and error responses share one filtering pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientResponseBodyMode {
    /// Provider bytes are forwarded unchanged; representation headers stay.
    UpstreamBytes,
    /// The gateway serialized a JSON value; old encodings no longer apply.
    RebuiltJson,
    /// The gateway produced an SSE stream, possibly rewritten.
    RebuiltSse,
    /// No body is sent; representation headers are dropped.
    Empty,
}

/// Supplies the operator-configured response header rules for an endpoint.
///
/// The gateway implements this over its catalog read path and cache; the
/// transport crate only needs the parsed rules, never the catalog itself.
#[async_trait]
pub trait EndpointResponseHeaderRulesSource: Send + Sync {
    /// Parsed `response_header_rules` for an endpoint, or `None`.
    async fn endpoint_response_header_rules(&self, endpoint_id: &str) -> Option<serde_json::Value>;
}

pub fn remove_header_case_insensitive(headers: &mut BTreeMap<String, String>, name: &str) {
    headers.retain(|key, _| !key.eq_ignore_ascii_case(name));
}

pub fn normalize_content_headers(
    headers: &mut BTreeMap<String, String>,
    body_mode: ClientResponseBodyMode,
) {
    match body_mode {
        ClientResponseBodyMode::UpstreamBytes => {}
        ClientResponseBodyMode::RebuiltJson => {
            remove_header_case_insensitive(headers, "content-encoding");
            remove_header_case_insensitive(headers, "content-length");
            remove_header_case_insensitive(headers, "content-type");
            headers.insert("content-type".to_string(), "application/json".to_string());
        }
        ClientResponseBodyMode::RebuiltSse => {
            remove_header_case_insensitive(headers, "content-encoding");
            remove_header_case_insensitive(headers, "content-length");
            remove_header_case_insensitive(headers, "content-type");
            headers.insert("content-type".to_string(), "text/event-stream".to_string());
        }
        ClientResponseBodyMode::Empty => {
            remove_header_case_insensitive(headers, "content-encoding");
            remove_header_case_insensitive(headers, "content-length");
        }
    }
}

/// Carries the request-scoped inputs needed to produce the final client header
/// set. `None` carries an already-prepared header snapshot; only test call
/// sites construct it that way today.
#[derive(Clone, Copy)]
pub struct ResponseHeaderContext<'a> {
    source: Option<&'a dyn EndpointResponseHeaderRulesSource>,
    plan: Option<&'a ExecutionPlan>,
}

impl<'a> ResponseHeaderContext<'a> {
    pub fn new(source: &'a dyn EndpointResponseHeaderRulesSource, plan: &'a ExecutionPlan) -> Self {
        Self {
            source: Some(source),
            plan: Some(plan),
        }
    }

    pub const fn none() -> Self {
        Self {
            source: None,
            plan: None,
        }
    }
}

/// Produces the headers for the body that is actually sent. Public requests
/// always re-run representation normalization and endpoint rules from the raw
/// provider header map after the finalizer has chosen the final body, so a rule
/// result is never overwritten by a later body rebuild.
pub async fn prepare_final_client_headers(
    context: ResponseHeaderContext<'_>,
    provider_headers: &BTreeMap<String, String>,
    fallback_client_headers: Option<&BTreeMap<String, String>>,
    body_mode: ClientResponseBodyMode,
    response_body: Option<&Value>,
) -> Result<BTreeMap<String, String>, ContractError> {
    if let (Some(source), Some(plan)) = (context.source, context.plan) {
        return prepare_client_response_headers(
            source,
            Some(plan),
            provider_headers.clone(),
            body_mode,
            response_body,
        )
        .await;
    }

    // Internal/admin finalizers may not have an execution plan. Prefer their
    // already-prepared client snapshot; otherwise normalize the provider map.
    if let Some(headers) = fallback_client_headers {
        return Ok(aether_http::filter_client_response_headers(headers));
    }
    let mut headers = provider_headers.clone();
    normalize_content_headers(&mut headers, body_mode);
    Ok(aether_http::filter_client_response_headers(&headers))
}

/// Aligns representation headers with the final body, then applies endpoint
/// response header rules. Plans without an endpoint (local gateway errors) skip
/// the endpoint-specific rules, but still get the shared normalization.
pub async fn prepare_client_response_headers(
    source: &dyn EndpointResponseHeaderRulesSource,
    plan: Option<&ExecutionPlan>,
    mut headers: BTreeMap<String, String>,
    body_mode: ClientResponseBodyMode,
    response_body: Option<&Value>,
) -> Result<BTreeMap<String, String>, ContractError> {
    normalize_content_headers(&mut headers, body_mode);
    if let Some(plan) = plan {
        apply_endpoint_response_header_rules(source, plan, &mut headers, response_body).await?;
    }
    // Record and expose the business headers that survive the client boundary.
    // Gateway-added trace/control/security headers are still added later by the
    // response builder and intentionally excluded from this map.
    Ok(aether_http::filter_client_response_headers(&headers))
}

pub async fn apply_endpoint_response_header_rules(
    source: &dyn EndpointResponseHeaderRulesSource,
    plan: &ExecutionPlan,
    headers: &mut BTreeMap<String, String>,
    response_body: Option<&Value>,
) -> Result<(), ContractError> {
    let Some(rules) = source
        .endpoint_response_header_rules(plan.endpoint_id.as_str())
        .await
    else {
        return Ok(());
    };

    let Some(rules) = rules.as_array() else {
        warn!(
            event_name = "response_header_rules_invalid_shape",
            log_type = "ops",
            endpoint_id = %plan.endpoint_id,
            "gateway skipped endpoint response header rules because response_header_rules is not an array"
        );
        return Ok(());
    };

    apply_response_header_rules(headers, rules, response_body, &plan.endpoint_id)
}

fn apply_response_header_rules(
    headers: &mut BTreeMap<String, String>,
    rules: &[Value],
    response_body: Option<&Value>,
    endpoint_id: &str,
) -> Result<(), ContractError> {
    // Historical/imported configurations can bypass admin validation. Skip only
    // malformed rules, so valid drops and edits still protect the response.
    let rules = Value::Array(
        rules
            .iter()
            .enumerate()
            .filter_map(|(index, rule)| match validate_response_header_rule(rule) {
                Ok(()) => Some(rule.clone()),
                Err(reason) => {
                    warn!(
                        event_name = "response_header_rule_invalid",
                        log_type = "ops",
                        endpoint_id,
                        rule_index = index + 1,
                        reason,
                        "gateway skipped an invalid response header rule"
                    );
                    None
                }
            })
            .collect(),
    );
    let empty_body = Value::Null;
    let body = response_body.unwrap_or(&empty_body);
    if !apply_local_header_rules(
        headers,
        Some(&rules),
        RESPONSE_HEADER_RULE_PROTECTED_KEYS,
        body,
        response_body,
    ) {
        return Err(ContractError::Internal(
            "response_header_rules 应用失败".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn headers() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("content-type".to_string(), "application/json".to_string()),
            ("content-encoding".to_string(), "gzip".to_string()),
            ("content-length".to_string(), "999".to_string()),
            ("x-provider-id".to_string(), "abc".to_string()),
        ])
    }

    #[test]
    fn upstream_bytes_keep_representation_headers() {
        let mut value = headers();
        normalize_content_headers(&mut value, ClientResponseBodyMode::UpstreamBytes);
        assert_eq!(value, headers());
    }

    #[test]
    fn rebuilt_json_drops_stale_encoding_and_length() {
        let mut value = headers();
        normalize_content_headers(&mut value, ClientResponseBodyMode::RebuiltJson);
        assert_eq!(value["content-type"], "application/json");
        assert!(!value.contains_key("content-encoding"));
        assert!(!value.contains_key("content-length"));
        assert_eq!(value["x-provider-id"], "abc");
    }

    #[test]
    fn rebuilt_sse_sets_event_stream_content_type() {
        let mut value = headers();
        normalize_content_headers(&mut value, ClientResponseBodyMode::RebuiltSse);
        assert_eq!(value["content-type"], "text/event-stream");
        assert!(!value.contains_key("content-encoding"));
        assert!(!value.contains_key("content-length"));
    }

    #[test]
    fn empty_body_drops_representation_headers() {
        let mut value = headers();
        normalize_content_headers(&mut value, ClientResponseBodyMode::Empty);
        assert!(!value.contains_key("content-encoding"));
        assert!(!value.contains_key("content-length"));
        assert_eq!(value["content-type"], "application/json");
    }

    #[test]
    fn invalid_legacy_response_header_rules_are_skipped_not_fatal() {
        let mut headers = BTreeMap::from([
            ("content-type".to_string(), "application/json".to_string()),
            ("x-private".to_string(), "provider-only".to_string()),
        ]);
        let rules = json!([
            {"action": "set", "key": "bad header", "value": "secret"},
            {"action": "set", "key": "x-bad-value", "value": "secret\r\nInjected: true"},
            {"action": "rename", "from": "content-type", "to": "bad target:"},
            {"action": "drop", "key": "x-private"},
            {"action": "set", "key": "x-marker", "value": "ok"},
            {"action": "rename", "from": "x-marker", "to": "x-renamed"},
            {"action": "set", "key": "content-encoding", "value": "gzip"},
            {"action": "rename", "from": "x-renamed", "to": "content-encoding"}
        ]);
        apply_response_header_rules(
            &mut headers,
            rules.as_array().unwrap(),
            None,
            "endpoint-test",
        )
        .expect("invalid rules should be skipped");
        assert_eq!(headers["content-type"], "application/json");
        assert_eq!(headers["x-renamed"], "ok");
        assert!(!headers.contains_key("x-private"));
        assert!(!headers.contains_key("x-bad-value"));
        assert!(!headers.contains_key("content-encoding"));
    }
}
