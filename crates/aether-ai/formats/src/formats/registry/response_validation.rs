use super::*;

pub(super) fn validate_response_conversion(
    source_format: &str,
    target_format: &str,
    body: &Value,
    response: &CanonicalResponse,
) -> Result<(), FormatError> {
    let source = parse_format(source_format)?;
    let target = parse_format(target_format)?;
    if source == target {
        return Ok(());
    }

    validate_source_response_stop_enums(source, target, body)?;
    validate_response_content_has_no_unknown_blocks(source, target, response)?;
    validate_openai_responses_cross_format_response_extensions(source, target, response)?;
    validate_canonical_response_stop_reasons(source, target, response)
}

pub(super) fn validate_openai_responses_cross_format_response_extensions(
    source: FormatId,
    target: FormatId,
    response: &CanonicalResponse,
) -> Result<(), FormatError> {
    if !matches!(
        source,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) || matches!(
        target,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) {
        return Ok(());
    }

    validate_openai_responses_response_extension_namespace(
        source,
        target,
        "response",
        &response.extensions,
        |key, value| {
            matches!(key, "raw_status" | "incomplete_details")
                || (key == "output_text" && value.is_string())
                || (matches!(key, "created_at" | "completed_at")
                    && (value.is_number() || value.is_null()))
                || (key == "error" && value.is_null())
                || (target == FormatId::OpenAiChat && key == "service_tier")
        },
    )?;

    for output in &response.outputs {
        validate_openai_responses_message_item_provenance(source, target, &output.extensions)?;
        validate_openai_responses_response_extension_namespace(
            source,
            target,
            "output[]",
            &output.extensions,
            |key, _| key == "message_items",
        )?;
    }

    if let Some(usage) = &response.usage {
        validate_openai_responses_usage_extension_fields(source, target, &usage.extensions)?;
        validate_openai_responses_response_extension_namespace(
            source,
            target,
            "usage",
            &usage.extensions,
            |key, _| matches!(key, "input_tokens_details" | "output_tokens_details"),
        )?;
    }

    for block in &response.content {
        if let CanonicalContentBlock::Thinking {
            encrypted_content: Some(encrypted_content),
            ..
        } = block
        {
            if !encrypted_content.is_empty() {
                return openai_responses_lossy_response(
                    source,
                    target,
                    "output[].encrypted_content",
                    "target format cannot preserve encrypted OpenAI reasoning content",
                );
            }
        }
        let (location, extensions): (&str, &std::collections::BTreeMap<String, Value>) = match block
        {
            CanonicalContentBlock::Text { extensions, .. } => ("output[].content[]", extensions),
            CanonicalContentBlock::Thinking { extensions, .. } => {
                ("output[].reasoning", extensions)
            }
            CanonicalContentBlock::Image { extensions, .. }
            | CanonicalContentBlock::File { extensions, .. }
            | CanonicalContentBlock::Audio { extensions, .. } => ("output[].content[]", extensions),
            CanonicalContentBlock::ToolUse { extensions, .. } => {
                ("output[].function_call", extensions)
            }
            CanonicalContentBlock::ToolResult { extensions, .. } => {
                ("output[].function_call_output", extensions)
            }
            CanonicalContentBlock::Unknown { .. } => continue,
        };
        let has_chat_metadata_passthrough = extensions.iter().any(|(namespace, value)| {
            matches!(namespace.as_str(), "openai_responses" | "openai_cli")
                && value.as_object().is_some_and(|object| {
                    object.contains_key("internal_chat_message_metadata_passthrough")
                })
        });
        validate_openai_responses_response_extension_namespace(
            source,
            target,
            location,
            extensions,
            |key, value| match block {
                CanonicalContentBlock::Text { .. } => {
                    key == "annotations"
                        && (target == FormatId::OpenAiChat
                            || value.as_array().is_some_and(Vec::is_empty))
                }
                CanonicalContentBlock::Thinking { .. } => key == "item_type",
                CanonicalContentBlock::ToolUse { .. } => {
                    // Codex may attach a private Responses-to-Chat transport sidecar.
                    // Only a Chat target may intentionally consume the tool call while
                    // discarding that paired transport metadata.
                    matches!(key, "item_id" | "item_type" | "status")
                        || (target == FormatId::OpenAiChat
                            && (key == "internal_chat_message_metadata_passthrough"
                                || (key == "metadata" && has_chat_metadata_passthrough)))
                }
                CanonicalContentBlock::ToolResult { .. } => key == "item_type",
                CanonicalContentBlock::Image { .. }
                | CanonicalContentBlock::File { .. }
                | CanonicalContentBlock::Audio { .. } => key == "item_type",
                CanonicalContentBlock::Unknown { .. } => false,
            },
        )?;
    }
    Ok(())
}

pub(super) fn validate_openai_responses_message_item_provenance(
    source: FormatId,
    target: FormatId,
    extensions: &std::collections::BTreeMap<String, Value>,
) -> Result<(), FormatError> {
    for (namespace, value) in extensions {
        if !matches!(namespace.as_str(), "openai_responses" | "openai_cli") {
            continue;
        }
        let Some(message_items) = value
            .as_object()
            .and_then(|object| object.get("message_items"))
        else {
            continue;
        };
        let Some(message_items) = message_items.as_array() else {
            return openai_responses_lossy_response(
                source,
                target,
                "output[].message_items",
                "Responses message item provenance is not an array",
            );
        };
        for item in message_items {
            let Some(item) = item.as_object() else {
                return openai_responses_lossy_response(
                    source,
                    target,
                    "output[].message_items[]",
                    "Responses message item provenance entry is not an object",
                );
            };
            let output_index = item
                .get("output_index")
                .and_then(Value::as_u64)
                .map(|index| index.to_string())
                .unwrap_or_else(|| "?".to_string());
            let Some(fields) = item.get("fields").and_then(Value::as_object) else {
                return openai_responses_lossy_response(
                    source,
                    target,
                    &format!("output[{output_index}]"),
                    "Responses message item provenance fields are not an object",
                );
            };
            if let Some(field) = fields.keys().next() {
                return openai_responses_lossy_response(
                    source,
                    target,
                    &format!("output[{output_index}].{field}"),
                    "target format cannot preserve this Responses message item field",
                );
            }
        }
    }
    Ok(())
}

pub(super) fn validate_openai_responses_usage_extension_fields(
    source: FormatId,
    target: FormatId,
    extensions: &std::collections::BTreeMap<String, Value>,
) -> Result<(), FormatError> {
    for (namespace, value) in extensions {
        if !matches!(namespace.as_str(), "openai_responses" | "openai_cli") {
            continue;
        }
        let Some(usage) = value.as_object() else {
            continue;
        };
        for (details_key, mapped_fields) in [
            (
                "input_tokens_details",
                &["cached_tokens", "cache_write_tokens"] as &[&str],
            ),
            ("output_tokens_details", &["reasoning_tokens"] as &[&str]),
        ] {
            let Some(details) = usage.get(details_key) else {
                continue;
            };
            let Some(details) = details.as_object() else {
                return openai_responses_lossy_response(
                    source,
                    target,
                    &format!("usage.{details_key}"),
                    "Responses usage details are not an object",
                );
            };
            for (field, value) in details {
                let mapped = mapped_fields.contains(&field.as_str()) && value.as_u64().is_some();
                let cache_write_supported =
                    field != "cache_write_tokens" || target != FormatId::GeminiGenerateContent;
                if mapped && cache_write_supported {
                    continue;
                }
                return openai_responses_lossy_response(
                    source,
                    target,
                    &format!("usage.{details_key}.{field}"),
                    "target format cannot preserve this Responses usage detail field",
                );
            }
        }
    }
    Ok(())
}

pub(super) fn validate_openai_responses_response_extension_namespace(
    source: FormatId,
    target: FormatId,
    location: &str,
    extensions: &std::collections::BTreeMap<String, Value>,
    is_safe: impl Fn(&str, &Value) -> bool,
) -> Result<(), FormatError> {
    for (namespace, value) in extensions {
        if namespace == "aether" {
            continue;
        }
        let Some(object) = value.as_object() else {
            return openai_responses_lossy_response(
                source,
                target,
                location,
                "Responses extension namespace is not an object",
            );
        };
        for (key, value) in object {
            let internal_openai_field = namespace == "openai" && key == "omit_reasoning_parts";
            if internal_openai_field
                || (matches!(namespace.as_str(), "openai_responses" | "openai_cli")
                    && is_safe(key, value))
            {
                continue;
            }
            return openai_responses_lossy_response(
                source,
                target,
                &extension_field_path(location, namespace, key),
                "target format cannot preserve this Responses provider field",
            );
        }
    }
    Ok(())
}

pub(super) fn openai_responses_lossy_response(
    source: FormatId,
    target: FormatId,
    field: &str,
    reason: &str,
) -> Result<(), FormatError> {
    Err(FormatError::LossyConversionBlocked {
        source_format: source.as_str().to_string(),
        target_format: target.as_str().to_string(),
        field: field.to_string(),
        reason: reason.to_string(),
    })
}

pub(super) fn validate_response_content_has_no_unknown_blocks(
    source: FormatId,
    target: FormatId,
    response: &CanonicalResponse,
) -> Result<(), FormatError> {
    for block in response.content.iter().chain(
        response
            .outputs
            .iter()
            .flat_map(|output| output.content.iter()),
    ) {
        if let CanonicalContentBlock::Unknown { raw_type, .. } = block {
            if raw_type == "refusal"
                && matches!(
                    target,
                    FormatId::OpenAiChat
                        | FormatId::OpenAiResponses
                        | FormatId::OpenAiResponsesCompact
                )
            {
                continue;
            }
            return Err(FormatError::LossyConversionBlocked {
                source_format: source.as_str().to_string(),
                target_format: target.as_str().to_string(),
                field: "output[].type".to_string(),
                reason: format!(
                    "target format has no lossless mapping for unknown source output item type {raw_type:?}"
                ),
            });
        }
    }
    Ok(())
}

