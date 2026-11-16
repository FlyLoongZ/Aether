//! Endpoint response header rules: pure functions over a JSON config value.
//!
//! Applying the rules and the final client header pipeline live in
//! `aether-provider-transport`, so `ai_serving` and `execution_runtime` do not have
//! to reference each other. Only the config lookup stays in the app, because it
//! reads the provider catalog: it is the `EndpointResponseHeaderRulesSource` port.
//!
//! Nothing here knows about `AppState`.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

const RESPONSE_HEADER_RULES_KEY: &str = "response_header_rules";
const RESPONSE_HEADER_RULES_CAMEL_KEY: &str = "responseHeaderRules";
const PROVIDER_RESPONSE_HEADERS_CONTEXT_KEY: &str = "provider_response_headers";
const PROVIDER_REQUEST_STARTED_AT_UNIX_MS_CONTEXT_KEY: &str = "provider_request_started_at_unix_ms";
const PROVIDER_REQUEST_ORDER_ID_CONTEXT_KEY: &str = "provider_request_order_id";
const PROVIDER_RESPONSE_HEADERS_OBSERVED_AT_UNIX_MS_CONTEXT_KEY: &str =
    "provider_response_headers_observed_at_unix_ms";

pub fn endpoint_response_header_rules_from_config(config: Option<&Value>) -> Option<&Value> {
    let config = config?.as_object()?;
    config
        .get(RESPONSE_HEADER_RULES_KEY)
        .or_else(|| config.get(RESPONSE_HEADER_RULES_CAMEL_KEY))
        .filter(|value| !value.is_null())
}

pub fn attach_provider_response_headers_to_report_context(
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
