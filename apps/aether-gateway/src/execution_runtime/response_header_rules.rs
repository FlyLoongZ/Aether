//! Endpoint response header rules.
//!
//! Only the config lookup stays in the app: it reads the provider catalog, so it
//! is implemented as the `EndpointResponseHeaderRulesSource` port in
//! `state::response_header_rules_port`. Applying the rules (and the final client
//! header pipeline) moved down to `aether-provider-transport` so that
//! `ai_serving` and `execution_runtime` no longer have to reference each other.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

// Re-exported as the app-side path for the moved rule application. The test at
// the bottom of this file is its only user.
#[cfg(test)]
pub(crate) use aether_provider_transport::client_response_headers::apply_endpoint_response_header_rules;

const RESPONSE_HEADER_RULES_KEY: &str = "response_header_rules";
const RESPONSE_HEADER_RULES_CAMEL_KEY: &str = "responseHeaderRules";
const PROVIDER_RESPONSE_HEADERS_CONTEXT_KEY: &str = "provider_response_headers";
const PROVIDER_REQUEST_STARTED_AT_UNIX_MS_CONTEXT_KEY: &str = "provider_request_started_at_unix_ms";
const PROVIDER_REQUEST_ORDER_ID_CONTEXT_KEY: &str = "provider_request_order_id";
const PROVIDER_RESPONSE_HEADERS_OBSERVED_AT_UNIX_MS_CONTEXT_KEY: &str =
    "provider_response_headers_observed_at_unix_ms";

pub(crate) fn endpoint_response_header_rules_from_config(config: Option<&Value>) -> Option<&Value> {
    let config = config?.as_object()?;
    config
        .get(RESPONSE_HEADER_RULES_KEY)
        .or_else(|| config.get(RESPONSE_HEADER_RULES_CAMEL_KEY))
        .filter(|value| !value.is_null())
}

pub(crate) fn attach_provider_response_headers_to_report_context(
    report_context: Option<Value>,
    provider_headers: &BTreeMap<String, String>,
    provider_request_started_at_unix_ms: u64,
    provider_response_headers_observed_at_unix_ms: u64,
    provider_request_order_id: &str,
) -> Option<Value> {
    let provider_headers = serde_json::to_value(provider_headers).ok()?;
    let mut object = match report_context {
        Some(Value::Object(object)) => object,
        Some(other) => Map::from_iter([("seed".to_string(), other)]),
        None => Map::new(),
    };
    let observation_is_absent = !object.contains_key(PROVIDER_RESPONSE_HEADERS_CONTEXT_KEY)
        && !object.contains_key(PROVIDER_REQUEST_STARTED_AT_UNIX_MS_CONTEXT_KEY)
        && !object.contains_key(PROVIDER_RESPONSE_HEADERS_OBSERVED_AT_UNIX_MS_CONTEXT_KEY)
        && !object.contains_key(PROVIDER_REQUEST_ORDER_ID_CONTEXT_KEY);
    if observation_is_absent {
        object.insert(
            PROVIDER_RESPONSE_HEADERS_CONTEXT_KEY.to_string(),
            provider_headers,
        );
        object.insert(
            PROVIDER_REQUEST_STARTED_AT_UNIX_MS_CONTEXT_KEY.to_string(),
            Value::from(provider_request_started_at_unix_ms),
        );
        object.insert(
            PROVIDER_RESPONSE_HEADERS_OBSERVED_AT_UNIX_MS_CONTEXT_KEY.to_string(),
            Value::from(provider_response_headers_observed_at_unix_ms),
        );
        object.insert(
            PROVIDER_REQUEST_ORDER_ID_CONTEXT_KEY.to_string(),
            Value::from(provider_request_order_id),
        );
    }
    Some(Value::Object(object))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aether_contracts::{ExecutionPlan, RequestBody};
    use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint;
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use axum::body::Body;
    use serde_json::json;

    use super::*;

    fn legacy_rules_plan() -> ExecutionPlan {
        ExecutionPlan {
            request_id: "trace-legacy-rules".to_string(),
            candidate_id: None,
            provider_name: Some("openai".to_string()),
            provider_id: "test-provider".to_string(),
            endpoint_id: "endpoint-test".to_string(),
            key_id: "test-key".to_string(),
            method: "POST".to_string(),
            url: "https://internal.gateway.invalid/v1/chat/completions".to_string(),
            headers: BTreeMap::from([(
                "authorization".to_string(),
                "Bearer internal-gateway".to_string(),
            )]),
            content_type: Some("application/json".to_string()),
            content_encoding: None,
            body: RequestBody::from_json(json!({})),
            stream: false,
            client_api_format: "openai:chat".to_string(),
            provider_api_format: "openai:chat".to_string(),
            model_name: Some("gpt-5".to_string()),
            proxy: None,
            transport_profile: None,
            timeouts: None,
        }
    }

    /// Rules that only ever reach the catalog through imports or the historical
    /// admin path, i.e. rules that were never validated.
    fn state_with_legacy_rules(plan: &ExecutionPlan) -> crate::AppState {
        let mut endpoint = StoredProviderCatalogEndpoint::new(
            plan.endpoint_id.clone(),
            plan.provider_id.clone(),
            plan.provider_api_format.clone(),
            None,
            None,
            true,
        )
        .expect("endpoint should build");
        endpoint.config = Some(json!({"response_header_rules": [
            {"action": "set", "key": "bad header", "value": "secret"},
            {"action": "set", "key": "x-bad-value", "value": "secret\r\nInjected: true"},
            {"action": "rename", "from": "content-type", "to": "bad target:"},
            {"action": "drop", "key": "x-private"},
            {"action": "set", "key": "x-marker", "value": "ok"},
            {"action": "rename", "from": "x-marker", "to": "x-renamed"},
            {"action": "set", "key": "content-encoding", "value": "gzip"},
            {"action": "rename", "from": "x-renamed", "to": "content-encoding"}
        ]}));
        crate::AppState::new()
            .expect("state should build")
            .with_data_state_for_tests(
                aether_gateway_data::GatewayDataState::with_provider_catalog_repository_for_tests(
                    Arc::new(InMemoryProviderCatalogReadRepository::seed(
                        vec![],
                        vec![endpoint],
                        vec![],
                    )),
                ),
            )
    }

    #[tokio::test]
    async fn invalid_legacy_response_header_rules_do_not_break_client_responses() {
        let plan = legacy_rules_plan();
        let state = state_with_legacy_rules(&plan);
        let mut headers = BTreeMap::from([
            ("content-type".to_string(), "application/json".to_string()),
            ("x-private".to_string(), "provider-only".to_string()),
        ]);
        apply_endpoint_response_header_rules(&state, &plan, &mut headers, None)
            .await
            .expect("invalid rules should be skipped");
        let response = crate::api::response::build_client_response_from_parts(
            200,
            &headers,
            Body::empty(),
            "trace-test",
            None,
        )
        .expect("legacy rules must not turn a completed request into a 500");
        assert_eq!(response.headers()["content-type"], "application/json");
        assert_eq!(response.headers()["x-renamed"], "ok");
        assert!(response.headers().get("x-private").is_none());
        assert!(response.headers().get("x-bad-value").is_none());
        assert!(response.headers().get("content-encoding").is_none());
    }

    #[test]
    fn provider_response_observation_is_first_write_wins() {
        let first_headers =
            BTreeMap::from([("x-codex-primary-used-percent".to_string(), "10".to_string())]);
        let second_headers =
            BTreeMap::from([("x-codex-primary-used-percent".to_string(), "20".to_string())]);

        let report_context = attach_provider_response_headers_to_report_context(
            Some(json!("seed-value")),
            &first_headers,
            100,
            200,
            "observation-1",
        );
        let report_context = attach_provider_response_headers_to_report_context(
            report_context,
            &second_headers,
            300,
            400,
            "observation-2",
        )
        .expect("report context should exist");

        assert_eq!(report_context["seed"], json!("seed-value"));
        assert_eq!(
            report_context["provider_response_headers"]["x-codex-primary-used-percent"],
            json!("10")
        );
        assert_eq!(
            report_context["provider_request_started_at_unix_ms"],
            json!(100)
        );
        assert_eq!(
            report_context["provider_response_headers_observed_at_unix_ms"],
            json!(200)
        );
        assert_eq!(
            report_context["provider_request_order_id"],
            json!("observation-1")
        );
    }

    #[test]
    fn provider_response_observation_does_not_complete_a_partial_triplet() {
        let report_context = attach_provider_response_headers_to_report_context(
            Some(json!({"provider_response_headers": {"x-existing": "1"}})),
            &BTreeMap::from([("x-new".to_string(), "2".to_string())]),
            300,
            400,
            "observation-2",
        )
        .expect("report context should exist");

        assert_eq!(
            report_context["provider_response_headers"]["x-existing"],
            json!("1")
        );
        assert!(report_context
            .get("provider_request_started_at_unix_ms")
            .is_none());
        assert!(report_context
            .get("provider_response_headers_observed_at_unix_ms")
            .is_none());
        assert!(report_context.get("provider_request_order_id").is_none());
    }
}
