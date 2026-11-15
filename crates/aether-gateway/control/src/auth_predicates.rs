//! Pure helpers shared by the auth gate and the pricing estimate.
//!
//! These read request bodies and report contexts and answer questions about
//! them: what task type a request is, how many output choices it may produce,
//! whether an OpenAI request is self-contained, and what the cost-estimate cache
//! keys look like. None of them touch a database, a cache, or `AppState`, which
//! is why they live below the gateway (Functional Core; the callers are the
//! imperative shell).

pub fn execution_plan_cost_upper_bound_cache_key(
    plan: &aether_contracts::ExecutionPlan,
    model_id: Option<&str>,
    global_model_name: Option<&str>,
    api_format: &str,
    input_tokens: i64,
    max_output_tokens: Option<i64>,
    requested_processing_tier: Option<&str>,
    cache_ttl_minutes: Option<i64>,
) -> String {
    format!(
        "{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}",
        plan.provider_id,
        plan.key_id,
        model_id.unwrap_or(""),
        global_model_name.unwrap_or(""),
        api_format,
        input_tokens,
        max_output_tokens
            .map(|value| value.to_string())
            .unwrap_or_else(|| "none".to_string()),
        requested_processing_tier.unwrap_or("standard"),
        cache_ttl_minutes
            .map(|value| value.to_string())
            .unwrap_or_else(|| "none".to_string()),
    )
}

pub fn execution_plan_pricing_validation_cache_key(
    plan: &aether_contracts::ExecutionPlan,
    model_id: Option<&str>,
    global_model_name: Option<&str>,
    requested_processing_tier: Option<&str>,
) -> String {
    format!(
        "pricing-validation\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}",
        plan.provider_id,
        plan.key_id,
        model_id.unwrap_or(""),
        global_model_name.unwrap_or(""),
        requested_processing_tier.unwrap_or("standard"),
    )
}

pub fn authorization_task_type<'a>(
    api_format: &str,
    report_context: Option<&'a serde_json::Value>,
) -> Option<&'a str> {
    if report_context
        .and_then(|context| context.get("image_request"))
        .is_some()
        || api_format == "openai:image"
    {
        return None;
    }
    if api_format.ends_with(":embedding") {
        return Some("embedding");
    }
    if api_format.ends_with(":rerank") {
        return Some("rerank");
    }
    Some("chat")
}

pub fn report_context_string_field<'a>(
    report_context: Option<&'a serde_json::Value>,
    key: &str,
) -> Option<&'a str> {
    report_context
        .and_then(|context| context.get(key))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub fn max_output_tokens_from_request(value: &serde_json::Value) -> Option<u64> {
    ["max_tokens", "max_completion_tokens", "max_output_tokens"]
        .iter()
        .filter_map(|field| value.get(*field).and_then(serde_json::Value::as_u64))
        .filter(|value| *value > 0)
        .max()
}

pub fn output_choice_count_upper_bound(api_format: &str, value: &serde_json::Value) -> u64 {
    if api_format != "openai:chat" {
        return 1;
    }
    value
        .get("n")
        .and_then(serde_json::Value::as_u64)
        .filter(|value| *value > 0)
        .unwrap_or(1)
}

pub fn openai_request_input_is_self_contained(api_format: &str, value: &serde_json::Value) -> bool {
    if !api_format.starts_with("openai:") {
        return false;
    }
    let Some(object) = value.as_object() else {
        return true;
    };
    if ["previous_response_id", "conversation"]
        .iter()
        .any(|key| object.get(*key).is_some_and(has_reference_value))
    {
        return false;
    }
    if object
        .get("prompt")
        .and_then(serde_json::Value::as_object)
        .and_then(|prompt| prompt.get("id"))
        .is_some_and(has_reference_value)
    {
        return false;
    }
    !contains_indirect_request_input(value)
}

pub fn contains_indirect_request_input(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Array(items) => items.iter().any(contains_indirect_request_input),
        serde_json::Value::Object(object) => {
            let item_type = object
                .get("type")
                .and_then(serde_json::Value::as_str)
                .map(|value| value.trim().to_ascii_lowercase());
            if item_type.as_deref().is_some_and(|item_type| {
                matches!(
                    item_type,
                    "url"
                        | "item_reference"
                        | "input_file"
                        | "input_image"
                        | "input_audio"
                        | "image_url"
                        | "file_search"
                        | "web_search"
                        | "web_search_preview"
                        | "computer_use"
                        | "computer_use_preview"
                        | "code_interpreter"
                        | "mcp"
                        | "image_generation"
                )
            }) {
                return true;
            }
            if ["file_id", "file_uri", "fileUri", "vector_store_ids"]
                .iter()
                .any(|key| object.get(*key).is_some_and(has_reference_value))
            {
                return true;
            }
            object.values().any(contains_indirect_request_input)
        }
        _ => false,
    }
}

pub fn has_reference_value(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::String(value) => !value.trim().is_empty(),
        serde_json::Value::Array(values) => !values.is_empty(),
        serde_json::Value::Object(values) => !values.is_empty(),
        _ => true,
    }
}

pub fn json_token_count_upper_bound(value: &serde_json::Value) -> u64 {
    serde_json::to_vec(value)
        .map(|bytes| u64::try_from(bytes.len()).unwrap_or(u64::MAX))
        .unwrap_or(u64::MAX)
}
