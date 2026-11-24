use super::*;

pub(super) fn validate_request_conversion(
    source_format: &str,
    target_format: &str,
    body: &Value,
    request: &CanonicalRequest,
    mapped_model: Option<&str>,
) -> Result<(), FormatError> {
    let source = parse_format(source_format)?;
    let target = parse_format(target_format)?;
    validate_gemini_mixed_tool_model(source, target, request, mapped_model)?;
    validate_openai_prompt_cache_contract(source, body, mapped_model)?;
    validate_openai_reasoning_effort(source, target, body, mapped_model)?;
    if source == target {
        return Ok(());
    }
    if is_embedding_format(source) || is_embedding_format(target) {
        return validate_embedding_request_conversion(source, target, request);
    }
    if is_rerank_format(source) || is_rerank_format(target) {
        return validate_rerank_request_conversion(source, target, request);
    }
    validate_known_standard_request_root_fields(source, target, body)?;
    validate_openai_responses_cross_format_input(source, target, body)?;
    validate_cross_format_generation_target(source, target, request)?;
    validate_openai_cross_format_store(source, target, body)?;
    match (source, target) {
        (FormatId::OpenAiChat, FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact) => {
            validate_openai_chat_to_responses(body)?;
        }
        (FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact, FormatId::OpenAiChat) => {
            validate_openai_responses_to_chat(body, request)?;
        }
        (FormatId::ClaudeMessages, target) if target != FormatId::ClaudeMessages => {
            validate_claude_cross_format_request(body, target)?;
        }
        (FormatId::GeminiGenerateContent, target) if target != FormatId::GeminiGenerateContent => {
            validate_gemini_cross_format_request(body, target)?;
        }
        _ => {}
    }
    validate_cross_format_request_extensions(source, target, request)
}

pub(super) fn validate_gemini_mixed_tool_model(
    source: FormatId,
    target: FormatId,
    request: &CanonicalRequest,
    mapped_model: Option<&str>,
) -> Result<(), FormatError> {
    if source == target
        || target != FormatId::GeminiGenerateContent
        || !gemini_generate_content::request::canonical_has_mixed_gemini_tools(request)
    {
        return Ok(());
    }
    let target_model = mapped_model
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .unwrap_or(request.model.trim());
    if crate::formats::shared::model_directives::gemini_model_supports_mixed_tools(target_model) {
        return Ok(());
    }
    Err(FormatError::InvalidTargetField {
        format: target.as_str().to_string(),
        field: "tools".to_string(),
        reason: format!(
            "model {target_model:?} does not support combining built-in tools with custom function declarations; use a Gemini 3 model"
        ),
    })
}

pub(super) fn validate_openai_responses_cross_format_input(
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
    if body
        .get("multi_agent")
        .and_then(Value::as_object)
        .and_then(|multi_agent| multi_agent.get("enabled"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return openai_responses_lossy_input(
            source,
            target,
            "multi_agent".to_string(),
            "target format cannot represent the OpenAI multi-agent request contract",
        );
    }

    let Some(items) = body.get("input").and_then(Value::as_array) else {
        return Ok(());
    };
    for (item_index, item) in items.iter().enumerate() {
        let Some(item_object) = item.as_object() else {
            if !item.is_string() {
                return openai_responses_lossy_input(
                    source,
                    target,
                    format!("input[{item_index}]"),
                    "target format cannot represent this raw Responses input item",
                );
            }
            continue;
        };
        let item_type = item_object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("message")
            .trim()
            .to_ascii_lowercase();
        if !matches!(
            item_type.as_str(),
            "message"
                | "reasoning"
                | "function_call"
                | "custom_tool_call"
                | "function_call_output"
                | "custom_tool_call_output"
                | "local_shell_call_output"
                | "shell_call_output"
                | "apply_patch_call_output"
                | "computer_call_output"
        ) {
            return openai_responses_lossy_input(
                source,
                target,
                format!("input[{item_index}]"),
                "target format has no lossless mapping for this Responses input item type",
            );
        }
        if matches!(item_type.as_str(), "function_call" | "function_call_output")
            && item_object.contains_key("caller")
        {
            return openai_responses_lossy_input(
                source,
                target,
                format!("input[{item_index}].caller"),
                "target format cannot preserve function call caller provenance",
            );
        }
        if item_type != "message" {
            continue;
        }
        let Some(content) = item_object.get("content").and_then(Value::as_array) else {
            continue;
        };
        for (content_index, block) in content.iter().enumerate() {
            let block_type = block
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if !matches!(
                block_type.as_str(),
                "input_text"
                    | "output_text"
                    | "text"
                    | "input_image"
                    | "output_image"
                    | "image_url"
                    | "input_file"
                    | "file"
                    | "input_audio"
                    | "audio"
                    | "output_audio"
                    | "reasoning"
                    | "thinking"
                    | "refusal"
            ) {
                return openai_responses_lossy_input(
                    source,
                    target,
                    format!("input[{item_index}].content[{content_index}]"),
                    "target format has no lossless mapping for this raw Responses content block",
                );
            }
        }
    }
    Ok(())
}

pub(super) fn openai_responses_lossy_input(
    source: FormatId,
    target: FormatId,
    field: String,
    reason: &str,
) -> Result<(), FormatError> {
    Err(FormatError::LossyConversionBlocked {
        source_format: source.as_str().to_string(),
        target_format: target.as_str().to_string(),
        field,
        reason: reason.to_string(),
    })
}

pub(super) fn validate_source_response_stop_enums(
    source: FormatId,
    target: FormatId,
    body: &Value,
) -> Result<(), FormatError> {
    match source {
        FormatId::OpenAiChat => validate_openai_chat_response_finish_reasons(body),
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact => {
            validate_openai_responses_response_status(body, target)
        }
        FormatId::ClaudeMessages => validate_claude_response_stop_reason(body),
        FormatId::GeminiGenerateContent => validate_gemini_response_finish_reasons(body, target),
        FormatId::GeminiInteractions => Ok(()),
        FormatId::OpenAiEmbedding
        | FormatId::OpenAiRealtime
        | FormatId::OpenAiSearch
        | FormatId::OpenAiRerank
        | FormatId::GeminiEmbedding
        | FormatId::JinaEmbedding
        | FormatId::JinaRerank
        | FormatId::DoubaoEmbedding
        | FormatId::AliyunMultimodalEmbedding
        | FormatId::CodexLive => Ok(()),
    }
}

pub(super) fn validate_openai_chat_response_finish_reasons(
    body: &Value,
) -> Result<(), FormatError> {
    let Some(choices) = body.get("choices").and_then(Value::as_array) else {
        return Ok(());
    };
    for choice in choices {
        let Some(value) = choice.get("finish_reason") else {
            continue;
        };
        validate_nullable_string_field(
            value,
            FormatId::OpenAiChat.as_str(),
            "choices[].finish_reason",
        )?;
        let Some(raw) = value
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        if !matches!(
            raw,
            "stop" | "length" | "tool_calls" | "function_call" | "content_filter"
        ) {
            return Err(FormatError::InvalidEnumValue {
                format: FormatId::OpenAiChat.as_str().to_string(),
                field: "choices[].finish_reason".to_string(),
                value: raw.to_string(),
            });
        }
    }
    Ok(())
}

pub(super) fn validate_openai_responses_response_status(
    body: &Value,
    target: FormatId,
) -> Result<(), FormatError> {
    let Some(value) = body.get("status") else {
        return Ok(());
    };
    validate_nullable_string_field(value, FormatId::OpenAiResponses.as_str(), "status")?;
    let Some(raw) = value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(());
    };
    match raw {
        "completed" | "incomplete" => Ok(()),
        "queued" | "in_progress" | "cancelled" => Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::OpenAiResponses.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "status".to_string(),
            reason: "target sync response format cannot represent non-terminal Responses status"
                .to_string(),
        }),
        "failed" => Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::OpenAiResponses.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "status".to_string(),
            reason:
                "failed Responses objects must be handled as provider errors, not success responses"
                    .to_string(),
        }),
        _ => Err(FormatError::InvalidEnumValue {
            format: FormatId::OpenAiResponses.as_str().to_string(),
            field: "status".to_string(),
            value: raw.to_string(),
        }),
    }
}

pub(super) fn validate_claude_response_stop_reason(body: &Value) -> Result<(), FormatError> {
    let Some(value) = body.get("stop_reason") else {
        return Ok(());
    };
    validate_nullable_string_field(value, FormatId::ClaudeMessages.as_str(), "stop_reason")?;
    let Some(raw) = value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(());
    };
    if !matches!(
        raw,
        "end_turn"
            | "max_tokens"
            | "stop_sequence"
            | "tool_use"
            | "pause_turn"
            | "refusal"
            | "content_filtered"
    ) {
        return Err(FormatError::InvalidEnumValue {
            format: FormatId::ClaudeMessages.as_str().to_string(),
            field: "stop_reason".to_string(),
            value: raw.to_string(),
        });
    }
    Ok(())
}

pub(super) fn validate_gemini_response_finish_reasons(
    body: &Value,
    target: FormatId,
) -> Result<(), FormatError> {
    let Some(candidates) = body.get("candidates").and_then(Value::as_array) else {
        return Ok(());
    };
    for candidate in candidates {
        let Some(value) = candidate
            .get("finishReason")
            .or_else(|| candidate.get("finish_reason"))
        else {
            continue;
        };
        validate_nullable_string_field(
            value,
            FormatId::GeminiGenerateContent.as_str(),
            "candidates[].finishReason",
        )?;
        let Some(raw) = value
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let normalized = raw.to_ascii_uppercase();
        if gemini_finish_reason_is_cross_format_mappable(normalized.as_str()) {
            continue;
        }
        if gemini_finish_reason_is_known(normalized.as_str()) {
            return Err(FormatError::LossyConversionBlocked {
                source_format: FormatId::GeminiGenerateContent.as_str().to_string(),
                target_format: target.as_str().to_string(),
                field: "candidates[].finishReason".to_string(),
                reason: format!("Gemini finishReason {raw:?} has no lossless target finish reason"),
            });
        }
        return Err(FormatError::InvalidEnumValue {
            format: FormatId::GeminiGenerateContent.as_str().to_string(),
            field: "candidates[].finishReason".to_string(),
            value: raw.to_string(),
        });
    }
    Ok(())
}

pub(super) fn validate_nullable_string_field(
    value: &Value,
    format: &str,
    field: &str,
) -> Result<(), FormatError> {
    if value.is_null() || value.is_string() {
        Ok(())
    } else {
        Err(FormatError::InvalidTargetField {
            format: format.to_string(),
            field: field.to_string(),
            reason: "enum field must be a string or null".to_string(),
        })
    }
}

pub(super) fn gemini_finish_reason_is_cross_format_mappable(value: &str) -> bool {
    matches!(
        value,
        "STOP"
            | "MAX_TOKENS"
            | "SAFETY"
            | "RECITATION"
            | "LANGUAGE"
            | "BLOCKLIST"
            | "PROHIBITED_CONTENT"
            | "SPII"
            | "IMAGE_SAFETY"
            | "IMAGE_PROHIBITED_CONTENT"
            | "IMAGE_RECITATION"
    )
}

pub(super) fn gemini_finish_reason_is_known(value: &str) -> bool {
    gemini_finish_reason_is_cross_format_mappable(value)
        || matches!(
            value,
            "FINISH_REASON_UNSPECIFIED"
                | "OTHER"
                | "MALFORMED_FUNCTION_CALL"
                | "IMAGE_OTHER"
                | "NO_IMAGE"
                | "UNEXPECTED_TOOL_CALL"
                | "TOO_MANY_TOOL_CALLS"
                | "MISSING_THOUGHT_SIGNATURE"
                | "MALFORMED_RESPONSE"
                | "ESCALATION"
        )
}

pub(super) fn validate_canonical_response_stop_reasons(
    source: FormatId,
    target: FormatId,
    response: &CanonicalResponse,
) -> Result<(), FormatError> {
    if response.stop_reason == Some(CanonicalStopReason::Unknown)
        || response
            .outputs
            .iter()
            .any(|output| output.stop_reason == Some(CanonicalStopReason::Unknown))
    {
        return Err(FormatError::LossyConversionBlocked {
            source_format: source.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "stop_reason".to_string(),
            reason: "source response stop reason cannot be represented losslessly in target format"
                .to_string(),
        });
    }
    Ok(())
}
