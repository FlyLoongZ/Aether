use super::*;

pub(crate) fn gemini_generation_config(value: Option<&Value>) -> CanonicalGenerationConfig {
    let Some(generation_config) = value.and_then(Value::as_object) else {
        return CanonicalGenerationConfig::default();
    };
    CanonicalGenerationConfig {
        max_tokens: gemini_value_by_case(generation_config, "maxOutputTokens", "max_output_tokens")
            .and_then(Value::as_u64),
        temperature: generation_config.get("temperature").and_then(Value::as_f64),
        top_p: gemini_value_by_case(generation_config, "topP", "top_p").and_then(Value::as_f64),
        top_k: gemini_value_by_case(generation_config, "topK", "top_k").and_then(Value::as_u64),
        stop_sequences: gemini_value_by_case(generation_config, "stopSequences", "stop_sequences")
            .and_then(openai_stop_to_vec),
        n: gemini_value_by_case(generation_config, "candidateCount", "candidate_count")
            .and_then(Value::as_u64),
        seed: generation_config.get("seed").and_then(Value::as_i64),
        ..CanonicalGenerationConfig::default()
    }
}

pub(crate) fn gemini_thinking_to_canonical(
    value: Option<&Value>,
) -> Option<CanonicalThinkingConfig> {
    let generation_config = value.and_then(Value::as_object)?;
    let thinking_config =
        gemini_value_by_case(generation_config, "thinkingConfig", "thinking_config")
            .and_then(Value::as_object)?;
    let budget_tokens = thinking_config
        .get("thinkingBudget")
        .or_else(|| thinking_config.get("thinking_budget"))
        .and_then(Value::as_u64);
    let thinking_level = thinking_config
        .get("thinkingLevel")
        .or_else(|| thinking_config.get("thinking_level"))
        .and_then(Value::as_str)
        .and_then(ReasoningEffort::parse)
        .map(ReasoningEffort::as_openai_chat_value);
    let mut extensions = BTreeMap::new();
    extensions.insert(
        "gemini".to_string(),
        json!({ "thinking_config": Value::Object(thinking_config.clone()) }),
    );
    if let Some(reasoning_effort) = budget_tokens
        .map(map_thinking_budget_to_openai_reasoning_effort)
        .or(thinking_level)
    {
        extensions.insert(
            "openai".to_string(),
            json!({ "reasoning_effort": reasoning_effort }),
        );
    }
    Some(CanonicalThinkingConfig {
        enabled: thinking_config
            .get("includeThoughts")
            .or_else(|| thinking_config.get("include_thoughts"))
            .and_then(Value::as_bool)
            .unwrap_or(true),
        budget_tokens,
        extensions,
    })
}

pub(crate) fn gemini_response_format_to_canonical(
    value: Option<&Value>,
) -> Option<CanonicalResponseFormat> {
    let generation_config = value.and_then(Value::as_object)?;
    let response_mime_type =
        gemini_value_by_case(generation_config, "responseMimeType", "response_mime_type")
            .and_then(Value::as_str)?;
    if response_mime_type != "application/json" {
        return None;
    }
    let json_schema = gemini_value_by_case(
        generation_config,
        "responseJsonSchema",
        "response_json_schema",
    )
    .cloned()
    .or_else(|| {
        gemini_value_by_case(generation_config, "responseSchema", "response_schema")
            .map(gemini_openapi_schema_to_json_schema)
    })
    .map(|schema| {
        json!({
            "name": "response_schema",
            "schema": schema,
        })
    });
    Some(CanonicalResponseFormat {
        format_type: if json_schema.is_some() {
            "json_schema".to_string()
        } else {
            "json_object".to_string()
        },
        json_schema,
        extensions: BTreeMap::new(),
    })
}

/// `parametersJsonSchema` is already standard JSON Schema; the legacy
/// `parameters` field is Gemini's OpenAPI subset with upper-case type names.
pub(crate) fn gemini_declaration_parameters_to_json_schema(
    declaration: &Map<String, Value>,
) -> Option<Value> {
    gemini_value_by_case(
        declaration,
        "parametersJsonSchema",
        "parameters_json_schema",
    )
    .cloned()
    .or_else(|| {
        declaration
            .get("parameters")
            .map(gemini_openapi_schema_to_json_schema)
    })
}

/// Gemini's OpenAPI-style `Schema` spells types in upper case (`OBJECT`,
/// `STRING`, ...); other protocols expect JSON Schema's lower-case names.
pub(crate) fn gemini_openapi_schema_to_json_schema(schema: &Value) -> Value {
    fn normalize(value: &mut Value) {
        match value {
            Value::Object(object) => {
                for (key, child) in object.iter_mut() {
                    if key == "type" {
                        match child {
                            Value::String(type_name) => lowercase_schema_type(type_name),
                            Value::Array(type_names) => {
                                for type_name in type_names.iter_mut() {
                                    if let Value::String(type_name) = type_name {
                                        lowercase_schema_type(type_name);
                                    }
                                }
                            }
                            other => normalize(other),
                        }
                    } else if key != "enum"
                        && key != "const"
                        && key != "default"
                        && key != "example"
                    {
                        normalize(child);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(normalize),
            _ => {}
        }
    }
    fn lowercase_schema_type(type_name: &mut String) {
        if matches!(
            type_name.as_str(),
            "OBJECT" | "STRING" | "INTEGER" | "NUMBER" | "BOOLEAN" | "ARRAY" | "NULL"
        ) {
            *type_name = type_name.to_ascii_lowercase();
        }
    }

    let mut schema = schema.clone();
    normalize(&mut schema);
    schema
}

pub(crate) type GeminiCanonicalTools = (
    Vec<CanonicalToolDefinition>,
    Vec<Value>,
    Option<Value>,
    Option<Value>,
    Option<Value>,
);

#[derive(Clone)]
pub(crate) struct GeminiGoogleSearchGrounding {
    pub source_field: &'static str,
    pub source_dialect: &'static str,
    pub legacy: bool,
    pub payload: Value,
    pub raw_payload: Value,
    pub output_payload: Value,
}

impl fmt::Debug for GeminiGoogleSearchGrounding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GeminiGoogleSearchGrounding")
            .field("source_field", &self.source_field)
            .field("source_dialect", &self.source_dialect)
            .field("legacy", &self.legacy)
            .field("payload_bytes", &debug_json_bytes(&self.payload))
            .field("raw_payload_bytes", &debug_json_bytes(&self.raw_payload))
            .field(
                "output_payload_bytes",
                &debug_json_bytes(&self.output_payload),
            )
            .finish()
    }
}

pub(crate) fn gemini_google_search_grounding(
    tool_object: &Map<String, Value>,
) -> Option<GeminiGoogleSearchGrounding> {
    for (field, source_dialect, legacy) in [
        ("googleSearch", "gemini_current", false),
        ("google_search", "gemini_current", false),
        ("googleSearchRetrieval", "vertex_legacy", true),
        ("google_search_retrieval", "vertex_legacy", true),
    ] {
        if let Some(raw_payload) = tool_object.get(field) {
            let raw_payload = normalize_gemini_tool_payload(raw_payload);
            let payload = lower_camelize_json_object_keys(&raw_payload);
            let output_payload = if legacy { json!({}) } else { payload.clone() };
            return Some(GeminiGoogleSearchGrounding {
                source_field: field,
                source_dialect,
                legacy,
                payload,
                raw_payload,
                output_payload,
            });
        }
    }
    None
}

pub(crate) fn gemini_google_search_grounding_extension(
    grounding: &GeminiGoogleSearchGrounding,
) -> Value {
    json!({
        "enabled": true,
        "source_field": grounding.source_field,
        "source_dialect": grounding.source_dialect,
        "payload": grounding.payload,
        "raw_payload": grounding.raw_payload,
        "legacy": grounding.legacy,
    })
}

pub(crate) fn normalize_gemini_tool_payload(payload: &Value) -> Value {
    match payload {
        Value::Null => json!({}),
        value => value.clone(),
    }
}

pub(crate) fn lower_camelize_json_object_keys(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(key, value)| {
                    (
                        snake_to_lower_camel(key),
                        lower_camelize_json_object_keys(value),
                    )
                })
                .collect(),
        ),
        Value::Array(items) => {
            Value::Array(items.iter().map(lower_camelize_json_object_keys).collect())
        }
        other => other.clone(),
    }
}

pub(crate) fn snake_to_lower_camel(key: &str) -> String {
    let mut output = String::with_capacity(key.len());
    let mut uppercase_next = false;
    for character in key.chars() {
        if character == '_' {
            uppercase_next = true;
            continue;
        }
        if uppercase_next {
            for uppercase in character.to_uppercase() {
                output.push(uppercase);
            }
            uppercase_next = false;
        } else {
            output.push(character);
        }
    }
    output
}

pub(crate) fn gemini_builtin_tool_portion(tool_object: &Map<String, Value>) -> Option<Value> {
    let builtin = tool_object
        .iter()
        .filter(|(key, _)| {
            key.as_str() != "functionDeclarations" && key.as_str() != "function_declarations"
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map<_, _>>();
    (!builtin.is_empty()).then_some(Value::Object(builtin))
}

pub(crate) fn gemini_tools_to_canonical(value: Option<&Value>) -> Option<GeminiCanonicalTools> {
    let Some(value) = value else {
        return Some((Vec::new(), Vec::new(), None, None, None));
    };
    let tools = value.as_array()?;
    let mut canonical = Vec::new();
    let mut builtin_tools = Vec::new();
    let mut web_search_options = None;
    let mut google_search_grounding = None;
    for tool in tools {
        let tool_object = tool.as_object()?;
        if let Some(grounding) = gemini_google_search_grounding(tool_object) {
            web_search_options = Some(json!({}));
            if google_search_grounding.is_none() {
                google_search_grounding =
                    Some(gemini_google_search_grounding_extension(&grounding));
            }
        }
        if let Some(builtin_tool) = gemini_builtin_tool_portion(tool_object) {
            builtin_tools.push(builtin_tool);
        }
        let declarations = tool_object
            .get("functionDeclarations")
            .or_else(|| tool_object.get("function_declarations"))
            .and_then(Value::as_array);
        let Some(declarations) = declarations else {
            continue;
        };
        for declaration in declarations {
            let declaration_object = declaration.as_object()?;
            let name = declaration_object
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())?;
            canonical.push(CanonicalToolDefinition {
                name: name.to_string(),
                description: declaration_object
                    .get("description")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                parameters: gemini_declaration_parameters_to_json_schema(declaration_object),
                strict: None,
                extensions: {
                    let mut extensions = gemini_extensions(
                        declaration_object,
                        &[
                            "name",
                            "description",
                            "parameters",
                            "parametersJsonSchema",
                            "parameters_json_schema",
                        ],
                    );
                    if let Some(parameters) = declaration_object.get("parameters").cloned() {
                        canonical_extension_object_mut(&mut extensions, "gemini")
                            .insert("raw_parameters".to_string(), parameters);
                    }
                    extensions
                },
            });
        }
    }
    Some((
        canonical,
        builtin_tools,
        web_search_options,
        Some(value.clone()),
        google_search_grounding,
    ))
}

pub(crate) fn gemini_tool_choice_to_canonical(
    value: Option<&Value>,
) -> Option<CanonicalToolChoice> {
    let tool_config = value?.as_object()?;
    let function_config = tool_config
        .get("functionCallingConfig")
        .or_else(|| tool_config.get("function_calling_config"))?
        .as_object()?;
    if let Some(name) = function_config
        .get("allowedFunctionNames")
        .or_else(|| function_config.get("allowed_function_names"))
        .and_then(Value::as_array)
        .and_then(|values| values.first())
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(CanonicalToolChoice::Tool {
            name: name.to_string(),
        });
    }
    match function_config
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase()
        .as_str()
    {
        "NONE" => Some(CanonicalToolChoice::None),
        "AUTO" => Some(CanonicalToolChoice::Auto),
        "ANY" | "REQUIRED" => Some(CanonicalToolChoice::Required),
        _ => None,
    }
}
