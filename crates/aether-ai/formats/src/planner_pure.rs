//! Pure request-plan helpers for the gateway planner.
//!
//! These helpers are part of the functional core: they take plain data
//! (`serde_json::Value`, `http` request parts, `&str`) and return plain data, which
//! keeps the imperative gateway shell (state, IO, ordering) free of the
//! request-shaping rules this crate owns.
//!
//! Invariants for anything added here: it stays non-`async`, takes no app state
//! (`AppState`, a transport snapshot, a planner port) and touches no network or cache; it
//! depends only on `aether_ai_formats`, `aether_contracts`, `serde`, `serde_json`, `http`
//! and the standard library; and logging stays at the call site.
//!
//! The gateway planner re-exports these through thin `pub(crate) use` shims.

use std::collections::BTreeMap;

use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// Request body / stream policy helpers (from planner `common.rs`)
// ---------------------------------------------------------------------------

/// Whether the provider request body must carry an explicit `stream` field
/// because the transport policy or the client body already forces one.
pub fn request_requires_body_stream_field(
    body_json: &Value,
    force_body_stream_field: bool,
) -> bool {
    force_body_stream_field
        || body_json
            .as_object()
            .is_some_and(|object| object.contains_key("stream"))
}

// ---------------------------------------------------------------------------
// JSON config coercion helpers (from planner `request_gzip.rs`)
// ---------------------------------------------------------------------------

pub fn first_config_bool(object: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<bool> {
    keys.iter()
        .find_map(|key| object.get(*key).and_then(config_bool))
}

pub fn config_bool(value: &Value) -> Option<bool> {
    value.as_bool().or_else(|| {
        value.as_str().and_then(|text| {
            let normalized = text.trim();
            if normalized.eq_ignore_ascii_case("true") {
                Some(true)
            } else if normalized.eq_ignore_ascii_case("false") {
                Some(false)
            } else {
                None
            }
        })
    })
}

pub fn first_config_usize(object: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<usize> {
    keys.iter()
        .find_map(|key| object.get(*key).and_then(config_usize))
}

pub fn config_usize(value: &Value) -> Option<usize> {
    value
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
        .or_else(|| {
            value
                .as_str()
                .and_then(|text| text.trim().parse::<usize>().ok())
        })
}

// ---------------------------------------------------------------------------
// Numeric / hashing helpers (from planner `pool_scores.rs` and
// `standard/openai/chat/plans/stream.rs`)
// ---------------------------------------------------------------------------

pub fn json_f64(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| {
        value
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .and_then(|value| value.parse::<f64>().ok())
    })
}

pub fn stable_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub fn hash_string(mut hash: u64, value: &str) -> u64 {
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100_0000_01B3);
    }
    hash
}

// ---------------------------------------------------------------------------
// OpenAI image intent (from planner `standard/openai/image_intent.rs`)
// ---------------------------------------------------------------------------

/// A request is an image generation intent when it pins
/// `tool_choice = { "type": "image_generation" }`.
pub fn openai_request_is_image_generation_intent(
    _requested_model: &str,
    body_json: &Value,
) -> bool {
    request_forces_image_generation_tool(body_json)
}

pub fn request_forces_image_generation_tool(body_json: &Value) -> bool {
    body_json
        .get("tool_choice")
        .is_some_and(value_is_image_generation_tool)
}

pub fn value_is_image_generation_tool(value: &Value) -> bool {
    value
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|tool_type| tool_type.trim().eq_ignore_ascii_case("image_generation"))
}

// ---------------------------------------------------------------------------
// DeepSeek thinking compatibility (from planner `standard/deepseek.rs`)
// ---------------------------------------------------------------------------

pub fn is_deepseek_provider(_provider_type: &str, base_url: &str) -> bool {
    let Some(host) = base_url_host(base_url) else {
        return false;
    };
    // 仅官方接口启用专用兼容；供应商类型和模型名称不能代表第三方接口的行为。
    host == "api.deepseek.com"
}

pub fn openai_responses_reasoning_replay_policy(
    provider_type: &str,
    base_url: &str,
    _provider_model: &str,
) -> crate::api::OpenAiResponsesReasoningReplayPolicy {
    if provider_type.trim().eq_ignore_ascii_case("xai") {
        crate::api::OpenAiResponsesReasoningReplayPolicy::XaiEncrypted
    } else if is_deepseek_provider(provider_type, base_url) {
        crate::api::OpenAiResponsesReasoningReplayPolicy::DeepSeekOpaque
    } else {
        crate::api::OpenAiResponsesReasoningReplayPolicy::OpenAiItemIds
    }
}

pub fn apply_deepseek_tool_call_thinking_compat(
    provider_request_body: &mut Value,
    provider_type: &str,
    base_url: &str,
    provider_api_format: &str,
    original_request_body: Option<&Value>,
) {
    if !is_deepseek_provider(provider_type, base_url) {
        return;
    }

    match crate::api::normalize_api_format_alias(provider_api_format).as_str() {
        "openai:chat" => {
            apply_deepseek_openai_chat_thinking_compat(provider_request_body, original_request_body)
        }
        "claude:messages" => apply_deepseek_claude_messages_thinking_compat(
            provider_request_body,
            original_request_body,
        ),
        _ => {}
    }
}

pub fn base_url_host(base_url: &str) -> Option<String> {
    let base_url = base_url.trim();
    if base_url.is_empty() {
        return None;
    }

    // Provider configuration historically accepted both absolute URLs and a
    // bare authority/path. Use a real URL parser for both forms: hand-parsing
    // userinfo with `rsplit_once('@')` can mistake an `@` in the path or query
    // for the authority delimiter and classify an attacker-controlled host as
    // `api.deepseek.com`.
    if let Ok(parsed) = url::Url::parse(base_url) {
        if let Some(host) = parsed
            .host_str()
            .filter(|_| matches!(parsed.scheme(), "http" | "https" | "ws" | "wss"))
        {
            return Some(host.to_ascii_lowercase());
        }
        if base_url.contains("://") {
            return None;
        }
    }

    url::Url::parse(&format!("https://{base_url}"))
        .ok()?
        .host_str()
        .map(str::to_ascii_lowercase)
}

pub fn source_disables_thinking(
    original_request_body: Option<&Value>,
    provider_request_body: &Value,
) -> bool {
    request_explicitly_disables_thinking(provider_request_body)
        || original_request_body.is_some_and(request_explicitly_disables_thinking)
}

pub fn request_explicitly_disables_thinking(body: &Value) -> bool {
    thinking_type(body).is_some_and(|value| value.eq_ignore_ascii_case("disabled"))
        || reasoning_effort(body).is_some_and(|value| value.eq_ignore_ascii_case("none"))
}

pub fn thinking_type(body: &Value) -> Option<&str> {
    body.get("thinking")
        .and_then(Value::as_object)
        .and_then(|thinking| thinking.get("type"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub fn reasoning_effort(body: &Value) -> Option<&str> {
    body.get("reasoning_effort")
        .and_then(Value::as_str)
        .or_else(|| {
            body.get("reasoning")
                .and_then(Value::as_object)
                .and_then(|reasoning| reasoning.get("effort"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub fn set_deepseek_thinking_type(body: &mut Value, thinking_type: &str) {
    let Some(object) = body.as_object_mut() else {
        return;
    };

    match object.get_mut("thinking") {
        Some(Value::Object(thinking)) => {
            thinking.insert("type".to_string(), Value::String(thinking_type.to_string()));
        }
        _ => {
            object.insert(
                "thinking".to_string(),
                json!({
                    "type": thinking_type,
                }),
            );
        }
    }
}

pub fn apply_deepseek_openai_chat_thinking_compat(
    provider_request_body: &mut Value,
    original_request_body: Option<&Value>,
) {
    // 携带 tools 时，所有历史 reasoning_content 都须完整回传，包括未调用工具的轮次。
    // 无 tools 时允许回传，且 prefix 续写需要保留输入；因此原样保留 messages，
    // 不删除思考内容，也不以空字符串冒充缺失内容，由上游校验请求是否完整。
    let disabled = source_disables_thinking(original_request_body, provider_request_body);
    set_deepseek_thinking_type(
        provider_request_body,
        if disabled { "disabled" } else { "enabled" },
    );

    let Some(object) = provider_request_body.as_object_mut() else {
        return;
    };
    if disabled
        && reasoning_effort(&Value::Object(object.clone()))
            .is_some_and(|value| value.eq_ignore_ascii_case("none"))
    {
        object.remove("reasoning_effort");
    }
}

pub fn apply_deepseek_claude_messages_thinking_compat(
    provider_request_body: &mut Value,
    original_request_body: Option<&Value>,
) {
    if source_disables_thinking(original_request_body, provider_request_body) {
        set_deepseek_thinking_type(provider_request_body, "disabled");
        return;
    }

    let Some(messages) = provider_request_body
        .get_mut("messages")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for message in messages {
        let Some(message_object) = message.as_object_mut() else {
            continue;
        };
        let is_assistant = message_object
            .get("role")
            .and_then(Value::as_str)
            .is_some_and(|role| role.trim().eq_ignore_ascii_case("assistant"));
        if !is_assistant {
            continue;
        }
        ensure_claude_assistant_message_has_thinking_block(message_object);
    }
}

pub fn ensure_claude_assistant_message_has_thinking_block(
    message: &mut serde_json::Map<String, Value>,
) {
    let thinking_block = json!({
        "type": "thinking",
        "thinking": "",
    });
    match message.get_mut("content") {
        Some(Value::Array(blocks)) => {
            if blocks.iter().any(is_claude_thinking_block) {
                return;
            }
            blocks.insert(0, thinking_block);
        }
        Some(Value::String(text)) => {
            let text = std::mem::take(text);
            message.insert(
                "content".to_string(),
                Value::Array(vec![
                    thinking_block,
                    json!({
                        "type": "text",
                        "text": text,
                    }),
                ]),
            );
        }
        Some(Value::Null) | None => {
            message.insert("content".to_string(), Value::Array(vec![thinking_block]));
        }
        Some(other) => {
            let existing = std::mem::take(other);
            message.insert(
                "content".to_string(),
                Value::Array(vec![thinking_block, existing]),
            );
        }
    }
}

pub fn is_claude_thinking_block(block: &Value) -> bool {
    block
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|block_type| block_type.trim().eq_ignore_ascii_case("thinking"))
}

// ---------------------------------------------------------------------------
// Claude historical-thinking sanitizers (from planner `standard/family/request.rs`)
// ---------------------------------------------------------------------------

pub const OMITTED_THINKING_TEXT: &str = "Previous thinking omitted.";

/// Providers that fully understand Claude `thinking` / `redacted_thinking`
/// blocks and therefore must receive them unchanged.
pub fn provider_preserves_claude_thinking_signatures(provider_type: &str, base_url: &str) -> bool {
    let provider_type = provider_type.trim().to_ascii_lowercase();
    let base_url = base_url.trim().to_ascii_lowercase();
    let is_bedrock_runtime_url = base_url.contains("bedrock-runtime")
        && (base_url.contains("amazonaws.com")
            || base_url.contains("amazonaws.com.cn")
            || base_url.contains("api.aws"));
    matches!(
        provider_type.as_str(),
        "anthropic" | "claude_code" | "bedrock" | "aws_bedrock" | "amazon_bedrock"
    ) || base_url.contains("api.anthropic.com")
        || is_bedrock_runtime_url
}

pub fn sanitize_claude_thinking_block(block: Value) -> (Option<Value>, bool) {
    let Some(object) = block.as_object() else {
        return (Some(block), false);
    };
    let block_type = object
        .get("type")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();

    match block_type {
        "thinking" => {
            let thinking_text = object
                .get("thinking")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if thinking_text.is_empty() {
                (None, true)
            } else {
                (
                    Some(json!({
                        "type": "text",
                        "text": thinking_text,
                    })),
                    true,
                )
            }
        }
        "redacted_thinking" => (None, true),
        _ => (Some(block), false),
    }
}

pub fn sanitize_claude_message_content_for_non_native_thinking(content: &mut Value) -> bool {
    if content.is_object() {
        let original = std::mem::take(content);
        let (sanitized, changed) = sanitize_claude_thinking_block(original);
        if changed {
            *content = sanitized.unwrap_or_else(|| {
                json!({
                    "type": "text",
                    "text": OMITTED_THINKING_TEXT,
                })
            });
        }
        return changed;
    }

    let Some(blocks) = content.as_array_mut() else {
        return false;
    };
    let original_blocks = std::mem::take(blocks);
    let mut changed = false;
    let mut sanitized_blocks = Vec::with_capacity(original_blocks.len());
    for block in original_blocks {
        let (sanitized, block_changed) = sanitize_claude_thinking_block(block);
        changed |= block_changed;
        if let Some(sanitized) = sanitized {
            sanitized_blocks.push(sanitized);
        }
    }
    if changed && sanitized_blocks.is_empty() {
        sanitized_blocks.push(json!({
            "type": "text",
            "text": OMITTED_THINKING_TEXT,
        }));
    }
    *blocks = sanitized_blocks;
    changed
}

pub fn sanitize_claude_request_thinking_signatures_for_non_native(body_json: &mut Value) -> bool {
    body_json
        .get_mut("messages")
        .and_then(Value::as_array_mut)
        .map(|messages| {
            messages.iter_mut().fold(false, |changed, message| {
                let is_assistant = message
                    .get("role")
                    .and_then(Value::as_str)
                    .is_some_and(|role| role.trim().eq_ignore_ascii_case("assistant"));
                if !is_assistant {
                    return changed;
                }
                let content_changed = message
                    .get_mut("content")
                    .is_some_and(sanitize_claude_message_content_for_non_native_thinking);
                changed || content_changed
            })
        })
        .unwrap_or(false)
}

pub fn remove_claude_redacted_thinking_block(block: Value) -> (Option<Value>, bool) {
    let Some(object) = block.as_object() else {
        return (Some(block), false);
    };
    let block_type = object
        .get("type")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if block_type == "redacted_thinking" {
        return (None, true);
    }
    (Some(block), false)
}

pub fn sanitize_claude_message_content_for_deepseek_thinking(content: &mut Value) -> bool {
    if content.is_object() {
        let original = std::mem::take(content);
        let (sanitized, changed) = remove_claude_redacted_thinking_block(original);
        if changed {
            *content = sanitized.unwrap_or_else(|| {
                json!({
                    "type": "text",
                    "text": OMITTED_THINKING_TEXT,
                })
            });
        }
        return changed;
    }

    let Some(blocks) = content.as_array_mut() else {
        return false;
    };
    let original_blocks = std::mem::take(blocks);
    let mut changed = false;
    let mut sanitized_blocks = Vec::with_capacity(original_blocks.len());
    for block in original_blocks {
        let (sanitized, block_changed) = remove_claude_redacted_thinking_block(block);
        changed |= block_changed;
        if let Some(sanitized) = sanitized {
            sanitized_blocks.push(sanitized);
        }
    }
    if changed && sanitized_blocks.is_empty() {
        sanitized_blocks.push(json!({
            "type": "text",
            "text": OMITTED_THINKING_TEXT,
        }));
    }
    *blocks = sanitized_blocks;
    changed
}

pub fn sanitize_claude_request_redacted_thinking_for_deepseek(body_json: &mut Value) -> bool {
    body_json
        .get_mut("messages")
        .and_then(Value::as_array_mut)
        .map(|messages| {
            messages.iter_mut().fold(false, |changed, message| {
                let is_assistant = message
                    .get("role")
                    .and_then(Value::as_str)
                    .is_some_and(|role| role.trim().eq_ignore_ascii_case("assistant"));
                if !is_assistant {
                    return changed;
                }
                let content_changed = message
                    .get_mut("content")
                    .is_some_and(sanitize_claude_message_content_for_deepseek_thinking);
                changed || content_changed
            })
        })
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Auth channel normalization (from planner `candidate_resolution.rs`)
// ---------------------------------------------------------------------------

/// Canonicalize a client-declared auth channel to the planner's two-channel
/// vocabulary (`api_key` vs. bearer-like).
pub fn normalize_request_auth_channel(value: &str) -> Option<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "api_key" | "api-key" | "apikey" => Some("api_key"),
        "bearer_like" | "bearer-like" | "bearer" | "oauth" => Some("bearer_like"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Routing header / cache-key helpers (from planner `decision_input.rs`)
// ---------------------------------------------------------------------------

pub fn headers_to_routing_value(headers: &http::HeaderMap) -> Value {
    let mut object = serde_json::Map::new();
    for (name, value) in headers {
        if let Ok(value) = value.to_str() {
            object.insert(name.as_str().to_ascii_lowercase(), json!(value));
        }
    }
    Value::Object(object)
}

pub fn routing_header_value_str(headers: &http::HeaderMap, key: &str) -> Option<String> {
    headers
        .get(key)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

pub fn routing_group_selection_cache_key(
    explicit_group: Option<&str>,
    preferred_group: Option<&str>,
    user_id: Option<&str>,
    api_key_id: Option<&str>,
    user_group_ids: &[String],
) -> String {
    let groups = user_group_ids
        .iter()
        .map(|value| escape_cache_key_part(value))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "v2|explicit={}|preferred={}|user={}|api_key={}|groups={}",
        escape_cache_key_part(explicit_group.unwrap_or_default()),
        escape_cache_key_part(preferred_group.unwrap_or_default()),
        escape_cache_key_part(user_id.unwrap_or_default()),
        escape_cache_key_part(api_key_id.unwrap_or_default()),
        groups
    )
}

pub fn escape_cache_key_part(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace('|', "%7C")
        .replace(',', "%2C")
}

pub fn header_map_to_btree_headers(headers: &http::HeaderMap) -> BTreeMap<String, String> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.as_str().to_string(), value.to_string()))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Report-context helpers (from planner `report_context.rs`)
// ---------------------------------------------------------------------------

pub fn insert_request_path_fields(
    extra_fields: &mut serde_json::Map<String, Value>,
    request_path: Option<&str>,
    request_query_string: Option<&str>,
) {
    let Some(path) = request_path.and_then(crate::api::sanitize_request_path) else {
        return;
    };
    let query = request_query_string.and_then(crate::api::sanitize_request_query_string);
    let path_and_query =
        crate::api::sanitize_request_path_and_query(path.as_str(), query.as_deref())
            .unwrap_or_else(|| path.clone());
    extra_fields
        .entry("request_path".to_string())
        .or_insert_with(|| Value::String(path.clone()));
    if let Some(query) = query.clone() {
        extra_fields
            .entry("request_query_string".to_string())
            .or_insert_with(|| Value::String(query.to_string()));
    }
    extra_fields
        .entry("request_path_and_query".to_string())
        .or_insert_with(|| Value::String(path_and_query));
}

pub fn insert_native_client_envelope_name(
    extra_fields: &mut serde_json::Map<String, Value>,
    envelope_name: &str,
    request_path: &str,
) {
    if envelope_name.eq_ignore_ascii_case("antigravity:v1internal")
        && request_path == "/v1internal:streamGenerateContent"
    {
        extra_fields.insert(
            "client_envelope_name".to_string(),
            Value::String(envelope_name.to_string()),
        );
    }
}

// ---------------------------------------------------------------------------
// Final OpenAI provider contract gate (from planner `standard/normalize.rs`)
// ---------------------------------------------------------------------------

pub fn validate_final_openai_provider_request(
    provider_api_format: &str,
    mapped_model: &str,
    source_request_body: &Value,
    provider_request_body: &Value,
) -> Option<()> {
    let provider_model = provider_request_body
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(mapped_model);
    let source_model = source_request_body
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(mapped_model);
    crate::api::validate_openai_provider_request_contract(
        provider_api_format,
        provider_model,
        source_model,
        provider_request_body,
    )
    .ok()
}

// ---------------------------------------------------------------------------
// OpenAI Chat -> OpenAI Image bridge
// (from planner `standard/openai/chat/decision/request.rs`)
// ---------------------------------------------------------------------------

pub fn build_openai_image_provider_body_from_openai_chat_body(
    body_json: &Value,
    requested_model: &str,
    upstream_is_stream: bool,
) -> Option<(Value, Value)> {
    let (prompt, images) = collect_openai_chat_image_prompt_and_images(body_json)?;
    let operation = if images.is_empty() {
        "generate"
    } else {
        "edit"
    };
    let mut image_options = serde_json::Map::new();
    copy_openai_chat_image_option(body_json, &mut image_options, "size");
    copy_openai_chat_image_option(body_json, &mut image_options, "quality");
    copy_openai_chat_image_option(body_json, &mut image_options, "background");
    copy_openai_chat_image_option(body_json, &mut image_options, "output_format");
    copy_openai_chat_image_option(body_json, &mut image_options, "output_compression");
    copy_openai_chat_image_option(body_json, &mut image_options, "moderation");
    copy_openai_chat_image_option(body_json, &mut image_options, "input_fidelity");
    copy_openai_chat_image_option(body_json, &mut image_options, "partial_images");

    let mut body = serde_json::Map::new();
    let requested_model = requested_model.trim();
    if requested_model.is_empty() {
        return None;
    }
    body.insert(
        "model".to_string(),
        Value::String(requested_model.to_string()),
    );
    body.insert("prompt".to_string(), Value::String(prompt));
    body.extend(image_options.clone());
    if operation == "edit" {
        let image_urls = openai_image_inputs_as_api_urls(&images);
        if image_urls.len() != images.len() {
            return None;
        }
        body.insert("images".to_string(), Value::Array(image_urls));
    }
    if upstream_is_stream {
        body.insert("stream".to_string(), Value::Bool(true));
    }
    if let Some(user) = body_json
        .get("user")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        body.insert("user".to_string(), Value::String(user.to_string()));
    }

    let mut summary = serde_json::Map::new();
    summary.insert(
        "operation".to_string(),
        Value::String(operation.to_string()),
    );
    for key in ["output_format", "partial_images", "size", "quality"] {
        if let Some(value) = image_options.get(key) {
            summary.insert(key.to_string(), value.clone());
        }
    }
    Some((Value::Object(body), Value::Object(summary)))
}

pub fn copy_openai_chat_image_option(
    body_json: &Value,
    image_options: &mut serde_json::Map<String, Value>,
    key: &str,
) {
    if let Some(value) = body_json.get(key) {
        image_options.insert(key.to_string(), value.clone());
    }
}

pub fn collect_openai_chat_image_prompt_and_images(
    body_json: &Value,
) -> Option<(String, Vec<Value>)> {
    let messages = body_json.get("messages").and_then(Value::as_array)?;
    let mut prompt_parts = Vec::new();
    let mut images = Vec::new();
    for message in messages.iter().filter_map(Value::as_object) {
        let role = message
            .get("role")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        let content = message.get("content");
        if matches!(role, "system" | "developer" | "user") {
            if let Some(text) = crate::api::extract_openai_text_content(content)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
            {
                prompt_parts.push(text);
            }
        }
        if role == "user" {
            collect_openai_chat_image_inputs(content, &mut images);
        }
    }
    let prompt = prompt_parts.join("\n").trim().to_string();
    (!prompt.is_empty()).then_some((prompt, images))
}

pub fn collect_openai_chat_image_inputs(content: Option<&Value>, images: &mut Vec<Value>) {
    let Some(parts) = content.and_then(Value::as_array) else {
        return;
    };
    for part in parts.iter().filter_map(Value::as_object) {
        let part_type = part
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if matches!(part_type, "image_url" | "input_image") {
            if let Some(url) = part
                .get("image_url")
                .and_then(|value| {
                    value
                        .as_str()
                        .or_else(|| value.get("url").and_then(Value::as_str))
                })
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                images.push(json!({
                    "type": "input_image",
                    "image_url": url,
                }));
            } else if let Some(file_id) = part
                .get("file_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                images.push(json!({
                    "type": "input_image",
                    "file_id": file_id,
                }));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Shared OpenAI image bridge helpers
// (used by both the Chat and the Responses planners)
// ---------------------------------------------------------------------------

pub fn openai_image_operation_from_summary(
    summary: &Value,
) -> Option<crate::api::OpenAiImageOperation> {
    match summary.get("operation")?.as_str()? {
        "generate" => Some(crate::api::OpenAiImageOperation::Generate),
        "edit" => Some(crate::api::OpenAiImageOperation::Edit),
        _ => None,
    }
}

pub fn openai_image_inputs_as_api_urls(images: &[Value]) -> Vec<Value> {
    images
        .iter()
        .filter_map(|image| {
            image
                .get("image_url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| json!({ "image_url": value }))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// OpenAI tool-continuation introspection
// (from planner `standard/openai/responses/decision/request.rs`)
// ---------------------------------------------------------------------------

pub fn response_function_tool_names(body: &Value) -> Vec<String> {
    body.get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|tool| tool.get("type").and_then(Value::as_str) == Some("function"))
        .filter_map(|tool| tool.get("name").and_then(Value::as_str))
        .map(ToOwned::to_owned)
        .collect()
}

pub fn chat_function_tool_names(body: &Value) -> Vec<String> {
    body.get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|tool| {
            tool.get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
        })
        .map(ToOwned::to_owned)
        .collect()
}

pub fn response_input_call_ids(body: &Value) -> Vec<String> {
    body.get("input")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| {
            matches!(
                item.get("type").and_then(Value::as_str),
                Some("function_call" | "function_call_output")
            )
        })
        .filter_map(|item| item.get("call_id").and_then(Value::as_str))
        .map(ToOwned::to_owned)
        .collect()
}

pub fn chat_message_call_ids(body: &Value) -> Vec<String> {
    let mut call_ids = Vec::new();
    for message in body
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(tool_calls) = message.get("tool_calls").and_then(Value::as_array) {
            call_ids.extend(
                tool_calls
                    .iter()
                    .filter_map(|tool_call| tool_call.get("id").and_then(Value::as_str))
                    .map(ToOwned::to_owned),
            );
        }
        if let Some(tool_call_id) = message.get("tool_call_id").and_then(Value::as_str) {
            call_ids.push(tool_call_id.to_string());
        }
    }
    call_ids
}

// ---------------------------------------------------------------------------
// OpenAI Responses -> OpenAI Image bridge
// (from planner `standard/openai/responses/decision/request.rs`)
// ---------------------------------------------------------------------------

pub fn build_openai_image_provider_body_from_openai_responses_body(
    body_json: &Value,
    requested_model: &str,
    upstream_is_stream: bool,
) -> Option<(Value, Value)> {
    let object = body_json.as_object()?;
    let tool = openai_responses_image_generation_tool(object);
    let (prompt, images) = collect_openai_responses_image_prompt_and_images(object.get("input"))?;
    let operation = if images.is_empty() {
        crate::api::OpenAiImageOperation::Generate
    } else {
        crate::api::OpenAiImageOperation::Edit
    };
    if let Some(action) = tool
        .as_ref()
        .and_then(|tool| tool.get("action"))
        .and_then(Value::as_str)
    {
        let expected = operation.as_str();
        if !action.trim().eq_ignore_ascii_case(expected) {
            return None;
        }
    }

    let mut body = serde_json::Map::new();
    let requested_model = requested_model.trim();
    if requested_model.is_empty() {
        return None;
    }
    body.insert(
        "model".to_string(),
        Value::String(requested_model.to_string()),
    );
    body.insert("prompt".to_string(), Value::String(prompt));
    for key in [
        "background",
        "quality",
        "size",
        "output_format",
        "output_compression",
        "moderation",
        "input_fidelity",
        "partial_images",
        "n",
        "user",
    ] {
        if let Some(value) = tool
            .as_ref()
            .and_then(|tool| tool.get(key))
            .or_else(|| object.get(key))
        {
            body.insert(key.to_string(), value.clone());
        }
    }
    if operation == crate::api::OpenAiImageOperation::Edit {
        let image_urls = openai_image_inputs_as_api_urls(&images);
        if image_urls.len() != images.len() {
            return None;
        }
        body.insert("images".to_string(), Value::Array(image_urls));
    }
    if upstream_is_stream {
        body.insert("stream".to_string(), Value::Bool(true));
    }
    let mut summary = serde_json::Map::new();
    summary.insert(
        "operation".to_string(),
        Value::String(operation.as_str().to_string()),
    );
    for key in ["output_format", "partial_images", "size", "quality"] {
        let tool_value = tool.as_ref().and_then(|tool| tool.get(key));
        if let Some(value) = tool_value.or_else(|| object.get(key)) {
            summary.insert(key.to_string(), value.clone());
        }
    }

    Some((Value::Object(body), Value::Object(summary)))
}

pub fn openai_responses_image_generation_tool(
    object: &serde_json::Map<String, Value>,
) -> Option<serde_json::Map<String, Value>> {
    object
        .get("tools")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(Value::as_object)
        .find(|tool| {
            tool.get("type")
                .and_then(Value::as_str)
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("image_generation"))
        })
        .cloned()
}

pub fn collect_openai_responses_image_prompt_and_images(
    input: Option<&Value>,
) -> Option<(String, Vec<Value>)> {
    let input = input?;
    let mut prompt_parts = Vec::new();
    let mut images = Vec::new();
    collect_openai_responses_image_input(input, &mut prompt_parts, &mut images);
    let prompt = prompt_parts.join("\n").trim().to_string();
    (!prompt.is_empty()).then_some((prompt, images))
}

pub fn collect_openai_responses_image_input(
    value: &Value,
    prompt_parts: &mut Vec<String>,
    images: &mut Vec<Value>,
) {
    match value {
        Value::String(text) => {
            let text = text.trim();
            if !text.is_empty() {
                prompt_parts.push(text.to_string());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_openai_responses_image_input(item, prompt_parts, images);
            }
        }
        Value::Object(object) => {
            let item_type = object
                .get("type")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if matches!(item_type, "input_text" | "text") {
                if let Some(text) = object
                    .get("text")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    prompt_parts.push(text.to_string());
                }
            } else if matches!(item_type, "input_image" | "image_url") {
                collect_openai_image_input_object(object, images);
            }
            if let Some(content) = object.get("content") {
                collect_openai_responses_image_input(content, prompt_parts, images);
            }
        }
        _ => {}
    }
}

pub fn collect_openai_image_input_object(
    object: &serde_json::Map<String, Value>,
    images: &mut Vec<Value>,
) {
    if let Some(url) = object
        .get("image_url")
        .and_then(|value| {
            value
                .as_str()
                .or_else(|| value.get("url").and_then(Value::as_str))
        })
        .or_else(|| object.get("url").and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        images.push(json!({
            "type": "input_image",
            "image_url": url,
        }));
    } else if let Some(file_id) = object
        .get("file_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        images.push(json!({
            "type": "input_image",
            "file_id": file_id,
        }));
    }
}

// ---------------------------------------------------------------------------
// Gemini file object naming (from planner `specialized/files/request.rs`)
// ---------------------------------------------------------------------------

pub fn normalize_gemini_file_name_from_path(path: &str) -> Option<String> {
    let suffix = path.strip_prefix("/v1beta/files/")?.trim_matches('/');
    let suffix = suffix.strip_suffix(":download").unwrap_or(suffix).trim();
    let suffix = suffix.strip_prefix("files/").unwrap_or(suffix).trim();
    if suffix.is_empty() || suffix.contains('/') {
        return None;
    }
    Some(format!("files/{suffix}"))
}

// ---------------------------------------------------------------------------
// Candidate API-format expansion for OpenAI image planning
// (from planner `specialized/image/support.rs`)
// ---------------------------------------------------------------------------

/// OpenAI image requests may fall back to a Gemini generate-content candidate,
/// so the candidate API-format expansion is widened for that client format.
pub fn image_candidate_api_formats(api_format: &str) -> Vec<&'static str> {
    if api_format.trim().eq_ignore_ascii_case("openai:image") {
        vec!["openai:image", "gemini:generate_content"]
    } else {
        crate::api::request_candidate_api_formats(api_format, false)
    }
}

// ---------------------------------------------------------------------------
// Provider response-encoding policy (from planner `redaction.rs`)
// ---------------------------------------------------------------------------

/// A redacted request is answered unencoded: the caller rewrites
/// `accept-encoding` to `identity` when the request was redacted.
pub fn request_identity_response_encoding_when_redacted(
    headers: &mut BTreeMap<String, String>,
    redacted: bool,
) {
    if redacted {
        headers.insert("accept-encoding".to_string(), "identity".to_string());
    }
}

// ---------------------------------------------------------------------------
// Codex request compression policy (from planner `request_gzip.rs`)
// ---------------------------------------------------------------------------

/// Only the Codex Responses endpoint supports the backend request-compression
/// contract; the compact endpoint is excluded elsewhere.
pub fn is_codex_request_compression_api_format(api_format: &str) -> bool {
    crate::api::normalize_api_format_alias(api_format) == "openai:responses"
}

// ---------------------------------------------------------------------------
// Pinned Responses WebSocket identity (from planner
// `standard/openai/responses/mod.rs`)
// ---------------------------------------------------------------------------

pub fn non_empty_decision_identity(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

// ---------------------------------------------------------------------------
// Stream accept-mode resolution (from planner
// `standard/openai/plan_builders/stream.rs`)
// ---------------------------------------------------------------------------

pub fn effective_stream_accept_mode(
    payload_upstream_is_stream: bool,
    provider_request_body: &Value,
) -> bool {
    payload_upstream_is_stream
        || provider_request_body
            .as_object()
            .and_then(|body| body.get("stream"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Candidate API-format planning set (from planner `candidate_source.rs`)
// ---------------------------------------------------------------------------

/// A Responses compaction request carries the OpenAI-only `compaction_trigger`
/// control item.  It must stay on an OpenAI Responses endpoint: treating it as
/// an ordinary cross-format request would make Gemini/Claude candidates look
/// eligible and defer the inevitable lossy-conversion failure until payload
/// construction.
pub fn request_candidate_api_formats_for_operation(
    client_api_format: &str,
    require_streaming: bool,
    request_operation: Option<&str>,
) -> Vec<String> {
    let candidate_api_formats =
        crate::api::request_candidate_api_formats(client_api_format, require_streaming)
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();

    restrict_candidate_api_formats_for_operation(
        client_api_format,
        request_operation,
        candidate_api_formats,
    )
}

pub fn restrict_candidate_api_formats_for_operation(
    client_api_format: &str,
    request_operation: Option<&str>,
    candidate_api_formats: Vec<String>,
) -> Vec<String> {
    let is_responses_compaction = request_operation.is_some_and(|operation| {
        operation.eq_ignore_ascii_case(crate::OPENAI_RESPONSES_OPERATION_COMPACT)
    });
    let is_standard_responses_client =
        crate::api::normalize_api_format_alias(client_api_format) == "openai:responses";
    if !(is_responses_compaction && is_standard_responses_client) {
        return candidate_api_formats;
    }

    candidate_api_formats
        .into_iter()
        .filter(|candidate_api_format| {
            crate::api::normalize_api_format_alias(candidate_api_format) == "openai:responses"
        })
        .collect()
}

/// Candidate/client API-format comparison honoring alias matching when the
/// planner is configured for it.
pub fn matches_client_api_format(
    use_api_format_alias_match: bool,
    candidate_api_format: &str,
    client_api_format: &str,
) -> bool {
    if use_api_format_alias_match {
        crate::api::api_format_alias_matches(candidate_api_format, client_api_format)
    } else {
        candidate_api_format == client_api_format
    }
}

// ---------------------------------------------------------------------------
// Codex model catalog projection (from planner `standard/codex.rs`)
// ---------------------------------------------------------------------------

pub fn codex_model_capabilities(
    provider_type: &str,
    provider_api_format: &str,
    provider_model: &str,
    source_model: &str,
    upstream_metadata: Option<&Value>,
) -> Option<crate::api::CodexResponsesModelCapabilities> {
    let uses_codex_model_catalog =
        crate::api::is_openai_responses_family_format(provider_api_format)
            || crate::api::api_format_alias_matches(provider_api_format, "openai:search");
    if !provider_type.trim().eq_ignore_ascii_case("codex") || !uses_codex_model_catalog {
        return None;
    }
    Some(crate::api::resolve_codex_responses_model_capabilities(
        provider_model,
        source_model,
        upstream_metadata,
    ))
}

#[cfg(test)]
mod deepseek_tests {
    use serde_json::json;

    use crate::planner_pure::{
        apply_deepseek_tool_call_thinking_compat, is_deepseek_provider,
        openai_responses_reasoning_replay_policy,
    };

    #[test]
    fn xai_reasoning_policy_comes_from_provider_type() {
        assert_eq!(
            openai_responses_reasoning_replay_policy(
                "xai",
                "https://custom.example/v1",
                "grok-4.6"
            ),
            crate::OpenAiResponsesReasoningReplayPolicy::XaiEncrypted
        );
        assert_eq!(
            openai_responses_reasoning_replay_policy(
                "openai",
                "https://custom.example/v1",
                "grok-4.6"
            ),
            crate::OpenAiResponsesReasoningReplayPolicy::OpenAiItemIds
        );
    }

    #[test]
    fn detects_deepseek_provider_only_by_official_host() {
        assert!(!is_deepseek_provider(
            "deepseek",
            "https://relay.example.com"
        ));
        assert!(is_deepseek_provider(
            "custom",
            "https://api.deepseek.com/v1"
        ));
        assert!(is_deepseek_provider("custom", "api.deepseek.com/v1"));
        assert!(is_deepseek_provider("custom", "api.deepseek.com:443/v1"));
        assert!(!is_deepseek_provider("custom", "https://deepseek.com"));
        assert!(!is_deepseek_provider("custom", "deepseek.com/v1"));
        assert!(is_deepseek_provider(
            "custom",
            " HTTPS://API.DEEPSEEK.COM:443/beta "
        ));
        assert!(!is_deepseek_provider(
            "deepseek",
            "https://other.deepseek.com/v1"
        ));
        assert!(!is_deepseek_provider(
            "custom",
            "https://example.com/deepseek"
        ));
        assert!(!is_deepseek_provider(
            "custom",
            "https://api.deepseek.com.evil.example/v1"
        ));
        assert!(!is_deepseek_provider(
            "custom",
            "https://api.deepseek.com@evil.example/v1"
        ));
        assert!(!is_deepseek_provider(
            "custom",
            "https://evil.example/path@api.deepseek.com/v1"
        ));
        assert!(!is_deepseek_provider(
            "custom",
            "https://evil.example/?relay=@api.deepseek.com"
        ));
        assert!(!is_deepseek_provider("custom", "ftp://api.deepseek.com/v1"));
        assert!(!is_deepseek_provider("deepseek", ""));
        assert_eq!(
            openai_responses_reasoning_replay_policy(
                "deepseek",
                "https://deepseek.com/v1",
                "deepseek-chat",
            ),
            crate::api::OpenAiResponsesReasoningReplayPolicy::OpenAiItemIds
        );
        assert_eq!(
            openai_responses_reasoning_replay_policy(
                "custom",
                "https://api.deepseek.com/v1",
                "deepseek-v4-flash",
            ),
            crate::api::OpenAiResponsesReasoningReplayPolicy::DeepSeekOpaque
        );
        assert_eq!(
            openai_responses_reasoning_replay_policy(
                "openai",
                "https://api.openai.com/v1",
                "gpt-5.6-sol",
            ),
            crate::api::OpenAiResponsesReasoningReplayPolicy::OpenAiItemIds
        );
        assert_eq!(
            openai_responses_reasoning_replay_policy(
                "custom",
                "https://api.b.ai/v1",
                "deepseek-v4-flash",
            ),
            crate::api::OpenAiResponsesReasoningReplayPolicy::OpenAiItemIds
        );
        assert_eq!(
            openai_responses_reasoning_replay_policy(
                "custom",
                "https://api.b.ai/v1",
                "not-deepseek-compatible",
            ),
            crate::api::OpenAiResponsesReasoningReplayPolicy::OpenAiItemIds
        );
    }

    #[test]
    fn official_deepseek_host_enables_compat_without_type_or_model_hints() {
        for base_url in [
            "https://api.deepseek.com/v1",
            "https://api.deepseek.com/beta",
        ] {
            let mut body = json!({
                "model": "mapped-model",
                "messages": [{"role": "assistant", "content": "answer"}]
            });

            apply_deepseek_tool_call_thinking_compat(
                &mut body,
                "custom",
                base_url,
                "openai:chat",
                None,
            );

            assert_eq!(body["thinking"]["type"], "enabled");
            assert_eq!(
                openai_responses_reasoning_replay_policy("custom", base_url, "mapped-model"),
                crate::api::OpenAiResponsesReasoningReplayPolicy::DeepSeekOpaque
            );
        }
    }

    #[test]
    fn custom_deepseek_host_preserves_production_shaped_opaque_reasoning_replay() {
        let reasoning_items = (0..66)
            .map(|index| {
                json!({
                    "type": "reasoning",
                    "encrypted_content": format!("550e8400-e29b-41d4-a716-{index:012}"),
                    "content": [{
                        "type": "reasoning_text",
                        "text": format!("opaque DeepSeek reasoning {index}")
                    }]
                })
            })
            .collect::<Vec<_>>();
        let request = json!({
            "model": "deepseek-v4-flash",
            "input": reasoning_items.clone(),
            "future_request_field": {"preserve": true}
        });
        let replay_policy = openai_responses_reasoning_replay_policy(
            "custom",
            "https://api.deepseek.com/v1",
            "deepseek-v4-flash",
        );
        let mut provider_body = crate::api::build_standard_request_body_with_model_directives_and_request_headers_and_reasoning_replay_policy(
            &request,
            "openai:responses",
            "deepseek-v4-flash",
            "custom",
            "openai:responses",
            "/v1/responses",
            false,
            None,
            None,
            None,
            false,
            replay_policy,
        )
        .expect("custom DeepSeek Responses body should build");
        crate::api::finalize_openai_provider_request_with_codex_model_capabilities_and_reasoning_replay_policy(
            &mut provider_body,
            crate::api::OpenAiProviderRequestFinalization {
                source_api_format: "openai:responses",
                provider_api_format: "openai:responses",
                provider_type: "custom",
                provider_model: "deepseek-v4-flash",
                source_model: "deepseek-v4-flash",
                body_rules: None,
                upstream_is_stream: false,
                require_body_stream_field: false,
            },
            None,
            replay_policy,
        )
        .expect("custom DeepSeek finalization should accept opaque reasoning replay");
        assert_eq!(provider_body["input"].as_array().map(Vec::len), Some(66));
        assert_eq!(provider_body["future_request_field"]["preserve"], true);

        let mut deepseek = json!({"input": reasoning_items.clone()});
        let mut openai = json!({"input": reasoning_items});

        assert_eq!(
            crate::api::strip_incompatible_openai_responses_reasoning_items_with_policy(
                &mut deepseek,
                "openai:responses",
                openai_responses_reasoning_replay_policy(
                    "custom",
                    "https://api.deepseek.com/v1",
                    "deepseek-v4-flash",
                ),
            ),
            0
        );
        assert_eq!(deepseek["input"].as_array().map(Vec::len), Some(66));

        assert_eq!(
            crate::api::strip_incompatible_openai_responses_reasoning_items_with_policy(
                &mut openai,
                "openai:responses",
                openai_responses_reasoning_replay_policy(
                    "openai",
                    "https://api.openai.com/v1",
                    "gpt-5.6-sol",
                ),
            ),
            66
        );
        assert_eq!(openai["input"].as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn openai_chat_deepseek_enables_thinking_without_fabricating_reasoning() {
        let mut body = json!({
            "model": "deepseek-chat",
            "messages": [
                {"role": "user", "content": "hi"},
                {"role": "assistant", "content": null, "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "lookup", "arguments": "{}"}
                }]},
                {"role": "tool", "tool_call_id": "call_1", "content": "{}"}
            ]
        });

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "deepseek",
            "https://api.deepseek.com/v1",
            "openai:chat",
            None,
        );

        assert_eq!(body["thinking"]["type"], "enabled");
        assert!(body["messages"][1].get("reasoning_content").is_none());
    }

    #[test]
    fn custom_relay_deepseek_model_preserves_chat_request() {
        let mut body = json!({
            "model": "deepseek-v4-flash",
            "messages": [
                {"role": "user", "content": "inspect the repository"},
                {"role": "assistant", "content": null, "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "inspect", "arguments": "{}"}
                }]},
                {"role": "tool", "tool_call_id": "call_1", "content": "done"}
            ]
        });
        let original = body.clone();

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "custom",
            "https://api.b.ai/v1",
            "openai:chat",
            None,
        );

        assert_eq!(body, original);
    }

    #[test]
    fn third_party_hosts_ignore_deepseek_type_and_model_hints() {
        for provider_type in [
            "custom",
            "deepseek",
            "deepseek_openai",
            "deepseek_anthropic",
            "deepseek_compatible",
        ] {
            for provider_model in [
                "other-model",
                "deepseek-chat",
                "deepseek-reasoner",
                "deepseek-v3",
                "deepseek-v4-flash",
                "vendor/deepseek-chat",
                "vendor:deepseek-reasoner",
            ] {
                let base_url = "https://relay.example.com/v1";
                assert!(!is_deepseek_provider(provider_type, base_url));
                assert_eq!(
                    openai_responses_reasoning_replay_policy(
                        provider_type,
                        base_url,
                        provider_model
                    ),
                    crate::api::OpenAiResponsesReasoningReplayPolicy::OpenAiItemIds
                );

                for api_format in ["openai:chat", "claude:messages"] {
                    let original = json!({
                        "model": provider_model,
                        "messages": [{
                            "role": "assistant",
                            "content": "answer",
                            "reasoning_content": "original plan"
                        }]
                    });
                    let mut body = original.clone();

                    apply_deepseek_tool_call_thinking_compat(
                        &mut body,
                        provider_type,
                        base_url,
                        api_format,
                        None,
                    );

                    assert_eq!(
                        body, original,
                        "{provider_type} / {provider_model} / {api_format}"
                    );
                }
            }
        }
    }

    #[test]
    fn openai_chat_deepseek_preserves_history_without_tools() {
        let mut body = json!({
            "model": "deepseek-chat",
            "messages": [
                {"role": "user", "content": "Compare 9.11 and 9.8"},
                {
                    "role": "assistant",
                    "content": "9.8 is greater",
                    "reasoning_content": "Compare the decimal places.\n9.80 > 9.11."
                },
                {"role": "user", "content": "Explain again"},
                {"role": "assistant", "content": "Compare 9.80 with 9.11"}
            ]
        });
        let messages = body["messages"].clone();

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "deepseek",
            "https://api.deepseek.com/v1",
            "openai:chat",
            None,
        );

        assert_eq!(body["messages"], messages);
    }

    #[test]
    fn openai_chat_deepseek_preserves_reasoning_across_all_tool_turns() {
        let mut body = json!({
            "model": "deepseek-chat",
            "tools": [{
                "type": "function",
                "function": {
                    "name": "get_weather",
                    "parameters": {"type": "object", "properties": {}}
                }
            }],
            "messages": [
                {"role": "user", "content": "What is the weather?"},
                {
                    "role": "assistant",
                    "content": null,
                    "reasoning_content": "Check the weather before answering.\nKeep this full plan.",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {"name": "get_weather", "arguments": "{}"}
                    }]
                },
                {"role": "tool", "tool_call_id": "call_1", "content": "Cloudy"},
                {
                    "role": "assistant",
                    "content": "It is cloudy",
                    "reasoning_content": "The weather result is available; summarize it."
                },
                {"role": "user", "content": "Should I take an umbrella?"},
                {
                    "role": "assistant",
                    "content": "An umbrella may be useful",
                    "reasoning_content": "Use the previous weather result without another tool call."
                },
                {"role": "user", "content": "Why?"}
            ]
        });
        let messages = body["messages"].clone();
        let tools = body["tools"].clone();

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "deepseek",
            "https://api.deepseek.com/v1",
            "openai:chat",
            None,
        );

        assert_eq!(body["messages"], messages);
        assert_eq!(body["tools"], tools);
        assert_eq!(body["thinking"]["type"], "enabled");
    }

    #[test]
    fn openai_chat_deepseek_does_not_fabricate_missing_tool_reasoning() {
        for tools in [
            json!([]),
            json!([{
                "type": "function",
                "function": {
                    "name": "lookup",
                    "parameters": {"type": "object", "properties": {}}
                }
            }]),
        ] {
            let mut body = json!({
                "model": "deepseek-chat",
                "tools": tools,
                "messages": [
                    {"role": "user", "content": "hi"},
                    {"role": "assistant", "content": "missing"},
                    {"role": "assistant", "content": "null", "reasoning_content": null},
                    {"role": "assistant", "content": "empty", "reasoning_content": ""},
                    {"role": "assistant", "content": "answer", "reasoning_content": "original plan"}
                ]
            });
            let messages = body["messages"].clone();

            apply_deepseek_tool_call_thinking_compat(
                &mut body,
                "deepseek",
                "https://api.deepseek.com/v1",
                "openai:chat",
                None,
            );

            assert_eq!(body["messages"], messages);
        }
    }

    #[test]
    fn openai_chat_deepseek_preserves_reasoning_prefix_without_tools() {
        let mut body = json!({
            "model": "deepseek-chat",
            "messages": [
                {"role": "user", "content": "What is 1 + 1?"},
                {
                    "role": "assistant",
                    "prefix": true,
                    "content": "",
                    "reasoning_content": "Start by adding one to one."
                }
            ]
        });
        let messages = body["messages"].clone();

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "deepseek",
            "https://api.deepseek.com/beta",
            "openai:chat",
            None,
        );

        assert_eq!(body["messages"], messages);
        assert_eq!(body["thinking"]["type"], "enabled");
    }

    #[test]
    fn custom_relay_non_deepseek_model_is_not_rewritten() {
        let original = json!({
            "model": "not-deepseek-compatible",
            "messages": [{"role": "assistant", "content": "done"}]
        });
        let mut body = original.clone();

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "custom",
            "https://api.b.ai/v1",
            "openai:chat",
            None,
        );

        assert_eq!(body, original);
    }

    #[test]
    fn openai_chat_deepseek_honors_disabled_thinking() {
        let original = json!({"reasoning_effort": "none"});
        let mut body = json!({
            "model": "deepseek-chat",
            "reasoning_effort": "none",
            "messages": [
                {"role": "assistant", "content": "hi"}
            ]
        });

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "deepseek",
            "https://api.deepseek.com/v1",
            "openai:chat",
            Some(&original),
        );

        assert_eq!(body["thinking"]["type"], "disabled");
        assert!(body.get("reasoning_effort").is_none());
        assert!(body["messages"][0].get("reasoning_content").is_none());
    }

    #[test]
    fn claude_messages_deepseek_prepends_empty_thinking_block() {
        let mut body = json!({
            "model": "deepseek-3.2",
            "messages": [
                {"role": "user", "content": "hi"},
                {"role": "assistant", "content": [
                    {"type": "tool_use", "id": "call_1", "name": "lookup", "input": {}}
                ]}
            ]
        });

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "deepseek",
            "https://api.deepseek.com",
            "claude:messages",
            None,
        );

        assert_eq!(body["messages"][1]["content"][0]["type"], "thinking");
        assert_eq!(body["messages"][1]["content"][0]["thinking"], "");
        assert_eq!(body["messages"][1]["content"][1]["type"], "tool_use");
    }

    #[test]
    fn claude_messages_deepseek_converts_string_assistant_content_to_blocks() {
        let mut body = json!({
            "model": "deepseek-3.2",
            "messages": [{
                "role": "assistant",
                "content": "done"
            }]
        });

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "deepseek",
            "https://api.deepseek.com",
            "claude:messages",
            None,
        );

        assert_eq!(body["messages"][0]["content"][0]["type"], "thinking");
        assert_eq!(body["messages"][0]["content"][1]["type"], "text");
        assert_eq!(body["messages"][0]["content"][1]["text"], "done");
    }

    #[test]
    fn claude_messages_deepseek_preserves_existing_thinking_block() {
        let mut body = json!({
            "model": "deepseek-3.2",
            "messages": [{
                "role": "assistant",
                "content": [
                    {"type": "thinking", "thinking": "plan", "signature": "sig"},
                    {"type": "text", "text": "answer"}
                ]
            }]
        });

        apply_deepseek_tool_call_thinking_compat(
            &mut body,
            "deepseek",
            "https://api.deepseek.com",
            "claude:messages",
            None,
        );

        assert_eq!(body["messages"][0]["content"].as_array().unwrap().len(), 2);
        assert_eq!(body["messages"][0]["content"][0]["thinking"], "plan");
        assert_eq!(body["messages"][0]["content"][0]["signature"], "sig");
    }
}
