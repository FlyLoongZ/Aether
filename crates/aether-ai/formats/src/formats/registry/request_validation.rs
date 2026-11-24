use super::*;

pub(super) fn validate_known_standard_request_root_fields(
    source: FormatId,
    target: FormatId,
    body: &Value,
) -> Result<(), FormatError> {
    let Some(object) = body.as_object() else {
        return Ok(());
    };
    for key in object.keys() {
        if standard_request_root_field_is_audited(source, key) {
            continue;
        }
        return Err(FormatError::UnauditedField {
            source_format: source.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: key.clone(),
            reason: "source request root field is not in the audited provider schema for cross-format conversion".to_string(),
        });
    }
    Ok(())
}

pub(super) fn standard_request_root_field_is_audited(source: FormatId, key: &str) -> bool {
    match source {
        FormatId::OpenAiChat => matches!(
            key,
            "audio"
                | "frequency_penalty"
                | "function_call"
                | "functions"
                | "logit_bias"
                | "logprobs"
                | "max_completion_tokens"
                | "max_tokens"
                | "messages"
                | "metadata"
                | "modalities"
                | "model"
                | "n"
                | "parallel_tool_calls"
                | "prediction"
                | "presence_penalty"
                | "prompt_cache_key"
                | "prompt_cache_options"
                | "prompt_cache_retention"
                | "reasoning_effort"
                | "response_format"
                | "safety_identifier"
                | "seed"
                | "service_tier"
                | "stop"
                | "store"
                | "stream"
                | "stream_options"
                | "temperature"
                | "tool_choice"
                | "tools"
                | "top_logprobs"
                | "top_p"
                | "user"
                | "verbosity"
                | "web_search_options"
        ),
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact => matches!(
            key,
            "background"
                | "client_metadata"
                | "context_management"
                | "conversation"
                | "include"
                | "input"
                | "instructions"
                | "max_output_tokens"
                | "max_tool_calls"
                | "metadata"
                | "model"
                | "multi_agent"
                | "parallel_tool_calls"
                | "previous_response_id"
                | "prompt"
                | "prompt_cache_key"
                | "prompt_cache_options"
                | "prompt_cache_retention"
                | "reasoning"
                | "safety_identifier"
                | "service_tier"
                | "store"
                | "stream"
                | "stream_options"
                | "temperature"
                | "text"
                | "tool_choice"
                | "tools"
                | "top_logprobs"
                | "top_p"
                | "truncation"
                | "user"
        ),
        FormatId::ClaudeMessages => matches!(
            key,
            "cache_control"
                | "container"
                | "context_management"
                | "inference_geo"
                | "max_tokens"
                | "messages"
                | "metadata"
                | "model"
                | "output_config"
                | "service_tier"
                | "stop_sequences"
                | "stream"
                | "system"
                | "temperature"
                | "thinking"
                | "tool_choice"
                | "tools"
                | "top_k"
                | "top_p"
        ),
        FormatId::GeminiGenerateContent => matches!(
            key,
            "cachedContent"
                | "cached_content"
                | "contents"
                | "generationConfig"
                | "generation_config"
                | "model"
                | "safetySettings"
                | "safety_settings"
                | "serviceTier"
                | "service_tier"
                | "store"
                | "systemInstruction"
                | "system_instruction"
                | "toolConfig"
                | "tool_config"
                | "tools"
        ),
        FormatId::GeminiInteractions => matches!(
            key,
            "agent"
                | "agent_config"
                | "background"
                | "generation_config"
                | "input"
                | "metadata"
                | "model"
                | "previous_interaction_id"
                | "response_format"
                | "safety_settings"
                | "store"
                | "stream"
                | "system_instruction"
                | "tool_config"
                | "tools"
        ),
        FormatId::OpenAiEmbedding
        | FormatId::OpenAiRealtime
        | FormatId::OpenAiSearch
        | FormatId::OpenAiRerank
        | FormatId::GeminiEmbedding
        | FormatId::JinaEmbedding
        | FormatId::JinaRerank
        | FormatId::DoubaoEmbedding
        | FormatId::AliyunMultimodalEmbedding
        | FormatId::CodexLive => true,
    }
}

pub(super) fn validate_cross_format_generation_target(
    source: FormatId,
    target: FormatId,
    request: &CanonicalRequest,
) -> Result<(), FormatError> {
    let generation = &request.generation;
    match target {
        FormatId::OpenAiChat if generation.top_k.is_some() => {
            return lossy_generation_field(
                source,
                target,
                "top_k",
                "OpenAI Chat Completions has no official top_k request field",
            );
        }
        FormatId::OpenAiChat => {}
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact => {
            for (field, present, reason) in [
                (
                    "top_k",
                    generation.top_k.is_some(),
                    "OpenAI Responses has no top_k request field",
                ),
                (
                    "stop_sequences",
                    generation.stop_sequences.is_some(),
                    "OpenAI Responses has no stop sequence request field",
                ),
                (
                    "n",
                    generation.n.is_some(),
                    "OpenAI Responses has no multi-candidate n request field",
                ),
                (
                    "presence_penalty",
                    generation.presence_penalty.is_some(),
                    "OpenAI Responses has no presence_penalty request field",
                ),
                (
                    "frequency_penalty",
                    generation.frequency_penalty.is_some(),
                    "OpenAI Responses has no frequency_penalty request field",
                ),
                (
                    "seed",
                    generation.seed.is_some(),
                    "OpenAI Responses has no seed request field",
                ),
                (
                    "logprobs",
                    generation.logprobs.is_some(),
                    "OpenAI Responses has no logprobs boolean request field",
                ),
            ] {
                if present {
                    return lossy_generation_field(source, target, field, reason);
                }
            }
        }
        FormatId::ClaudeMessages => {
            for (field, present, reason) in [
                (
                    "n",
                    generation.n.is_some(),
                    "Claude Messages has no multi-candidate n request field",
                ),
                (
                    "presence_penalty",
                    generation.presence_penalty.is_some(),
                    "Claude Messages has no presence_penalty request field",
                ),
                (
                    "frequency_penalty",
                    generation.frequency_penalty.is_some(),
                    "Claude Messages has no frequency_penalty request field",
                ),
                (
                    "seed",
                    generation.seed.is_some(),
                    "Claude Messages has no seed request field",
                ),
                (
                    "logprobs",
                    generation.logprobs.is_some(),
                    "Claude Messages has no logprobs request field",
                ),
                (
                    "top_logprobs",
                    generation.top_logprobs.is_some(),
                    "Claude Messages has no top_logprobs request field",
                ),
            ] {
                if present {
                    return lossy_generation_field(source, target, field, reason);
                }
            }
        }
        FormatId::GeminiGenerateContent => {
            for (field, present, reason) in [
                (
                    "presence_penalty",
                    generation.presence_penalty.is_some(),
                    "Gemini GenerateContent has no presence_penalty request field",
                ),
                (
                    "frequency_penalty",
                    generation.frequency_penalty.is_some(),
                    "Gemini GenerateContent has no frequency_penalty request field",
                ),
                (
                    "logprobs",
                    generation.logprobs.is_some(),
                    "Gemini GenerateContent has no logprobs request field",
                ),
                (
                    "top_logprobs",
                    generation.top_logprobs.is_some(),
                    "Gemini GenerateContent has no top_logprobs request field",
                ),
            ] {
                if present {
                    return lossy_generation_field(source, target, field, reason);
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn lossy_generation_field(
    source: FormatId,
    target: FormatId,
    canonical_field: &str,
    reason: &str,
) -> Result<(), FormatError> {
    Err(FormatError::LossyConversionBlocked {
        source_format: source.as_str().to_string(),
        target_format: target.as_str().to_string(),
        field: source_generation_field_path(source, canonical_field),
        reason: reason.to_string(),
    })
}

pub(super) fn source_generation_field_path(source: FormatId, canonical_field: &str) -> String {
    let field = match (source, canonical_field) {
        (FormatId::OpenAiChat, "max_tokens") => "max_tokens/max_completion_tokens",
        (FormatId::OpenAiChat, "stop_sequences") => "stop",
        (FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact, "max_tokens") => {
            "max_output_tokens"
        }
        (FormatId::ClaudeMessages, "stop_sequences") => "stop_sequences",
        (FormatId::GeminiGenerateContent, "max_tokens") => "generationConfig.maxOutputTokens",
        (FormatId::GeminiGenerateContent, "top_p") => "generationConfig.topP",
        (FormatId::GeminiGenerateContent, "top_k") => "generationConfig.topK",
        (FormatId::GeminiGenerateContent, "stop_sequences") => "generationConfig.stopSequences",
        (FormatId::GeminiGenerateContent, "n") => "generationConfig.candidateCount",
        (FormatId::GeminiGenerateContent, "seed") => "generationConfig.seed",
        (FormatId::GeminiGenerateContent, other) => return format!("generationConfig.{other}"),
        (_, other) => other,
    };
    field.to_string()
}

pub(super) fn validate_cross_format_request_extensions(
    source: FormatId,
    target: FormatId,
    request: &CanonicalRequest,
) -> Result<(), FormatError> {
    validate_openai_responses_namespace_tools_to_chat(source, target, request)?;
    validate_request_content_has_no_unknown_blocks(source, target, request)?;
    let namespace_aliases = NamespaceToolAliases::from_canonical_tools(&request.tools);
    let request_extensions = mapped_namespace_request_extensions(source, target, request);
    validate_request_extension_namespace(source, target, "request", &request_extensions)?;
    for instruction in &request.instructions {
        validate_request_extension_namespace(
            source,
            target,
            "instructions[]",
            &instruction.extensions,
        )?;
    }
    for message in &request.messages {
        validate_request_extension_namespace(source, target, "messages[]", &message.extensions)?;
        for block in &message.content {
            match block {
                CanonicalContentBlock::Text { extensions, .. }
                | CanonicalContentBlock::Thinking { extensions, .. }
                | CanonicalContentBlock::Image { extensions, .. }
                | CanonicalContentBlock::File { extensions, .. }
                | CanonicalContentBlock::Audio { extensions, .. }
                | CanonicalContentBlock::ToolResult { extensions, .. }
                | CanonicalContentBlock::Unknown { extensions, .. } => {
                    validate_request_extension_namespace(
                        source,
                        target,
                        "messages[].content[]",
                        extensions,
                    )?;
                }
                CanonicalContentBlock::ToolUse {
                    name, extensions, ..
                } => {
                    let extensions = mapped_namespace_tool_use_extensions(
                        source,
                        target,
                        name,
                        extensions,
                        &namespace_aliases,
                    )?;
                    validate_request_extension_namespace(
                        source,
                        target,
                        "messages[].content[]",
                        &extensions,
                    )?;
                }
            }
        }
    }
    for (tool_index, tool) in request.tools.iter().enumerate() {
        if matches!(
            source,
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
        ) && target == FormatId::OpenAiChat
            && namespace_aliases.is_representable_namespace_tool(tool_index)
        {
            // The namespace adapter has already audited the complete raw parent and every child.
            // Do not broadly allow these provider-extension keys for unrelated tool types.
            continue;
        }
        validate_request_extension_namespace(source, target, "tools[]", &tool.extensions)?;
    }
    if let Some(thinking) = &request.thinking {
        validate_request_extension_namespace(source, target, "thinking", &thinking.extensions)?;
    }
    if let Some(response_format) = &request.response_format {
        validate_request_extension_namespace(
            source,
            target,
            "response_format",
            &response_format.extensions,
        )?;
    }
    Ok(())
}

pub(super) fn mapped_namespace_request_extensions(
    source: FormatId,
    target: FormatId,
    request: &CanonicalRequest,
) -> std::collections::BTreeMap<String, Value> {
    let mut mapped = request.extensions.clone();
    if !matches!(
        source,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) || target != FormatId::OpenAiChat
    {
        return mapped;
    }

    let remove_tool_choice =
        openai_chat::request::raw_tool_choice_extension_is_representable_for_openai_chat(request);
    for provider_namespace in ["openai_responses", "openai_cli"] {
        let should_remove_namespace = mapped
            .get_mut(provider_namespace)
            .and_then(Value::as_object_mut)
            .is_some_and(|fields| {
                fields.remove("include");
                if remove_tool_choice {
                    fields.remove("tool_choice");
                }
                fields.is_empty()
            });
        if should_remove_namespace {
            mapped.remove(provider_namespace);
        }
    }
    mapped
}

pub(super) fn mapped_namespace_tool_use_extensions(
    source: FormatId,
    target: FormatId,
    name: &str,
    extensions: &std::collections::BTreeMap<String, Value>,
    aliases: &NamespaceToolAliases,
) -> Result<std::collections::BTreeMap<String, Value>, FormatError> {
    if !matches!(
        source,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) || !matches!(
        target,
        FormatId::OpenAiChat | FormatId::GeminiGenerateContent
    ) {
        return Ok(extensions.clone());
    }

    let mut mapped = extensions.clone();
    for provider_namespace in ["openai_responses", "openai_cli"] {
        let Some(provider_fields) = mapped
            .get_mut(provider_namespace)
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        if target == FormatId::OpenAiChat {
            if let Some(namespace) = provider_fields.get("namespace") {
                let Some(namespace) = namespace
                    .as_str()
                    .map(str::trim)
                    .filter(|namespace| !namespace.is_empty())
                else {
                    return Err(FormatError::LossyConversionBlocked {
                        source_format: source.as_str().to_string(),
                        target_format: target.as_str().to_string(),
                        field: format!("messages[].content[].{provider_namespace}.namespace"),
                        reason: "Responses namespace tool call has an invalid namespace identity"
                            .to_string(),
                    });
                };
                if aliases.chat_name(namespace, name).is_none() {
                    return Err(FormatError::LossyConversionBlocked {
                        source_format: source.as_str().to_string(),
                        target_format: target.as_str().to_string(),
                        field: format!("messages[].content[].{provider_namespace}.namespace"),
                        reason: "Responses namespace tool call does not match an expanded namespace child"
                            .to_string(),
                    });
                }
                provider_fields.remove("namespace");
            }
        }
        // Responses item IDs are distinct from executable call IDs, but Chat
        // and Gemini pair tools by the latter. A completed history item is
        // fully represented by the model function call, so these transport
        // sidecars can be discarded after any namespace identity is proven.
        provider_fields.remove("item_id");
        if provider_fields.get("status").and_then(Value::as_str) == Some("completed") {
            provider_fields.remove("status");
        }
    }
    mapped.retain(|_, value| value.as_object().is_none_or(|object| !object.is_empty()));
    Ok(mapped)
}

pub(super) fn validate_request_content_has_no_unknown_blocks(
    source: FormatId,
    target: FormatId,
    request: &CanonicalRequest,
) -> Result<(), FormatError> {
    for message in &request.messages {
        for block in &message.content {
            if let CanonicalContentBlock::Unknown { raw_type, .. } = block {
                return Err(FormatError::LossyConversionBlocked {
                    source_format: source.as_str().to_string(),
                    target_format: target.as_str().to_string(),
                    field: "messages[].content[].type".to_string(),
                    reason: format!(
                        "target format has no lossless mapping for unknown source content block type {raw_type:?}"
                    ),
                });
            }
        }
    }
    Ok(())
}

pub(super) fn validate_request_extension_namespace(
    source: FormatId,
    target: FormatId,
    location: &str,
    extensions: &std::collections::BTreeMap<String, Value>,
) -> Result<(), FormatError> {
    for (namespace, value) in extensions {
        if namespace == "aether" {
            continue;
        }
        let Some(object) = value.as_object() else {
            return Err(FormatError::UnsupportedField {
                format: source.as_str().to_string(),
                field: format!("{location}.{namespace}"),
                reason:
                    "provider extension namespace must be an object for cross-format conversion"
                        .to_string(),
            });
        };
        for key in object.keys() {
            if openai_responses_custom_tool_key_is_cross_format_safe(
                source, target, location, namespace, object, key,
            ) || request_extension_key_is_cross_format_safe(
                source, target, location, namespace, key,
            ) {
                continue;
            }
            return Err(FormatError::LossyConversionBlocked {
                source_format: source.as_str().to_string(),
                target_format: target.as_str().to_string(),
                field: extension_field_path(location, namespace, key),
                reason: "provider-specific extension field has no audited lossless target mapping"
                    .to_string(),
            });
        }
    }
    Ok(())
}

pub(super) fn openai_responses_custom_tool_key_is_cross_format_safe(
    source: FormatId,
    target: FormatId,
    location: &str,
    namespace: &str,
    extension: &Map<String, Value>,
    key: &str,
) -> bool {
    matches!(
        (source, target, location, namespace),
        (
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            FormatId::OpenAiChat,
            "tools[]",
            "openai_responses" | "openai_cli"
        )
    ) && extension
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|tool_type| tool_type.eq_ignore_ascii_case("custom"))
        && matches!(key, "type" | "name" | "description" | "format" | "custom")
}

pub(super) fn request_extension_key_is_cross_format_safe(
    source: FormatId,
    target: FormatId,
    location: &str,
    namespace: &str,
    key: &str,
) -> bool {
    if matches!(
        source,
        FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) && matches!(namespace, "openai_responses" | "openai_cli")
        && key == "client_metadata"
    {
        return true;
    }
    if location == "messages[].content[]"
        && key == "prompt_cache_breakpoint"
        && matches!(
            (source, target, namespace),
            (
                FormatId::OpenAiChat,
                FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
                "openai",
            ) | (
                FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
                FormatId::OpenAiChat,
                "openai_responses" | "openai_cli",
            )
        )
    {
        return true;
    }
    if location == "messages[].content[]"
        && matches!(
            (source, target, namespace, key),
            (
                FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
                FormatId::GeminiGenerateContent,
                "gemini",
                "thoughtSignature",
            )
        )
    {
        return true;
    }
    if location == "tools[]" {
        return tool_extension_key_is_cross_format_safe(source, target, namespace, key);
    }
    if location == "thinking" {
        return thinking_extension_key_is_cross_format_safe(source, target, namespace, key);
    }
    if location == "response_format" {
        return response_format_extension_key_is_cross_format_safe(namespace, key);
    }
    matches!(
        (source, target, namespace, key),
        (
            FormatId::OpenAiChat,
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            "openai",
            "stream"
                | "store"
                | "service_tier"
                | "safety_identifier"
                | "prompt_cache_key"
                | "prompt_cache_options"
                | "prompt_cache_retention"
                | "user"
                | "verbosity",
        ) | (
            FormatId::OpenAiChat,
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            "openai_responses",
            "verbosity",
        ) | (
            FormatId::OpenAiChat,
            FormatId::GeminiGenerateContent,
            "openai",
            "web_search_options",
        ) | (
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            FormatId::OpenAiChat,
            "openai_responses" | "openai_cli",
            "stream"
                | "store"
                | "service_tier"
                | "safety_identifier"
                | "prompt_cache_key"
                | "prompt_cache_options"
                | "prompt_cache_retention"
                | "user"
                | "verbosity",
        ) | (
            FormatId::ClaudeMessages,
            _,
            "claude",
            "context_management" | "output_config",
        ) | (
            FormatId::ClaudeMessages,
            FormatId::OpenAiChat | FormatId::GeminiGenerateContent,
            "openai",
            "web_search_options",
        ) | (
            FormatId::GeminiGenerateContent,
            _,
            "gemini",
            "thinking_config" | "raw_tools" | "raw_tool_config",
        ) | (
            FormatId::GeminiGenerateContent,
            FormatId::OpenAiChat,
            "gemini",
            "builtin_tools" | "grounding",
        ) | (
            FormatId::GeminiGenerateContent,
            FormatId::GeminiGenerateContent,
            "gemini",
            _
        ) | (
            FormatId::GeminiGenerateContent,
            FormatId::OpenAiChat,
            "openai",
            "web_search_options",
        )
    )
}

pub(super) fn tool_extension_key_is_cross_format_safe(
    source: FormatId,
    target: FormatId,
    namespace: &str,
    key: &str,
) -> bool {
    matches!(
        (source, target, namespace, key),
        (_, _, "claude", "raw_input_schema")
            | (_, _, "gemini", "raw_parameters")
            | (
                FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
                FormatId::GeminiGenerateContent,
                "openai_responses" | "openai_cli",
                "type",
            )
    )
}

pub(super) fn thinking_extension_key_is_cross_format_safe(
    source: FormatId,
    target: FormatId,
    namespace: &str,
    key: &str,
) -> bool {
    matches!(
        (source, target, namespace, key),
        (
            FormatId::OpenAiChat,
            FormatId::OpenAiResponses
                | FormatId::OpenAiResponsesCompact
                | FormatId::ClaudeMessages
                | FormatId::GeminiGenerateContent,
            "openai",
            "reasoning_effort",
        ) | (
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            FormatId::OpenAiChat | FormatId::ClaudeMessages | FormatId::GeminiGenerateContent,
            "openai_responses" | "openai_cli",
            "effort",
        ) | (
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            FormatId::OpenAiChat,
            "openai_responses" | "openai_cli",
            "summary",
        ) | (
            FormatId::ClaudeMessages,
            _,
            "claude",
            "type" | "budget_tokens" | "output_config",
        ) | (
            FormatId::ClaudeMessages,
            FormatId::OpenAiChat | FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            "openai",
            "reasoning_effort",
        ) | (
            FormatId::GeminiGenerateContent,
            _,
            "gemini",
            "thinking_config" | "includeThoughts" | "thinkingBudget" | "thinkingLevel",
        ) | (
            FormatId::GeminiGenerateContent,
            FormatId::OpenAiChat | FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            "openai",
            "reasoning_effort",
        )
    )
}

pub(super) fn response_format_extension_key_is_cross_format_safe(
    namespace: &str,
    key: &str,
) -> bool {
    matches!((namespace, key), ("openai", _) | ("gemini", "raw_schema"))
}

pub(super) fn extension_field_path(location: &str, namespace: &str, key: &str) -> String {
    if location == "request" {
        format!("{namespace}.{key}")
    } else {
        format!("{location}.{namespace}.{key}")
    }
}
