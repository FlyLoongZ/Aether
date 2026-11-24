use super::*;

pub(crate) fn claude_generation_config(request: &Map<String, Value>) -> CanonicalGenerationConfig {
    CanonicalGenerationConfig {
        max_tokens: request.get("max_tokens").and_then(Value::as_u64),
        temperature: request.get("temperature").and_then(Value::as_f64),
        top_p: request.get("top_p").and_then(Value::as_f64),
        top_k: request.get("top_k").and_then(Value::as_u64),
        stop_sequences: request
            .get("stop")
            .or_else(|| request.get("stop_sequences"))
            .and_then(openai_stop_to_vec),
        ..CanonicalGenerationConfig::default()
    }
}

pub(crate) fn claude_tools_to_canonical(
    value: Option<&Value>,
) -> Option<(Vec<CanonicalToolDefinition>, Vec<Value>, Option<Value>)> {
    let Some(value) = value else {
        return Some((Vec::new(), Vec::new(), None));
    };
    let tools = value.as_array()?;
    let mut canonical = Vec::new();
    let mut builtin_tools = Vec::new();
    let mut web_search_options = None;
    for tool in tools {
        let tool_object = tool.as_object()?;
        let tool_type = tool_object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if tool_type.starts_with("web_search") {
            web_search_options = claude_web_search_tool_to_openai_options(tool_object);
            builtin_tools.push(tool.clone());
            continue;
        }
        let name = tool_object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())?;
        canonical.push(CanonicalToolDefinition {
            name: name.to_string(),
            description: tool_object
                .get("description")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            parameters: tool_object.get("input_schema").cloned(),
            strict: None,
            extensions: {
                let mut extensions = claude_extensions(
                    tool_object,
                    &["type", "name", "description", "input_schema"],
                );
                if let Some(input_schema) = tool_object.get("input_schema").cloned() {
                    canonical_extension_object_mut(&mut extensions, "claude")
                        .insert("raw_input_schema".to_string(), input_schema);
                }
                extensions
            },
        });
    }
    Some((canonical, builtin_tools, web_search_options))
}

pub(crate) fn claude_web_search_tool_to_openai_options(tool: &Map<String, Value>) -> Option<Value> {
    let mut options = Map::new();
    if let Some(max_uses) = tool.get("max_uses").and_then(Value::as_u64) {
        let search_context_size = if max_uses <= 1 {
            "low"
        } else if max_uses <= 5 {
            "medium"
        } else {
            "high"
        };
        options.insert(
            "search_context_size".to_string(),
            Value::String(search_context_size.to_string()),
        );
    }
    if let Some(user_location) = tool.get("user_location").and_then(Value::as_object) {
        let mut approximate = Map::new();
        for field in ["city", "country", "region", "timezone"] {
            if let Some(value) = user_location.get(field).cloned() {
                approximate.insert(field.to_string(), value);
            }
        }
        if !approximate.is_empty() {
            options.insert(
                "user_location".to_string(),
                json!({
                    "type": "approximate",
                    "approximate": approximate,
                }),
            );
        }
    }
    Some(Value::Object(options))
}

pub(crate) fn claude_tool_choice_to_canonical(
    value: Option<&Value>,
) -> Option<CanonicalToolChoice> {
    match value {
        Some(Value::String(value)) => match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(CanonicalToolChoice::Auto),
            "any" => Some(CanonicalToolChoice::Required),
            "none" => Some(CanonicalToolChoice::None),
            _ => None,
        },
        Some(Value::Object(object)) => {
            if let Some(name) = object.get("name").and_then(Value::as_str) {
                return Some(CanonicalToolChoice::Tool {
                    name: name.to_string(),
                });
            }
            match object
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "auto" => Some(CanonicalToolChoice::Auto),
                "any" => Some(CanonicalToolChoice::Required),
                "none" => Some(CanonicalToolChoice::None),
                "tool" => object.get("name").and_then(Value::as_str).map(|name| {
                    CanonicalToolChoice::Tool {
                        name: name.to_string(),
                    }
                }),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(crate) fn claude_parallel_tool_calls(value: Option<&Value>) -> Option<bool> {
    let object = value?.as_object()?;
    let choice_type = object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if choice_type == "none" {
        return None;
    }
    object
        .get("disable_parallel_tool_use")
        .and_then(Value::as_bool)
        .map(|value| !value)
}

pub(crate) fn claude_thinking_to_canonical(
    request: &Map<String, Value>,
) -> Option<CanonicalThinkingConfig> {
    let thinking = request.get("thinking").and_then(Value::as_object);
    let output_config = request.get("output_config").and_then(Value::as_object);
    if thinking.is_none() && output_config.is_none() {
        return None;
    }
    let mut extensions = BTreeMap::new();
    if let Some(thinking) = thinking {
        extensions.insert("claude".to_string(), Value::Object(thinking.clone()));
    }
    if let Some(output_config) = output_config {
        extensions
            .entry("claude".to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(object) = extensions.get_mut("claude").and_then(Value::as_object_mut) {
            object.insert(
                "output_config".to_string(),
                Value::Object(output_config.clone()),
            );
        }
    }
    if let Some(reasoning_effort) = output_config
        .and_then(|value| value.get("effort"))
        .and_then(Value::as_str)
        .and_then(claude_output_effort_to_openai_reasoning_effort)
        .or_else(|| {
            thinking
                .and_then(|value| value.get("budget_tokens"))
                .and_then(Value::as_u64)
                .map(map_thinking_budget_to_openai_reasoning_effort)
        })
    {
        extensions.insert(
            "openai".to_string(),
            json!({ "reasoning_effort": reasoning_effort }),
        );
    }
    Some(CanonicalThinkingConfig {
        enabled: thinking
            .and_then(|value| value.get("type"))
            .and_then(Value::as_str)
            .is_none_or(|value| value == "enabled"),
        budget_tokens: thinking
            .and_then(|value| value.get("budget_tokens"))
            .and_then(Value::as_u64),
        extensions,
    })
}

pub(crate) fn claude_output_effort_to_openai_reasoning_effort(value: &str) -> Option<&'static str> {
    ReasoningEffort::parse(value).map(ReasoningEffort::as_openai_chat_value)
}

pub(crate) fn canonical_openai_reasoning_effort(
    thinking: &CanonicalThinkingConfig,
) -> Option<&str> {
    thinking
        .extensions
        .get("openai")
        .and_then(|value| value.get("reasoning_effort"))
        .and_then(Value::as_str)
        .or_else(|| {
            openai_responses_extension(&thinking.extensions)
                .and_then(|value| value.get("effort"))
                .and_then(Value::as_str)
        })
}

