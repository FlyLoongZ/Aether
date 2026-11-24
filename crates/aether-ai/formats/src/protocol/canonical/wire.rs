use super::*;

pub(crate) fn openai_response_format_to_canonical(
    value: Option<&Value>,
) -> Option<CanonicalResponseFormat> {
    let object = value?.as_object()?;
    let format_type = object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("text")
        .to_string();
    let json_schema = openai_response_format_json_schema(object, &format_type);
    let excluded_fields =
        if json_schema.is_some() && format_type.eq_ignore_ascii_case("json_schema") {
            &[
                "type",
                "json_schema",
                "name",
                "description",
                "schema",
                "strict",
            ][..]
        } else {
            &["type", "json_schema"][..]
        };
    Some(CanonicalResponseFormat {
        format_type,
        json_schema,
        extensions: openai_extensions(object, excluded_fields),
    })
}

pub(crate) fn openai_response_format_json_schema(
    object: &Map<String, Value>,
    format_type: &str,
) -> Option<Value> {
    if let Some(json_schema) = object.get("json_schema").cloned() {
        return Some(json_schema);
    }
    if !format_type.eq_ignore_ascii_case("json_schema") {
        return None;
    }
    let mut schema = Map::new();
    for field in ["name", "description", "schema", "strict"] {
        if let Some(value) = object.get(field) {
            schema.insert(field.to_string(), value.clone());
        }
    }
    (!schema.is_empty()).then_some(Value::Object(schema))
}

pub(crate) fn canonical_response_format_to_openai(value: &CanonicalResponseFormat) -> Value {
    let mut output = Map::new();
    output.insert("type".to_string(), Value::String(value.format_type.clone()));
    if let Some(json_schema) = &value.json_schema {
        output.insert("json_schema".to_string(), json_schema.clone());
    }
    Value::Object(output)
}

pub(crate) fn canonical_response_format_to_openai_responses(
    value: &CanonicalResponseFormat,
) -> Value {
    let mut output = Map::new();
    output.insert("type".to_string(), Value::String(value.format_type.clone()));
    if let Some(json_schema) = &value.json_schema {
        if value.format_type.eq_ignore_ascii_case("json_schema") {
            if let Some(schema_object) = json_schema.as_object() {
                output.extend(schema_object.clone());
            } else {
                output.insert("schema".to_string(), json_schema.clone());
            }
        } else {
            output.insert("json_schema".to_string(), json_schema.clone());
        }
    }
    Value::Object(output)
}

pub(crate) fn openai_finish_reason_to_canonical(
    value: Option<&str>,
) -> Option<CanonicalStopReason> {
    Some(match value? {
        "stop" => CanonicalStopReason::EndTurn,
        "length" => CanonicalStopReason::MaxTokens,
        "tool_calls" | "function_call" => CanonicalStopReason::ToolUse,
        "content_filter" => CanonicalStopReason::ContentFiltered,
        _ => CanonicalStopReason::Unknown,
    })
}

pub(crate) fn claude_stop_reason_to_canonical(value: Option<&str>) -> Option<CanonicalStopReason> {
    Some(match value? {
        "end_turn" => CanonicalStopReason::EndTurn,
        "max_tokens" => CanonicalStopReason::MaxTokens,
        "stop_sequence" => CanonicalStopReason::StopSequence,
        "tool_use" => CanonicalStopReason::ToolUse,
        "pause_turn" => CanonicalStopReason::PauseTurn,
        "refusal" => CanonicalStopReason::Refusal,
        "content_filtered" => CanonicalStopReason::ContentFiltered,
        _ => CanonicalStopReason::Unknown,
    })
}

pub(crate) fn gemini_stop_reason_to_canonical(value: &str) -> Option<CanonicalStopReason> {
    Some(match value.trim().to_ascii_uppercase().as_str() {
        "STOP" => CanonicalStopReason::EndTurn,
        "MAX_TOKENS" => CanonicalStopReason::MaxTokens,
        "SAFETY"
        | "RECITATION"
        | "LANGUAGE"
        | "BLOCKLIST"
        | "PROHIBITED_CONTENT"
        | "SPII"
        | "IMAGE_SAFETY"
        | "IMAGE_PROHIBITED_CONTENT"
        | "IMAGE_RECITATION" => CanonicalStopReason::ContentFiltered,
        "OTHER" => CanonicalStopReason::Unknown,
        _ => CanonicalStopReason::Unknown,
    })
}

pub(crate) fn canonical_stop_reason_to_openai(value: Option<&CanonicalStopReason>) -> &'static str {
    match value {
        Some(CanonicalStopReason::MaxTokens) => "length",
        Some(CanonicalStopReason::ToolUse) => "tool_calls",
        Some(CanonicalStopReason::ContentFiltered | CanonicalStopReason::Refusal) => {
            "content_filter"
        }
        _ => "stop",
    }
}

pub(crate) fn canonical_stop_reason_to_claude(value: Option<&CanonicalStopReason>) -> &'static str {
    match value {
        Some(CanonicalStopReason::MaxTokens) => "max_tokens",
        Some(CanonicalStopReason::StopSequence) => "stop_sequence",
        Some(CanonicalStopReason::ToolUse) => "tool_use",
        Some(CanonicalStopReason::PauseTurn) => "pause_turn",
        Some(CanonicalStopReason::Refusal) => "refusal",
        Some(CanonicalStopReason::ContentFiltered) => "content_filtered",
        _ => "end_turn",
    }
}

pub(crate) fn openai_stop_to_vec(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::String(text) => Some(vec![text.clone()]),
        Value::Array(items) => Some(
            items
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect(),
        ),
        _ => None,
    }
}

pub(crate) fn parse_jsonish_value(value: Option<&Value>) -> Value {
    match value {
        Some(Value::String(text)) => {
            serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.clone()))
        }
        Some(value) => value.clone(),
        None => json!({}),
    }
}

pub(crate) fn openai_responses_tool_output_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub(crate) fn canonicalize_tool_arguments(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        _ => value.to_string(),
    }
}

pub(crate) fn split_data_url(
    value: Option<String>,
    fallback_media_type: Option<String>,
) -> (Option<String>, Option<String>, Option<String>) {
    let Some(value) = value else {
        return (fallback_media_type, None, None);
    };
    if let Some(rest) = value.strip_prefix("data:") {
        if let Some((media_type, data)) = rest.split_once(";base64,") {
            return (Some(media_type.to_string()), Some(data.to_string()), None);
        }
    }
    (fallback_media_type, None, Some(value))
}

pub(crate) fn media_data_or_url(
    media_type: &Option<String>,
    data: &Option<String>,
    url: &Option<String>,
) -> String {
    if let Some(data) = data {
        return format!(
            "data:{};base64,{}",
            media_type.as_deref().unwrap_or("application/octet-stream"),
            data
        );
    }
    url.clone().unwrap_or_default()
}

pub(crate) fn offset_openai_annotation_indices(annotation: &Value, offset: i64) -> Value {
    let Some(object) = annotation.as_object() else {
        return annotation.clone();
    };
    let mut adjusted = object.clone();
    for key in [
        "start_index",
        "end_index",
        "start_char",
        "end_char",
        "index",
    ] {
        if let Some(value) = adjusted.get(key).and_then(Value::as_i64) {
            adjusted.insert(key.to_string(), Value::from(value + offset));
        }
    }
    Value::Object(adjusted)
}

pub(crate) fn insert_f64(output: &mut Map<String, Value>, key: &str, value: Option<f64>) {
    if let Some(value) = value {
        if let Some(number) = serde_json::Number::from_f64(value) {
            output.insert(key.to_string(), Value::Number(number));
        }
    }
}

