use super::*;

pub(crate) fn openai_generation_config(request: &Map<String, Value>) -> CanonicalGenerationConfig {
    CanonicalGenerationConfig {
        max_tokens: request
            .get("max_completion_tokens")
            .or_else(|| request.get("max_tokens"))
            .and_then(Value::as_u64),
        temperature: request.get("temperature").and_then(Value::as_f64),
        top_p: request.get("top_p").and_then(Value::as_f64),
        top_k: request.get("top_k").and_then(Value::as_u64),
        stop_sequences: request.get("stop").and_then(openai_stop_to_vec),
        n: request.get("n").and_then(Value::as_u64),
        presence_penalty: request.get("presence_penalty").and_then(Value::as_f64),
        frequency_penalty: request.get("frequency_penalty").and_then(Value::as_f64),
        seed: request.get("seed").and_then(Value::as_i64),
        logprobs: request.get("logprobs").and_then(Value::as_bool),
        top_logprobs: request.get("top_logprobs").and_then(Value::as_u64),
    }
}

pub(crate) fn openai_responses_generation_config(
    request: &Map<String, Value>,
) -> CanonicalGenerationConfig {
    let mut config = openai_generation_config(request);
    config.max_tokens = request.get("max_output_tokens").and_then(Value::as_u64);
    config
}

pub(crate) fn write_openai_generation_config(
    output: &mut Map<String, Value>,
    config: &CanonicalGenerationConfig,
) {
    if let Some(value) = config.max_tokens {
        output.insert("max_completion_tokens".to_string(), Value::from(value));
    }
    insert_f64(output, "temperature", config.temperature);
    insert_f64(output, "top_p", config.top_p);
    if let Some(value) = config.top_k {
        output.insert("top_k".to_string(), Value::from(value));
    }
    if let Some(values) = &config.stop_sequences {
        output.insert(
            "stop".to_string(),
            if values.len() == 1 {
                Value::String(values[0].clone())
            } else {
                Value::Array(values.iter().cloned().map(Value::String).collect())
            },
        );
    }
    if let Some(value) = config.n {
        output.insert("n".to_string(), Value::from(value));
    }
    insert_f64(output, "presence_penalty", config.presence_penalty);
    insert_f64(output, "frequency_penalty", config.frequency_penalty);
    if let Some(value) = config.seed {
        output.insert("seed".to_string(), Value::from(value));
    }
    if let Some(value) = config.logprobs {
        output.insert("logprobs".to_string(), Value::Bool(value));
    }
    if let Some(value) = config.top_logprobs {
        output.insert("top_logprobs".to_string(), Value::from(value));
    }
}

pub(crate) fn openai_tools_to_canonical(
    value: Option<&Value>,
) -> Option<Vec<CanonicalToolDefinition>> {
    let Some(value) = value else {
        return Some(Vec::new());
    };
    let tools = value.as_array()?;
    let mut canonical = Vec::new();
    for tool in tools {
        let tool_object = tool.as_object()?;
        let tool_type = tool_object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("function")
            .trim()
            .to_ascii_lowercase();
        if tool_type == "function" {
            let function = tool_object.get("function").and_then(Value::as_object)?;
            canonical.push(CanonicalToolDefinition {
                name: function.get("name").and_then(Value::as_str)?.to_string(),
                description: function
                    .get("description")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                parameters: function.get("parameters").cloned(),
                strict: function.get("strict").and_then(Value::as_bool),
                extensions: openai_extensions(tool_object, &["type", "function"]),
            });
        } else if tool_type == "custom" {
            let custom = tool_object.get("custom").and_then(Value::as_object)?;
            let name = custom
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())?;
            canonical.push(CanonicalToolDefinition {
                name: name.to_string(),
                description: custom
                    .get("description")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                parameters: custom.get("parameters").cloned(),
                strict: custom.get("strict").and_then(Value::as_bool),
                extensions: BTreeMap::from([("openai".to_string(), tool.clone())]),
            });
        } else {
            return None;
        }
    }
    Some(canonical)
}

pub(crate) fn openai_responses_tools_to_canonical(
    value: Option<&Value>,
) -> Option<Vec<CanonicalToolDefinition>> {
    let Some(value) = value else {
        return Some(Vec::new());
    };
    let tools = value.as_array()?;
    let mut canonical = Vec::new();
    for tool in tools {
        let tool_object = tool.as_object()?;
        let tool_type = tool_object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("function")
            .trim()
            .to_ascii_lowercase();
        if tool_type == "function" {
            if let Some(function) = tool_object.get("function").and_then(Value::as_object) {
                let name = function
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())?;
                let mut extensions =
                    openai_responses_extensions(tool_object, &["type", "function"]);
                let function_extensions = openai_responses_extensions(
                    function,
                    &["name", "description", "parameters", "strict"],
                );
                merge_tool_extensions(&mut extensions, function_extensions);
                canonical.push(CanonicalToolDefinition {
                    name: name.to_string(),
                    description: function
                        .get("description")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned),
                    parameters: function.get("parameters").cloned(),
                    strict: function.get("strict").and_then(Value::as_bool),
                    extensions,
                });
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
                parameters: tool_object.get("parameters").cloned(),
                strict: tool_object.get("strict").and_then(Value::as_bool),
                extensions: openai_responses_extensions(
                    tool_object,
                    &["type", "name", "description", "parameters", "strict"],
                ),
            });
        } else if tool_type == "custom" {
            let custom = tool_object.get("custom").and_then(Value::as_object);
            let name = tool_object
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| {
                    custom
                        .and_then(|value| value.get("name"))
                        .and_then(Value::as_str)
                })
                .map(str::trim)
                .filter(|value| !value.is_empty())?;
            let description = tool_object
                .get("description")
                .and_then(Value::as_str)
                .or_else(|| {
                    custom
                        .and_then(|value| value.get("description"))
                        .and_then(Value::as_str)
                })
                .map(ToOwned::to_owned);
            let parameters = tool_object
                .get("parameters")
                .or_else(|| custom.and_then(|value| value.get("parameters")))
                .filter(|value| value.is_object())
                .cloned();
            canonical.push(CanonicalToolDefinition {
                name: name.to_string(),
                description,
                parameters,
                strict: tool_object.get("strict").and_then(Value::as_bool),
                extensions: BTreeMap::from([(
                    OPENAI_RESPONSES_EXTENSION_NAMESPACE.to_string(),
                    tool.clone(),
                )]),
            });
        } else if tool_type.starts_with("web_search") {
            canonical.push(CanonicalToolDefinition {
                name: tool_type,
                description: None,
                parameters: None,
                strict: None,
                extensions: BTreeMap::from([(
                    OPENAI_RESPONSES_EXTENSION_NAMESPACE.to_string(),
                    tool.clone(),
                )]),
            });
        } else {
            let name = tool_object
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or(tool_type.as_str());
            canonical.push(CanonicalToolDefinition {
                name: name.to_string(),
                description: tool_object
                    .get("description")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                parameters: None,
                strict: None,
                extensions: BTreeMap::from([(
                    OPENAI_RESPONSES_EXTENSION_NAMESPACE.to_string(),
                    tool.clone(),
                )]),
            });
        }
    }
    Some(canonical)
}

pub(crate) fn merge_tool_extensions(
    target: &mut BTreeMap<String, Value>,
    source: BTreeMap<String, Value>,
) {
    for (namespace, value) in source {
        match (target.get_mut(&namespace), value) {
            (Some(Value::Object(target)), Value::Object(source)) => {
                target.extend(source);
            }
            (_, value) => {
                target.insert(namespace, value);
            }
        }
    }
}

pub(crate) fn canonical_tool_to_openai(tool: &CanonicalToolDefinition) -> Value {
    if let Some(raw) = tool
        .extensions
        .get("openai")
        .filter(|value| openai_tool_raw_type_is(value, "custom"))
    {
        return raw.clone();
    }
    if let Some(raw) = tool
        .extensions
        .get(OPENAI_RESPONSES_EXTENSION_NAMESPACE)
        .or_else(|| {
            tool.extensions
                .get(OPENAI_RESPONSES_LEGACY_EXTENSION_NAMESPACE)
        })
        .filter(|value| openai_tool_raw_type_is(value, "custom"))
    {
        return openai_responses_custom_tool_to_chat_tool(tool, raw);
    }
    let mut function = Map::new();
    function.insert("name".to_string(), Value::String(tool.name.clone()));
    if let Some(description) = &tool.description {
        function.insert(
            "description".to_string(),
            Value::String(description.clone()),
        );
    }
    if let Some(parameters) = &tool.parameters {
        function.insert("parameters".to_string(), parameters.clone());
    }
    if let Some(strict) = tool.strict {
        function.insert("strict".to_string(), Value::Bool(strict));
    }
    json!({
        "type": "function",
        "function": Value::Object(function),
    })
}

pub(crate) fn canonical_tool_is_openai_custom(tool: &CanonicalToolDefinition) -> bool {
    tool.extensions
        .get("openai")
        .or_else(|| tool.extensions.get(OPENAI_RESPONSES_EXTENSION_NAMESPACE))
        .or_else(|| {
            tool.extensions
                .get(OPENAI_RESPONSES_LEGACY_EXTENSION_NAMESPACE)
        })
        .is_some_and(|value| openai_tool_raw_type_is(value, "custom"))
}

pub(crate) fn openai_tool_raw_type_is(value: &Value, expected_type: &str) -> bool {
    value
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|tool_type| tool_type.eq_ignore_ascii_case(expected_type))
}

pub(crate) fn openai_responses_custom_tool_to_chat_tool(
    tool: &CanonicalToolDefinition,
    raw: &Value,
) -> Value {
    let mut custom = raw
        .get("custom")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(|| {
            raw.as_object()
                .map(|object| {
                    object
                        .iter()
                        .filter(|(key, _)| key.as_str() != "type")
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect()
                })
                .unwrap_or_default()
        });
    custom
        .entry("name".to_string())
        .or_insert_with(|| Value::String(tool.name.clone()));
    if let Some(description) = &tool.description {
        custom
            .entry("description".to_string())
            .or_insert_with(|| Value::String(description.clone()));
    }
    json!({
        "type": "custom",
        "custom": Value::Object(custom),
    })
}

pub(crate) fn openai_tool_choice_to_canonical(
    value: Option<&Value>,
) -> Option<CanonicalToolChoice> {
    match value {
        Some(Value::String(value)) => match value.as_str() {
            "auto" => Some(CanonicalToolChoice::Auto),
            "none" => Some(CanonicalToolChoice::None),
            "required" => Some(CanonicalToolChoice::Required),
            _ => None,
        },
        Some(Value::Object(object)) => object
            .get("function")
            .and_then(Value::as_object)
            .and_then(|function| function.get("name"))
            .and_then(Value::as_str)
            .or_else(|| {
                object
                    .get("custom")
                    .and_then(Value::as_object)
                    .and_then(|custom| custom.get("name"))
                    .and_then(Value::as_str)
            })
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|name| CanonicalToolChoice::Tool {
                name: name.to_string(),
            }),
        _ => None,
    }
}

pub(crate) fn openai_responses_tool_choice_to_canonical(
    value: Option<&Value>,
) -> Option<CanonicalToolChoice> {
    match value {
        Some(Value::String(value)) => match value.as_str() {
            "auto" => Some(CanonicalToolChoice::Auto),
            "none" => Some(CanonicalToolChoice::None),
            "required" => Some(CanonicalToolChoice::Required),
            _ => None,
        },
        Some(Value::Object(object)) => {
            let choice_type = object
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if choice_type == "function" {
                object
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        object
                            .get("function")
                            .and_then(Value::as_object)
                            .and_then(|function| function.get("name"))
                            .and_then(Value::as_str)
                    })
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(|name| CanonicalToolChoice::Tool {
                        name: name.to_string(),
                    })
            } else if choice_type == "custom" {
                object
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        object
                            .get("custom")
                            .and_then(Value::as_object)
                            .and_then(|custom| custom.get("name"))
                            .and_then(Value::as_str)
                    })
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(|name| CanonicalToolChoice::Tool {
                        name: name.to_string(),
                    })
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(crate) fn canonical_tool_choice_to_openai(choice: &CanonicalToolChoice) -> Value {
    match choice {
        CanonicalToolChoice::Auto => Value::String("auto".to_string()),
        CanonicalToolChoice::None => Value::String("none".to_string()),
        CanonicalToolChoice::Required => Value::String("required".to_string()),
        CanonicalToolChoice::Tool { name } => json!({
            "type": "function",
            "function": { "name": name },
        }),
    }
}

pub(crate) fn openai_tool_choice_raw_to_chat(value: &Value) -> Value {
    let Some(object) = value.as_object() else {
        return value.clone();
    };
    match object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "function" => {
            raw_named_tool_choice_to_chat(object, "function").unwrap_or_else(|| value.clone())
        }
        "custom" => {
            raw_named_tool_choice_to_chat(object, "custom").unwrap_or_else(|| value.clone())
        }
        "allowed_tools" => raw_allowed_tool_choice_to_chat(object),
        _ => value.clone(),
    }
}

pub(crate) fn openai_tool_choice_raw_to_responses(value: &Value) -> Value {
    let Some(object) = value.as_object() else {
        return value.clone();
    };
    match object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "function" => {
            raw_named_tool_choice_to_responses(object, "function").unwrap_or_else(|| value.clone())
        }
        "custom" => {
            raw_named_tool_choice_to_responses(object, "custom").unwrap_or_else(|| value.clone())
        }
        "allowed_tools" => raw_allowed_tool_choice_to_responses(object),
        _ => value.clone(),
    }
}

pub(crate) fn raw_named_tool_choice_to_chat(
    object: &Map<String, Value>,
    tool_type: &str,
) -> Option<Value> {
    let name = raw_tool_choice_name(object, tool_type)?;
    let mut named_tool = Map::new();
    named_tool.insert("name".to_string(), Value::String(name));
    let mut out = Map::new();
    out.insert("type".to_string(), Value::String(tool_type.to_string()));
    out.insert(tool_type.to_string(), Value::Object(named_tool));
    Some(Value::Object(out))
}

pub(crate) fn raw_named_tool_choice_to_responses(
    object: &Map<String, Value>,
    tool_type: &str,
) -> Option<Value> {
    let name = raw_tool_choice_name(object, tool_type)?;
    Some(json!({
        "type": tool_type,
        "name": name,
    }))
}

pub(crate) fn raw_tool_choice_name(object: &Map<String, Value>, tool_type: &str) -> Option<String> {
    object
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| {
            object
                .get(tool_type)
                .and_then(Value::as_object)
                .and_then(|tool| tool.get("name"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn raw_allowed_tool_choice_to_chat(object: &Map<String, Value>) -> Value {
    let mut allowed = object
        .get("allowed_tools")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(|| raw_allowed_tool_choice_payload(object));
    if let Some(tools) = allowed.get("tools").and_then(Value::as_array) {
        allowed.insert(
            "tools".to_string(),
            Value::Array(tools.iter().map(raw_allowed_tool_to_chat).collect()),
        );
    }
    json!({
        "type": "allowed_tools",
        "allowed_tools": Value::Object(allowed),
    })
}

pub(crate) fn raw_allowed_tool_choice_to_responses(object: &Map<String, Value>) -> Value {
    let mut out = object
        .get("allowed_tools")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(|| raw_allowed_tool_choice_payload(object));
    out.insert(
        "type".to_string(),
        Value::String("allowed_tools".to_string()),
    );
    if let Some(tools) = out.get("tools").and_then(Value::as_array) {
        out.insert(
            "tools".to_string(),
            Value::Array(tools.iter().map(raw_allowed_tool_to_responses).collect()),
        );
    }
    Value::Object(out)
}

pub(crate) fn raw_allowed_tool_choice_payload(object: &Map<String, Value>) -> Map<String, Value> {
    object
        .iter()
        .filter(|(key, _)| key.as_str() != "type")
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

pub(crate) fn raw_allowed_tool_to_chat(value: &Value) -> Value {
    let Some(object) = value.as_object() else {
        return value.clone();
    };
    let tool_type = object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if tool_type == "function" || tool_type == "custom" {
        raw_named_tool_choice_to_chat(object, &tool_type).unwrap_or_else(|| value.clone())
    } else {
        value.clone()
    }
}

pub(crate) fn raw_allowed_tool_to_responses(value: &Value) -> Value {
    let Some(object) = value.as_object() else {
        return value.clone();
    };
    let tool_type = object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if tool_type == "function" || tool_type == "custom" {
        raw_named_tool_choice_to_responses(object, &tool_type).unwrap_or_else(|| value.clone())
    } else {
        value.clone()
    }
}
