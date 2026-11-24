use super::*;

pub(super) fn is_embedding_format(format: FormatId) -> bool {
    matches!(
        format,
        FormatId::OpenAiEmbedding
            | FormatId::GeminiEmbedding
            | FormatId::JinaEmbedding
            | FormatId::DoubaoEmbedding
            | FormatId::AliyunMultimodalEmbedding
    )
}

pub(super) fn is_rerank_format(format: FormatId) -> bool {
    matches!(format, FormatId::OpenAiRerank | FormatId::JinaRerank)
}

pub(super) fn validate_embedding_request_conversion(
    source: FormatId,
    target: FormatId,
    request: &CanonicalRequest,
) -> Result<(), FormatError> {
    if !is_embedding_format(source) || !is_embedding_format(target) {
        return Err(FormatError::UnsupportedField {
            format: target.as_str().to_string(),
            field: "embedding".to_string(),
            reason: "embedding requests can only convert to embedding target formats".to_string(),
        });
    }
    let Some(embedding) = request.embedding.as_ref() else {
        return Err(FormatError::RequestParseFailed {
            format: source.as_str().to_string(),
        });
    };
    if embedding.input.is_empty() {
        return Err(FormatError::InvalidTargetField {
            format: source.as_str().to_string(),
            field: "input".to_string(),
            reason: "embedding input must not be empty".to_string(),
        });
    }
    validate_no_cross_format_embedding_extensions(source, target, embedding)?;
    match target {
        FormatId::OpenAiEmbedding => validate_openai_embedding_target(source, target, embedding),
        FormatId::JinaEmbedding => validate_text_embedding_target(source, target, embedding, true),
        FormatId::GeminiEmbedding => validate_gemini_embedding_target(source, target, embedding),
        FormatId::DoubaoEmbedding => validate_doubao_embedding_target(source, target, embedding),
        FormatId::AliyunMultimodalEmbedding => {
            validate_aliyun_embedding_target(source, target, embedding)
        }
        _ => Ok(()),
    }
}

pub(super) fn validate_no_cross_format_embedding_extensions(
    source: FormatId,
    target: FormatId,
    embedding: &crate::protocol::canonical::CanonicalEmbeddingRequest,
) -> Result<(), FormatError> {
    if embedding.extensions.is_empty() {
        return Ok(());
    }
    let target_namespace = embedding_namespace(target);
    if embedding
        .extensions
        .keys()
        .all(|key| key == target_namespace)
    {
        return Ok(());
    }
    Err(FormatError::UnsupportedField {
        format: target.as_str().to_string(),
        field: "embedding.extensions".to_string(),
        reason: format!(
            "{} provider-specific embedding fields cannot be losslessly emitted as {}",
            source.as_str(),
            target.as_str()
        ),
    })
}

pub(super) fn embedding_namespace(format: FormatId) -> &'static str {
    match format {
        FormatId::OpenAiEmbedding => "openai",
        FormatId::GeminiEmbedding => "gemini",
        FormatId::JinaEmbedding => "jina",
        FormatId::DoubaoEmbedding => "doubao",
        FormatId::AliyunMultimodalEmbedding => "aliyun",
        _ => "",
    }
}

pub(super) fn validate_openai_embedding_target(
    source: FormatId,
    target: FormatId,
    embedding: &crate::protocol::canonical::CanonicalEmbeddingRequest,
) -> Result<(), FormatError> {
    if matches!(embedding.input, CanonicalEmbeddingInput::Multimodal(_)) {
        return lossy_embedding_field(
            source,
            target,
            "input",
            "OpenAI embeddings do not support multimodal embedding input",
        );
    }
    if embedding.task.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "task",
            "OpenAI embeddings have no task field",
        );
    }
    if embedding.parameters.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "parameters",
            "OpenAI embeddings have no generic parameters field",
        );
    }
    Ok(())
}

pub(super) fn validate_text_embedding_target(
    source: FormatId,
    target: FormatId,
    embedding: &crate::protocol::canonical::CanonicalEmbeddingRequest,
    allow_task: bool,
) -> Result<(), FormatError> {
    if !matches!(
        embedding.input,
        CanonicalEmbeddingInput::String(_) | CanonicalEmbeddingInput::StringArray(_)
    ) {
        return lossy_embedding_field(
            source,
            target,
            "input",
            "target embedding format only supports text string inputs",
        );
    }
    if embedding.encoding_format.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "encoding_format",
            "target embedding format has no encoding_format field",
        );
    }
    if embedding.user.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "user",
            "target embedding format has no user field",
        );
    }
    if !allow_task && embedding.task.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "task",
            "target embedding format has no task field",
        );
    }
    Ok(())
}

pub(super) fn validate_gemini_embedding_target(
    source: FormatId,
    target: FormatId,
    embedding: &crate::protocol::canonical::CanonicalEmbeddingRequest,
) -> Result<(), FormatError> {
    validate_text_embedding_target(source, target, embedding, true)?;
    if embedding.parameters.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "parameters",
            "Gemini embeddings require named embedContent config fields, not generic parameters",
        );
    }
    if let Some(task) = embedding.task.as_deref() {
        validate_gemini_embedding_task_type(task)?;
    }
    Ok(())
}

pub(super) fn validate_gemini_embedding_task_type(task: &str) -> Result<(), FormatError> {
    let normalized = task.trim().replace(['-', ' '], "_").to_ascii_uppercase();
    if matches!(
        normalized.as_str(),
        "QUERY"
            | "DOCUMENT"
            | "TASK_TYPE_UNSPECIFIED"
            | "RETRIEVAL_QUERY"
            | "RETRIEVAL_DOCUMENT"
            | "TEXT_MATCHING"
            | "SEMANTIC_SIMILARITY"
            | "CLASSIFICATION"
            | "CLUSTERING"
            | "QUESTION_ANSWERING"
            | "FACT_VERIFICATION"
            | "CODE_RETRIEVAL_QUERY"
    ) {
        Ok(())
    } else {
        Err(FormatError::InvalidEnumValue {
            format: FormatId::GeminiEmbedding.as_str().to_string(),
            field: "taskType".to_string(),
            value: task.to_string(),
        })
    }
}

pub(super) fn validate_doubao_embedding_target(
    source: FormatId,
    target: FormatId,
    embedding: &crate::protocol::canonical::CanonicalEmbeddingRequest,
) -> Result<(), FormatError> {
    validate_text_embedding_target(source, target, embedding, false)?;
    if embedding.parameters.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "parameters",
            "Doubao embeddings have no generic parameters field",
        );
    }
    Ok(())
}

pub(super) fn validate_aliyun_embedding_target(
    source: FormatId,
    target: FormatId,
    embedding: &crate::protocol::canonical::CanonicalEmbeddingRequest,
) -> Result<(), FormatError> {
    if matches!(
        embedding.input,
        CanonicalEmbeddingInput::TokenArray(_) | CanonicalEmbeddingInput::TokenArrayArray(_)
    ) {
        return lossy_embedding_field(
            source,
            target,
            "input",
            "Aliyun multimodal embeddings do not support token-array input",
        );
    }
    if embedding.encoding_format.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "encoding_format",
            "Aliyun multimodal embeddings have no encoding_format field",
        );
    }
    if embedding.user.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "user",
            "Aliyun multimodal embeddings have no user field",
        );
    }
    if embedding.task.is_some() {
        return lossy_embedding_field(
            source,
            target,
            "task",
            "Aliyun multimodal embeddings have no task field",
        );
    }
    Ok(())
}

pub(super) fn lossy_embedding_field(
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

pub(super) fn validate_rerank_request_conversion(
    source: FormatId,
    target: FormatId,
    request: &CanonicalRequest,
) -> Result<(), FormatError> {
    if !is_rerank_format(source) || !is_rerank_format(target) {
        return Err(FormatError::UnsupportedField {
            format: target.as_str().to_string(),
            field: "rerank".to_string(),
            reason: "rerank requests can only convert to rerank target formats".to_string(),
        });
    }
    let Some(rerank) = request.rerank.as_ref() else {
        return Err(FormatError::RequestParseFailed {
            format: source.as_str().to_string(),
        });
    };
    if rerank.is_empty() {
        return Err(FormatError::InvalidTargetField {
            format: source.as_str().to_string(),
            field: "query/documents".to_string(),
            reason: "rerank query and documents must not be empty".to_string(),
        });
    }
    if rerank.top_n == Some(0) {
        return Err(FormatError::InvalidTargetField {
            format: source.as_str().to_string(),
            field: "top_n".to_string(),
            reason: "rerank top_n must be greater than zero".to_string(),
        });
    }
    let target_namespace = rerank_namespace(target);
    if !rerank.extensions.is_empty() && !rerank.extensions.keys().all(|key| key == target_namespace)
    {
        return Err(FormatError::UnsupportedField {
            format: target.as_str().to_string(),
            field: "rerank.extensions".to_string(),
            reason: format!(
                "{} provider-specific rerank fields cannot be losslessly emitted as {}",
                source.as_str(),
                target.as_str()
            ),
        });
    }
    Ok(())
}

pub(super) fn rerank_namespace(format: FormatId) -> &'static str {
    match format {
        FormatId::OpenAiRerank => "openai",
        FormatId::JinaRerank => "jina",
        _ => "",
    }
}

pub(super) fn validate_openai_reasoning_effort(
    source: FormatId,
    target: FormatId,
    body: &Value,
    mapped_model: Option<&str>,
) -> Result<(), FormatError> {
    let same_openai_format = source == target
        && matches!(
            source,
            FormatId::OpenAiChat | FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
        );
    let openai_cross_format = matches!(
        (source, target),
        (
            FormatId::OpenAiChat,
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
        ) | (
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            FormatId::OpenAiChat
        )
    );
    if !same_openai_format && !openai_cross_format {
        return Ok(());
    }
    crate::validate_openai_reasoning_request(
        source.as_str(),
        target.as_str(),
        mapped_model.unwrap_or_default(),
        body,
    )
    .map_err(|violation| match violation.kind {
        crate::OpenAiReasoningViolationKind::InvalidEnum => FormatError::InvalidEnumValue {
            format: source.as_str().to_string(),
            field: violation.field,
            value: violation.value.unwrap_or_default(),
        },
        crate::OpenAiReasoningViolationKind::InvalidType
        | crate::OpenAiReasoningViolationKind::UnsupportedForModel => {
            FormatError::InvalidTargetField {
                format: source.as_str().to_string(),
                field: violation.field,
                reason: violation.reason,
            }
        }
    })
}

pub(super) fn validate_openai_prompt_cache_contract(
    source: FormatId,
    body: &Value,
    mapped_model: Option<&str>,
) -> Result<(), FormatError> {
    if !matches!(
        source,
        FormatId::OpenAiChat | FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
    ) {
        return Ok(());
    }
    let provider_model = mapped_model
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| body.get("model").and_then(Value::as_str))
        .unwrap_or_default();
    crate::validate_openai_prompt_cache_request(source.as_str(), provider_model, body).map_err(
        |violation| match violation.kind {
            crate::OpenAiPromptCacheViolationKind::InvalidEnum => FormatError::InvalidEnumValue {
                format: source.as_str().to_string(),
                field: violation.field,
                value: violation.value.unwrap_or_default(),
            },
            crate::OpenAiPromptCacheViolationKind::InvalidType
            | crate::OpenAiPromptCacheViolationKind::UnsupportedForModel
            | crate::OpenAiPromptCacheViolationKind::UnsupportedContentBlock => {
                FormatError::InvalidTargetField {
                    format: source.as_str().to_string(),
                    field: violation.field,
                    reason: violation.reason,
                }
            }
        },
    )
}

pub(super) fn validate_openai_cross_format_store(
    source: FormatId,
    target: FormatId,
    body: &Value,
) -> Result<(), FormatError> {
    if !matches!(
        (source, target),
        (
            FormatId::OpenAiChat,
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact
        ) | (
            FormatId::OpenAiResponses | FormatId::OpenAiResponsesCompact,
            FormatId::OpenAiChat
        )
    ) {
        return Ok(());
    }
    let Some(value) = body.get("store") else {
        return Ok(());
    };
    if target == FormatId::OpenAiResponsesCompact {
        return if value.is_boolean() {
            Ok(())
        } else {
            Err(FormatError::InvalidTargetField {
                format: source.as_str().to_string(),
                field: "store".to_string(),
                reason: "store must be a boolean".to_string(),
            })
        };
    }
    match value.as_bool() {
        Some(false) => Ok(()),
        Some(true) => Err(FormatError::LossyConversionBlocked {
            source_format: source.as_str().to_string(),
            target_format: target.as_str().to_string(),
            field: "store".to_string(),
            reason: "Chat and Responses assign different persistence behavior to store=true"
                .to_string(),
        }),
        None => Err(FormatError::InvalidTargetField {
            format: source.as_str().to_string(),
            field: "store".to_string(),
            reason: "store must be a boolean".to_string(),
        }),
    }
}

pub(super) fn validate_openai_chat_to_responses(body: &Value) -> Result<(), FormatError> {
    let Some(object) = body.as_object() else {
        return Ok(());
    };
    for field in [
        "n",
        "stop",
        "presence_penalty",
        "frequency_penalty",
        "seed",
        "logprobs",
        "stream_options",
    ] {
        if object.contains_key(field) {
            return Err(FormatError::LossyConversionBlocked {
                source_format: FormatId::OpenAiChat.as_str().to_string(),
                target_format: FormatId::OpenAiResponses.as_str().to_string(),
                field: field.to_string(),
                reason: "OpenAI Responses request has no canonical equivalent for this Chat field"
                    .to_string(),
            });
        }
    }
    if openai_chat_request_has_unsupported_responses_cache_breakpoint(object) {
        return Err(FormatError::LossyConversionBlocked {
            source_format: FormatId::OpenAiChat.as_str().to_string(),
            target_format: FormatId::OpenAiResponses.as_str().to_string(),
            field: "messages[].content[].prompt_cache_breakpoint".to_string(),
            reason: "OpenAI Responses supports prompt cache breakpoints only on input_text, input_image, and input_file blocks".to_string(),
        });
    }
    Ok(())
}

pub(super) fn openai_chat_request_has_unsupported_responses_cache_breakpoint(
    request: &Map<String, Value>,
) -> bool {
    request
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .any(|message| {
            let role = message
                .get("role")
                .and_then(Value::as_str)
                .map(str::trim)
                .map(str::to_ascii_lowercase);
            message
                .get("content")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_object)
                .any(|part| {
                    part.contains_key("prompt_cache_breakpoint")
                        && !openai_chat_part_maps_to_cacheable_responses_input(
                            role.as_deref(),
                            part,
                        )
                })
        })
}

pub(super) fn openai_chat_part_maps_to_cacheable_responses_input(
    role: Option<&str>,
    part: &Map<String, Value>,
) -> bool {
    if !matches!(role, Some("user" | "system" | "developer")) {
        return false;
    }
    matches!(
        part.get("type")
            .and_then(Value::as_str)
            .unwrap_or("text")
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "text" | "input_text" | "image_url" | "input_image" | "file" | "input_file"
    )
}

