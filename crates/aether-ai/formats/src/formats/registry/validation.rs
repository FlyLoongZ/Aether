use super::*;

/// Cross-format continuation cannot be represented: the target protocol has no
/// server-side response store to resume from. Dropping the field silently used
/// to produce a 200 with the conversation context lost, so it now fails closed
/// and names the field.
pub(super) fn strip_cross_format_responses_state(
    source: FormatId,
    target: FormatId,
    body: &Value,
) -> Result<Cow<'_, Value>, FormatError> {
    if !matches!(
        source,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) || matches!(
        target,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) {
        return Ok(Cow::Borrowed(body));
    }
    let Some(object) = body.as_object() else {
        return Ok(Cow::Borrowed(body));
    };
    if !object.contains_key("previous_response_id") {
        return Ok(Cow::Borrowed(body));
    }
    Err(FormatError::LossyConversionBlocked {
        source_format: source.as_str().to_string(),
        target_format: target.as_str().to_string(),
        field: "previous_response_id".to_string(),
        reason: "跨格式续聊需要源响应的服务端状态，目标格式无法表示".to_string(),
    })
}

pub(super) fn normalize_openai_responses_to_chat_body(
    source: FormatId,
    target: FormatId,
    body: &Value,
) -> Result<Value, FormatError> {
    if !matches!(
        source,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) || target != FormatId::OpenAiChat
    {
        return Ok(body.clone());
    }

    let Some(body_object) = body.as_object() else {
        return Ok(body.clone());
    };
    let Some(input) = body_object.get("input").and_then(Value::as_array) else {
        return Ok(body.clone());
    };
    let additional_tools_count = input
        .iter()
        .take_while(|item| is_openai_responses_additional_tools_item(item))
        .count();
    if additional_tools_count == 0 {
        return Ok(body.clone());
    }
    if body_object
        .get("tools")
        .is_some_and(|tools| !tools.is_array())
    {
        return Ok(body.clone());
    }

    let mut normalized = body.clone();
    let normalized_object = normalized
        .as_object_mut()
        .expect("Responses request body object was checked above");
    let normalized_input = normalized_object
        .get_mut("input")
        .and_then(Value::as_array_mut)
        .expect("Responses request input array was checked above");
    let additional_tools = normalized_input.drain(..additional_tools_count);

    let mut tools = Vec::new();
    for additional_tools in additional_tools {
        tools.extend(
            additional_tools["tools"]
                .as_array()
                .expect("additional_tools item was checked above")
                .iter()
                .cloned(),
        );
    }
    if let Some(existing_tools) = normalized_object.get("tools").and_then(Value::as_array) {
        tools.extend(existing_tools.iter().cloned());
    }
    normalized_object.insert("tools".to_string(), Value::Array(tools));
    Ok(normalized)
}

pub(super) fn is_openai_responses_additional_tools_item(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|item_type| item_type.eq_ignore_ascii_case("additional_tools"))
        && object.get("role").and_then(Value::as_str) == Some("developer")
        && object.get("tools").is_some_and(Value::is_array)
        && object
            .keys()
            .all(|key| matches!(key.as_str(), "type" | "role" | "tools"))
}

pub(super) fn validate_runtime_request_conversion(
    source: FormatId,
    target: FormatId,
    body: &Value,
    request: &CanonicalRequest,
    mapped_model: Option<&str>,
) -> Result<(), FormatError> {
    validate_gemini_mixed_tool_model(source, target, request, mapped_model)?;
    validate_openai_cross_format_store(source, target, body)?;
    validate_openai_prompt_cache_contract(source, body, mapped_model)?;
    validate_openai_reasoning_effort(source, target, body, mapped_model)?;
    validate_openai_responses_cross_format_input(source, target, body)?;
    validate_openai_responses_runtime_reasoning(source, target, body)?;
    validate_openai_responses_namespace_tools_to_chat(source, target, request)?;
    if matches!(source, FormatId::OpenAiChat)
        && matches!(
            target,
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
        )
        && body
            .as_object()
            .is_some_and(openai_chat_request_has_unsupported_responses_cache_breakpoint)
    {
        return Err(FormatError::LossyConversionBlocked {
            source_format: source.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "messages[].content[].prompt_cache_breakpoint".to_string(),
            reason: "OpenAI Responses supports prompt cache breakpoints only on input_text, input_image, and input_file blocks".to_string(),
        });
    }
    if source == FormatId::ClaudeMessages {
        match target {
            FormatId::OpenAiChat
                if claude_request_contains_unrepresentable_tool_result_content_for_openai_chat(
                    body,
                ) =>
            {
                return Err(FormatError::LossyConversionBlocked {
                    source_format: source.as_str().to_string(),
                    target_format: target.as_str().to_string(),
                    field: "messages[].content[].tool_result.content".to_string(),
                    reason: "OpenAI Chat tool messages cannot represent one or more Claude tool_result content blocks".to_string(),
                });
            }
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
                if claude_request_contains_unrepresentable_tool_result_content_for_openai_responses(
                    body,
                ) =>
            {
                return Err(FormatError::LossyConversionBlocked {
                    source_format: source.as_str().to_string(),
                    target_format: target.as_str().to_string(),
                    field: "messages[].content[].tool_result.content".to_string(),
                    reason: "OpenAI Responses function_call_output cannot represent one or more Claude tool_result content blocks".to_string(),
                });
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn validate_openai_responses_target_contract(
    target_format: &str,
    body: &Value,
) -> Result<(), FormatError> {
    if !matches!(
        FormatId::parse(target_format),
        Some(FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact)
    ) {
        return Ok(());
    }
    crate::formats::openai::responses::request::validate_openai_responses_request_contract(
        body,
        target_format,
    )
    .map_err(|violation| FormatError::InvalidTargetField {
        format: crate::normalize_api_format_alias(target_format),
        field: violation.field.to_string(),
        reason: violation.reason.to_string(),
    })
}

pub(super) fn validate_openai_responses_runtime_reasoning(
    source: FormatId,
    target: FormatId,
    body: &Value,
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
    let Some(reasoning) = body.get("reasoning").and_then(Value::as_object) else {
        return Ok(());
    };
    if let Some(field) = reasoning
        .keys()
        .find(|field| !matches!(field.as_str(), "effort" | "summary"))
    {
        return openai_responses_lossy_input(
            source,
            target,
            format!("thinking.openai_responses.{field}"),
            "target format cannot preserve this provider-specific Responses reasoning field",
        );
    }
    Ok(())
}

