use super::*;

pub(crate) fn debug_json_bytes(value: &Value) -> Option<usize> {
    serde_json::to_vec(value).ok().map(|bytes| bytes.len())
}

pub(crate) fn debug_json_map_bytes(value: &Map<String, Value>) -> Option<usize> {
    serde_json::to_vec(value).ok().map(|bytes| bytes.len())
}

pub(crate) fn debug_json_option_bytes(value: Option<&Value>) -> Option<usize> {
    value.and_then(debug_json_bytes)
}

pub(crate) fn debug_string_len(value: Option<&str>) -> Option<usize> {
    value.map(str::len)
}

pub(crate) fn debug_string_list_summary(value: Option<&Vec<String>>) -> Option<(usize, usize)> {
    value.map(|values| (values.len(), values.iter().map(String::len).sum::<usize>()))
}

pub(crate) fn debug_json_list_summary(value: &[Value]) -> (usize, usize) {
    (
        value.len(),
        value.iter().filter_map(debug_json_bytes).sum::<usize>(),
    )
}

impl fmt::Debug for CanonicalToolChoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("CanonicalToolChoice");
        match self {
            Self::Auto => debug.field("kind", &"auto"),
            Self::None => debug.field("kind", &"none"),
            Self::Required => debug.field("kind", &"required"),
            Self::Tool { name } => debug.field("kind", &"tool").field("name_len", &name.len()),
        }
        .finish()
    }
}

impl fmt::Debug for CanonicalContentBlock {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("CanonicalContentBlock");
        match self {
            Self::Text { text, extensions } => debug
                .field("kind", &"text")
                .field("text_len", &text.len())
                .field("extension_count", &extensions.len()),
            Self::Thinking {
                text,
                signature,
                encrypted_content,
                extensions,
            } => debug
                .field("kind", &"thinking")
                .field("text_len", &text.len())
                .field("signature_len", &debug_string_len(signature.as_deref()))
                .field(
                    "encrypted_content_len",
                    &debug_string_len(encrypted_content.as_deref()),
                )
                .field("extension_count", &extensions.len()),
            Self::Image {
                data,
                url,
                media_type,
                detail,
                extensions,
            } => debug
                .field("kind", &"image")
                .field("data_len", &debug_string_len(data.as_deref()))
                .field("url_len", &debug_string_len(url.as_deref()))
                .field("media_type", media_type)
                .field("detail", detail)
                .field("extension_count", &extensions.len()),
            Self::File {
                data,
                file_id,
                file_url,
                media_type,
                filename,
                extensions,
            } => debug
                .field("kind", &"file")
                .field("data_len", &debug_string_len(data.as_deref()))
                .field("file_id_len", &debug_string_len(file_id.as_deref()))
                .field("file_url_len", &debug_string_len(file_url.as_deref()))
                .field("media_type", media_type)
                .field("filename_len", &debug_string_len(filename.as_deref()))
                .field("extension_count", &extensions.len()),
            Self::Audio {
                data,
                media_type,
                format,
                extensions,
            } => debug
                .field("kind", &"audio")
                .field("data_len", &debug_string_len(data.as_deref()))
                .field("media_type", media_type)
                .field("format", format)
                .field("extension_count", &extensions.len()),
            Self::ToolUse {
                id,
                name,
                input,
                extensions,
            } => debug
                .field("kind", &"tool_use")
                .field("id_len", &id.len())
                .field("name_len", &name.len())
                .field("input_bytes", &debug_json_bytes(input))
                .field("extension_count", &extensions.len()),
            Self::ToolResult {
                tool_use_id,
                name,
                output,
                content_text,
                is_error,
                extensions,
            } => debug
                .field("kind", &"tool_result")
                .field("tool_use_id_len", &tool_use_id.len())
                .field("name_len", &debug_string_len(name.as_deref()))
                .field("output_bytes", &debug_json_option_bytes(output.as_ref()))
                .field(
                    "content_text_len",
                    &debug_string_len(content_text.as_deref()),
                )
                .field("is_error", is_error)
                .field("extension_count", &extensions.len()),
            Self::Unknown {
                raw_type,
                payload,
                extensions,
            } => debug
                .field("kind", &"unknown")
                .field("raw_type_len", &raw_type.len())
                .field("payload_bytes", &debug_json_bytes(payload))
                .field("extension_count", &extensions.len()),
        }
        .finish()
    }
}

impl fmt::Debug for CanonicalInstruction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalInstruction")
            .field("role", &self.role)
            .field("text_len", &self.text.len())
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalMessage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalMessage")
            .field("role", &self.role)
            .field("content_count", &self.content.len())
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalGenerationConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalGenerationConfig")
            .field("max_tokens", &self.max_tokens)
            .field("temperature", &self.temperature)
            .field("top_p", &self.top_p)
            .field("top_k", &self.top_k)
            .field(
                "stop_sequences",
                &debug_string_list_summary(self.stop_sequences.as_ref()),
            )
            .field("n", &self.n)
            .field("presence_penalty", &self.presence_penalty)
            .field("frequency_penalty", &self.frequency_penalty)
            .field("seed", &self.seed)
            .field("logprobs", &self.logprobs)
            .field("top_logprobs", &self.top_logprobs)
            .finish()
    }
}

impl fmt::Debug for CanonicalToolDefinition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalToolDefinition")
            .field("name_len", &self.name.len())
            .field(
                "description_len",
                &debug_string_len(self.description.as_deref()),
            )
            .field(
                "parameters_bytes",
                &debug_json_option_bytes(self.parameters.as_ref()),
            )
            .field("strict", &self.strict)
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalThinkingConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalThinkingConfig")
            .field("enabled", &self.enabled)
            .field("budget_tokens", &self.budget_tokens)
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalResponseFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalResponseFormat")
            .field("format_type_len", &self.format_type.len())
            .field(
                "json_schema_bytes",
                &debug_json_option_bytes(self.json_schema.as_ref()),
            )
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalUsage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalUsage")
            .field("input_tokens", &self.input_tokens)
            .field(
                "input_tokens_include_cache",
                &self.input_tokens_include_cache,
            )
            .field("output_tokens", &self.output_tokens)
            .field("total_tokens", &self.total_tokens)
            .field("cache_read_tokens", &self.cache_read_tokens)
            .field("cache_write_tokens", &self.cache_write_tokens)
            .field(
                "cache_creation_ephemeral_5m_tokens",
                &self.cache_creation_ephemeral_5m_tokens,
            )
            .field(
                "cache_creation_ephemeral_1h_tokens",
                &self.cache_creation_ephemeral_1h_tokens,
            )
            .field("reasoning_tokens", &self.reasoning_tokens)
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalEmbeddingInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("CanonicalEmbeddingInput");
        match self {
            Self::String(value) => debug
                .field("kind", &"string")
                .field("item_count", &1)
                .field("total_text_bytes", &value.len()),
            Self::StringArray(values) => debug
                .field("kind", &"string_array")
                .field("item_count", &values.len())
                .field(
                    "total_text_bytes",
                    &values.iter().map(String::len).sum::<usize>(),
                ),
            Self::TokenArray(values) => debug
                .field("kind", &"token_array")
                .field("item_count", &values.len()),
            Self::TokenArrayArray(values) => debug
                .field("kind", &"token_array_array")
                .field("item_count", &values.len())
                .field(
                    "total_token_count",
                    &values.iter().map(Vec::len).sum::<usize>(),
                ),
            Self::Multimodal(values) => debug
                .field("kind", &"multimodal")
                .field("item_count", &values.len()),
        }
        .finish()
    }
}

impl fmt::Debug for CanonicalEmbeddingContent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalEmbeddingContent")
            .field("text_len", &debug_string_len(self.text.as_deref()))
            .field("image_len", &debug_string_len(self.image.as_deref()))
            .field("video_len", &debug_string_len(self.video.as_deref()))
            .field(
                "multi_images_summary",
                &self
                    .multi_images
                    .as_ref()
                    .map(|images| (images.len(), images.iter().map(String::len).sum::<usize>())),
            )
            .finish()
    }
}

impl fmt::Debug for CanonicalEmbeddingRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalEmbeddingRequest")
            .field("input", &self.input)
            .field("encoding_format", &self.encoding_format)
            .field("dimensions", &self.dimensions)
            .field("task_len", &debug_string_len(self.task.as_deref()))
            .field("user_len", &debug_string_len(self.user.as_deref()))
            .field(
                "parameters_bytes",
                &self.parameters.as_ref().and_then(debug_json_map_bytes),
            )
            .field("parameter_count", &self.parameters.as_ref().map(Map::len))
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalRerankRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalRerankRequest")
            .field("query_len", &self.query.len())
            .field("documents", &debug_json_list_summary(&self.documents))
            .field("top_n", &self.top_n)
            .field("return_documents", &self.return_documents)
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalEmbedding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalEmbedding")
            .field("index", &self.index)
            .field("embedding_len", &self.embedding.len())
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalEmbeddingResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalEmbeddingResponse")
            .field("id_len", &self.id.len())
            .field("model_len", &self.model.len())
            .field("embedding_count", &self.embeddings.len())
            .field("usage", &self.usage)
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalRequest")
            .field("model_len", &self.model.len())
            .field("instruction_count", &self.instructions.len())
            .field("system_len", &debug_string_len(self.system.as_deref()))
            .field("message_count", &self.messages.len())
            .field("embedding", &self.embedding)
            .field("rerank", &self.rerank)
            .field("generation", &self.generation)
            .field("tool_count", &self.tools.len())
            .field("tool_choice", &self.tool_choice)
            .field("thinking", &self.thinking)
            .field("response_format", &self.response_format)
            .field("parallel_tool_calls", &self.parallel_tool_calls)
            .field(
                "metadata_bytes",
                &debug_json_option_bytes(self.metadata.as_ref()),
            )
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalResponseOutput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalResponseOutput")
            .field("index", &self.index)
            .field("role", &self.role)
            .field("content_count", &self.content.len())
            .field("stop_reason", &self.stop_reason)
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

impl fmt::Debug for CanonicalResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalResponse")
            .field("id_len", &self.id.len())
            .field("model_len", &self.model.len())
            .field("output_count", &self.outputs.len())
            .field("content_count", &self.content.len())
            .field("stop_reason", &self.stop_reason)
            .field("usage", &self.usage)
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

