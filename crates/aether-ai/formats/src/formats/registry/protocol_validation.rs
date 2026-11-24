use super::*;

pub(super) fn validate_openai_responses_to_chat(
    body: &Value,
    request: &CanonicalRequest,
) -> Result<(), FormatError> {
    validate_openai_responses_namespace_tools_to_chat(
        FormatId::OpenAiResponses,
        FormatId::OpenAiChat,
        request,
    )?;
    let Some(object) = body.as_object() else {
        return Ok(());
    };
    for field in [
        "previous_response_id",
        "truncation",
        "prompt",
        "conversation",
        "background",
        "max_tool_calls",
        "multi_agent",
    ] {
        if object.contains_key(field) {
            return Err(FormatError::LossyConversionBlocked {
                source_format: FormatId::OpenAiResponses.as_str().to_string(),
                target_format: FormatId::OpenAiChat.as_str().to_string(),
                field: field.to_string(),
                reason: "OpenAI Chat request has no canonical equivalent for this Responses field"
                    .to_string(),
            });
        }
    }
    if object
        .get("reasoning")
        .and_then(Value::as_object)
        .is_some_and(|reasoning| reasoning.contains_key("budget_tokens"))
    {
        return Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::OpenAiResponses.as_str().to_string(),
            target_format: FormatId::OpenAiChat.as_str().to_string(),
            field: "reasoning.budget_tokens".to_string(),
            reason: "OpenAI Chat reasoning_effort cannot carry this Responses reasoning field"
                .to_string(),
        });
    }
    if let Some(tools) = object.get("tools").and_then(Value::as_array) {
        for tool in tools {
            let tool_type = tool
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("function")
                .trim()
                .to_ascii_lowercase();
            if !matches!(tool_type.as_str(), "function" | "custom" | "namespace") {
                return Err(FormatError::LossyConversionBlocked {
                    source_format: FormatId::OpenAiResponses.as_str().to_string(),
                    target_format: FormatId::OpenAiChat.as_str().to_string(),
                    field: "tools".to_string(),
                    reason: format!("OpenAI Chat only supports function tools, got {tool_type}"),
                });
            }
        }
    }
    if request.tools.iter().any(|tool| tool.name.trim().is_empty()) {
        return Err(FormatError::InvalidTargetField {
            format: FormatId::OpenAiChat.as_str().to_string(),
            field: "tools[].function.name".to_string(),
            reason: "OpenAI Chat function tools require a non-empty name".to_string(),
        });
    }
    Ok(())
}

pub(super) fn validate_openai_responses_namespace_tools_to_chat(
    source: FormatId,
    target: FormatId,
    request: &CanonicalRequest,
) -> Result<(), FormatError> {
    if !matches!(
        source,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) || target != FormatId::OpenAiChat
    {
        return Ok(());
    }

    let aliases = NamespaceToolAliases::from_canonical_tools(&request.tools);
    for (tool_index, _) in request.tools.iter().enumerate() {
        if aliases.is_namespace_tool(tool_index)
            && !aliases.is_representable_namespace_tool(tool_index)
        {
            return Err(FormatError::LossyConversionBlocked {
                source_format: source.as_str().to_string(),
                target_format: target.as_str().to_string(),
                field: format!("tools[{tool_index}]"),
                reason: "Responses namespace tool cannot be losslessly expanded into OpenAI Chat function tools"
                    .to_string(),
            });
        }
    }
    Ok(())
}

pub(super) fn validate_claude_cross_format_request(
    body: &Value,
    target: FormatId,
) -> Result<(), FormatError> {
    if claude_request_contains_provider_cache_control(body) {
        return Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::ClaudeMessages.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "cache_control".to_string(),
            reason: "target format has no lossless equivalent for Claude cache_control".to_string(),
        });
    }

    if let Some(output_effort) = body
        .as_object()
        .and_then(|object| object.get("output_config"))
        .and_then(Value::as_object)
        .and_then(|output_config| output_config.get("effort"))
    {
        validate_claude_output_effort_value(output_effort)?;
    }

    match target {
        FormatId::OpenAiChat if claude_request_contains_tool_result_content_array(body) => {
            return Err(FormatError::LossyConversionBlocked {
                source_format: FormatId::ClaudeMessages.as_str().to_string(),
                target_format: target.as_str().to_string(),
                field: "messages[].content[].tool_result.content".to_string(),
                reason: "OpenAI Chat tool messages cannot losslessly preserve Claude multi-block tool_result content".to_string(),
            });
        }
        FormatId::OpenAiChat => {}
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact => {
            if claude_request_contains_message_thinking_blocks(body) {
                return Err(FormatError::LossyConversionBlocked {
                    source_format: FormatId::ClaudeMessages.as_str().to_string(),
                    target_format: target.as_str().to_string(),
                    field: "messages[].content[].type".to_string(),
                    reason: "OpenAI Responses request input cannot losslessly preserve Claude thinking blocks".to_string(),
                });
            }
            if claude_request_contains_tool_result_content_array(body) {
                return Err(FormatError::LossyConversionBlocked {
                    source_format: FormatId::ClaudeMessages.as_str().to_string(),
                    target_format: target.as_str().to_string(),
                    field: "messages[].content[].tool_result.content".to_string(),
                    reason: "OpenAI Responses function_call_output cannot losslessly preserve Claude multi-block tool_result content".to_string(),
                });
            }
        }
        FormatId::GeminiGenerateContent
            if claude_request_contains_redacted_thinking_blocks(body) =>
        {
            return Err(FormatError::LossyConversionBlocked {
                source_format: FormatId::ClaudeMessages.as_str().to_string(),
                target_format: target.as_str().to_string(),
                field: "messages[].content[].type".to_string(),
                reason: "Gemini request parts cannot losslessly preserve Claude redacted thinking blocks".to_string(),
            });
        }
        FormatId::GeminiGenerateContent => {}
        _ => {}
    }
    Ok(())
}

pub(super) fn validate_claude_output_effort_value(value: &Value) -> Result<(), FormatError> {
    let Some(raw) = value.as_str() else {
        return Err(FormatError::InvalidTargetField {
            format: FormatId::ClaudeMessages.as_str().to_string(),
            field: "output_config.effort".to_string(),
            reason: "Claude output effort must be a string".to_string(),
        });
    };
    if crate::protocol::canonical::claude_output_effort_to_openai_reasoning_effort(raw).is_some() {
        Ok(())
    } else {
        Err(FormatError::InvalidEnumValue {
            format: FormatId::ClaudeMessages.as_str().to_string(),
            field: "output_config.effort".to_string(),
            value: raw.to_string(),
        })
    }
}

pub(super) fn validate_gemini_cross_format_request(
    body: &Value,
    target: FormatId,
) -> Result<(), FormatError> {
    let Some(object) = body.as_object() else {
        return Ok(());
    };

    if object.contains_key("safetySettings") || object.contains_key("safety_settings") {
        return Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::GeminiGenerateContent.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "safetySettings".to_string(),
            reason: "target format has no lossless equivalent for Gemini safetySettings"
                .to_string(),
        });
    }
    if object.contains_key("cachedContent") || object.contains_key("cached_content") {
        return Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::GeminiGenerateContent.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "cachedContent".to_string(),
            reason: "target format has no lossless equivalent for Gemini cachedContent".to_string(),
        });
    }
    if let Some(generation_config) = object_by_case(object, "generationConfig", "generation_config")
    {
        if generation_config.contains_key("responseModalities")
            || generation_config.contains_key("response_modalities")
        {
            return Err(FormatError::LossyConversionBlocked {
                source_format: FormatId::GeminiGenerateContent.as_str().to_string(),
                target_format: target.as_str().to_string(),
                field: "generationConfig.responseModalities".to_string(),
                reason: "target format has no lossless equivalent for Gemini responseModalities"
                    .to_string(),
            });
        }
        if let Some(thinking_config) =
            object_by_case(generation_config, "thinkingConfig", "thinking_config")
        {
            validate_gemini_cross_format_thinking_config(thinking_config)?;
        }
    }
    if let Some(tool_config) = object_by_case(object, "toolConfig", "tool_config") {
        validate_gemini_cross_format_tool_config(tool_config, target)?;
    }
    if gemini_request_contains_builtin_tool(body, "codeExecution", "code_execution") {
        return Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::GeminiGenerateContent.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "tools[].codeExecution".to_string(),
            reason: "target format has no lossless equivalent for Gemini codeExecution".to_string(),
        });
    }
    if gemini_request_contains_builtin_tool(body, "urlContext", "url_context") {
        return Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::GeminiGenerateContent.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "tools[].urlContext".to_string(),
            reason: "target format has no lossless equivalent for Gemini urlContext".to_string(),
        });
    }
    if matches!(
        target,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) && gemini_request_contains_thought_parts(body)
    {
        return Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::GeminiGenerateContent.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "contents[].parts[].thoughtSignature".to_string(),
            reason:
                "OpenAI Responses request input cannot losslessly preserve Gemini thought parts"
                    .to_string(),
        });
    }
    Ok(())
}

pub(super) fn validate_gemini_cross_format_thinking_config(
    thinking_config: &Map<String, Value>,
) -> Result<(), FormatError> {
    if let Some(value) = thinking_config
        .get("thinkingLevel")
        .or_else(|| thinking_config.get("thinking_level"))
    {
        let Some(raw) = value.as_str() else {
            return Err(FormatError::InvalidTargetField {
                format: FormatId::GeminiGenerateContent.as_str().to_string(),
                field: "generationConfig.thinkingConfig.thinkingLevel".to_string(),
                reason: "Gemini thinkingLevel must be a string".to_string(),
            });
        };
        if !matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "low" | "medium" | "high"
        ) {
            return Err(FormatError::InvalidEnumValue {
                format: FormatId::GeminiGenerateContent.as_str().to_string(),
                field: "generationConfig.thinkingConfig.thinkingLevel".to_string(),
                value: raw.to_string(),
            });
        }
    }
    for key in thinking_config.keys() {
        if !matches!(
            key.as_str(),
            "includeThoughts"
                | "include_thoughts"
                | "thinkingBudget"
                | "thinking_budget"
                | "thinkingLevel"
                | "thinking_level"
        ) {
            return Err(FormatError::UnsupportedField {
                format: FormatId::GeminiGenerateContent.as_str().to_string(),
                field: format!("generationConfig.thinkingConfig.{key}"),
                reason: "Gemini thinkingConfig field has no canonical cross-format mapping"
                    .to_string(),
            });
        }
    }
    Ok(())
}

pub(super) fn validate_gemini_cross_format_tool_config(
    tool_config: &Map<String, Value>,
    target: FormatId,
) -> Result<(), FormatError> {
    for key in tool_config.keys() {
        if !matches!(
            key.as_str(),
            "functionCallingConfig" | "function_calling_config"
        ) {
            return Err(FormatError::UnsupportedField {
                format: FormatId::GeminiGenerateContent.as_str().to_string(),
                field: format!("toolConfig.{key}"),
                reason: "Gemini toolConfig field has no canonical cross-format mapping".to_string(),
            });
        }
    }
    let Some(function_calling_config) = object_by_case(
        tool_config,
        "functionCallingConfig",
        "function_calling_config",
    ) else {
        return Err(FormatError::UnsupportedField {
            format: FormatId::GeminiGenerateContent.as_str().to_string(),
            field: "toolConfig".to_string(),
            reason: "Gemini toolConfig must use functionCallingConfig for cross-format conversion"
                .to_string(),
        });
    };
    for key in function_calling_config.keys() {
        if !matches!(
            key.as_str(),
            "mode" | "allowedFunctionNames" | "allowed_function_names"
        ) {
            return Err(FormatError::UnsupportedField {
                format: FormatId::GeminiGenerateContent.as_str().to_string(),
                field: format!("toolConfig.functionCallingConfig.{key}"),
                reason: "Gemini functionCallingConfig field has no canonical cross-format mapping"
                    .to_string(),
            });
        }
    }
    if let Some(value) = function_calling_config.get("mode") {
        let Some(raw) = value.as_str() else {
            return Err(FormatError::InvalidTargetField {
                format: FormatId::GeminiGenerateContent.as_str().to_string(),
                field: "toolConfig.functionCallingConfig.mode".to_string(),
                reason: "Gemini function calling mode must be a string".to_string(),
            });
        };
        if !matches!(
            raw.trim().to_ascii_uppercase().as_str(),
            "NONE" | "AUTO" | "ANY" | "REQUIRED"
        ) {
            return Err(FormatError::InvalidEnumValue {
                format: FormatId::GeminiGenerateContent.as_str().to_string(),
                field: "toolConfig.functionCallingConfig.mode".to_string(),
                value: raw.to_string(),
            });
        }
    }
    if let Some(value) = function_calling_config
        .get("allowedFunctionNames")
        .or_else(|| function_calling_config.get("allowed_function_names"))
    {
        let Some(names) = value.as_array() else {
            return Err(FormatError::InvalidTargetField {
                format: FormatId::GeminiGenerateContent.as_str().to_string(),
                field: "toolConfig.functionCallingConfig.allowedFunctionNames".to_string(),
                reason: "Gemini allowedFunctionNames must be an array of strings".to_string(),
            });
        };
        if !names.iter().all(|value| value.as_str().is_some()) {
            return Err(FormatError::InvalidTargetField {
                format: FormatId::GeminiGenerateContent.as_str().to_string(),
                field: "toolConfig.functionCallingConfig.allowedFunctionNames".to_string(),
                reason: "Gemini allowedFunctionNames must be an array of strings".to_string(),
            });
        }
        if names.len() > 1 {
            return Err(FormatError::LossyConversionBlocked {
                source_format: FormatId::GeminiGenerateContent.as_str().to_string(),
                target_format: target.as_str().to_string(),
                field: "toolConfig.functionCallingConfig.allowedFunctionNames".to_string(),
                reason: "target format can represent at most one named tool choice".to_string(),
            });
        }
    }
    Ok(())
}

pub(super) fn object_by_case<'a>(
    object: &'a Map<String, Value>,
    camel: &str,
    snake: &str,
) -> Option<&'a Map<String, Value>> {
    object
        .get(camel)
        .or_else(|| object.get(snake))
        .and_then(Value::as_object)
}

pub(super) fn claude_request_contains_message_thinking_blocks(body: &Value) -> bool {
    claude_request_contains_block_type(body, "thinking")
        || claude_request_contains_block_type(body, "redacted_thinking")
}

pub(super) fn claude_request_contains_redacted_thinking_blocks(body: &Value) -> bool {
    claude_request_contains_block_type(body, "redacted_thinking")
}

pub(super) fn claude_request_contains_block_type(body: &Value, expected_type: &str) -> bool {
    let Some(messages) = body
        .as_object()
        .and_then(|object| object.get("messages"))
        .and_then(Value::as_array)
    else {
        return false;
    };
    messages.iter().any(|message| {
        message
            .get("content")
            .and_then(Value::as_array)
            .is_some_and(|blocks| {
                blocks.iter().any(|block| {
                    block
                        .get("type")
                        .and_then(Value::as_str)
                        .is_some_and(|block_type| block_type.eq_ignore_ascii_case(expected_type))
                })
            })
    })
}

pub(super) fn claude_request_contains_tool_result_content_array(body: &Value) -> bool {
    let Some(messages) = body
        .as_object()
        .and_then(|object| object.get("messages"))
        .and_then(Value::as_array)
    else {
        return false;
    };
    messages.iter().any(|message| {
        message
            .get("content")
            .and_then(Value::as_array)
            .is_some_and(|blocks| {
                blocks.iter().any(|block| {
                    block
                        .get("type")
                        .and_then(Value::as_str)
                        .is_some_and(|block_type| block_type.eq_ignore_ascii_case("tool_result"))
                        && block.get("content").is_some_and(Value::is_array)
                })
            })
    })
}

pub(super) fn claude_request_contains_unrepresentable_tool_result_content_for_openai_chat(
    body: &Value,
) -> bool {
    claude_request_contains_unrepresentable_tool_result_content(body, |parts| {
        !openai_chat::request::claude_tool_result_parts_are_openai_chat_representable(parts)
    })
}

pub(super) fn claude_request_contains_unrepresentable_tool_result_content_for_openai_responses(
    body: &Value,
) -> bool {
    claude_request_contains_unrepresentable_tool_result_content(body, |parts| {
        !openai_responses::request::claude_tool_result_parts_are_openai_responses_representable(
            parts,
        )
    })
}

pub(super) fn claude_request_contains_unrepresentable_tool_result_content(
    body: &Value,
    is_unrepresentable: impl Fn(&[Value]) -> bool,
) -> bool {
    let Some(messages) = body
        .as_object()
        .and_then(|object| object.get("messages"))
        .and_then(Value::as_array)
    else {
        return false;
    };
    messages.iter().any(|message| {
        message
            .get("content")
            .and_then(Value::as_array)
            .is_some_and(|blocks| {
                blocks.iter().any(|block| {
                    block
                        .get("type")
                        .and_then(Value::as_str)
                        .is_some_and(|block_type| block_type.eq_ignore_ascii_case("tool_result"))
                        && block
                            .get("content")
                            .and_then(Value::as_array)
                            .is_some_and(|parts| is_unrepresentable(parts.as_slice()))
                })
            })
    })
}

pub(super) fn gemini_request_contains_builtin_tool(body: &Value, camel: &str, snake: &str) -> bool {
    let Some(tools) = body
        .as_object()
        .and_then(|object| object.get("tools"))
        .and_then(Value::as_array)
    else {
        return false;
    };
    tools.iter().any(|tool| {
        tool.as_object()
            .is_some_and(|object| object.contains_key(camel) || object.contains_key(snake))
    })
}

pub(super) fn gemini_request_contains_thought_parts(body: &Value) -> bool {
    let Some(contents) = body
        .as_object()
        .and_then(|object| object.get("contents"))
        .and_then(Value::as_array)
    else {
        return false;
    };
    contents.iter().any(|content| {
        content
            .get("parts")
            .and_then(Value::as_array)
            .is_some_and(|parts| {
                parts.iter().any(|part| {
                    part.get("thought")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                })
            })
    })
}

pub(super) fn claude_request_contains_provider_cache_control(body: &Value) -> bool {
    let Some(object) = body.as_object() else {
        return false;
    };
    object.contains_key("cache_control")
        || claude_system_contains_cache_control(object.get("system"))
        || claude_messages_contain_cache_control(object.get("messages"))
        || claude_tools_contain_cache_control(object.get("tools"))
}

pub(super) fn claude_system_contains_cache_control(system: Option<&Value>) -> bool {
    match system {
        Some(Value::Array(blocks)) => blocks.iter().any(|block| {
            block
                .as_object()
                .is_some_and(|object| object.contains_key("cache_control"))
        }),
        _ => false,
    }
}

pub(super) fn claude_messages_contain_cache_control(messages: Option<&Value>) -> bool {
    let Some(messages) = messages.and_then(Value::as_array) else {
        return false;
    };
    messages.iter().any(|message| {
        message
            .get("content")
            .is_some_and(claude_content_value_contains_cache_control)
    })
}

pub(super) fn claude_content_value_contains_cache_control(content: &Value) -> bool {
    match content {
        Value::Array(blocks) => blocks
            .iter()
            .any(claude_content_block_contains_cache_control),
        _ => false,
    }
}

pub(super) fn claude_content_block_contains_cache_control(block: &Value) -> bool {
    let Some(object) = block.as_object() else {
        return false;
    };
    if object.contains_key("cache_control") {
        return true;
    }
    object
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|block_type| block_type.eq_ignore_ascii_case("tool_result"))
        && object
            .get("content")
            .is_some_and(claude_content_value_contains_cache_control)
}

pub(super) fn claude_tools_contain_cache_control(tools: Option<&Value>) -> bool {
    let Some(tools) = tools.and_then(Value::as_array) else {
        return false;
    };
    tools.iter().any(|tool| {
        tool.as_object()
            .is_some_and(|object| object.contains_key("cache_control"))
    })
}
