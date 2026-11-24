use super::*;

pub(crate) fn openai_role_to_canonical(role: &str) -> CanonicalRole {
    match role.trim().to_ascii_lowercase().as_str() {
        "user" => CanonicalRole::User,
        "assistant" => CanonicalRole::Assistant,
        "system" => CanonicalRole::System,
        "developer" => CanonicalRole::Developer,
        "tool" | "function" => CanonicalRole::Tool,
        _ => CanonicalRole::Unknown,
    }
}

pub(crate) fn canonical_message_to_openai_chat_messages(message: &CanonicalMessage) -> Vec<Value> {
    let mut messages = Vec::new();
    let mut pending_start = 0usize;
    let mut saw_tool_result = false;

    for (index, block) in message.content.iter().enumerate() {
        if let CanonicalContentBlock::ToolResult { .. } = block {
            saw_tool_result = true;
            if pending_start < index {
                if let Some(message_value) = canonical_message_blocks_to_openai_chat(
                    message,
                    &message.content[pending_start..index],
                    false,
                ) {
                    messages.push(message_value);
                }
            }
            messages.push(canonical_tool_result_to_openai_chat(block));
            pending_start = index + 1;
        }
    }

    if !saw_tool_result {
        return vec![canonical_message_without_tool_results_to_openai_chat(
            message,
        )];
    }

    if pending_start < message.content.len() {
        if let Some(message_value) = canonical_message_blocks_to_openai_chat(
            message,
            &message.content[pending_start..],
            false,
        ) {
            messages.push(message_value);
        }
    }

    messages
}

pub(crate) fn canonical_message_without_tool_results_to_openai_chat(
    message: &CanonicalMessage,
) -> Value {
    debug_assert!(
        !message
            .content
            .iter()
            .any(|block| matches!(block, CanonicalContentBlock::ToolResult { .. })),
        "single OpenAI Chat message emission requires no ToolResult blocks; use canonical_message_to_openai_chat_messages"
    );
    canonical_message_blocks_to_openai_chat(message, &message.content, true)
        .expect("include_empty=true always emits a chat message")
}

pub(crate) fn canonical_message_blocks_to_openai_chat(
    message: &CanonicalMessage,
    content: &[CanonicalContentBlock],
    include_empty: bool,
) -> Option<Value> {
    let mut output = Map::new();
    output.insert(
        "role".to_string(),
        Value::String(
            match message.role {
                CanonicalRole::Assistant => "assistant",
                CanonicalRole::System => "system",
                CanonicalRole::Developer => "system",
                CanonicalRole::Tool => "tool",
                CanonicalRole::Unknown | CanonicalRole::User => "user",
            }
            .to_string(),
        ),
    );
    let mut content_parts = Vec::new();
    let mut tool_calls = Vec::new();
    let mut reasoning_segments = Vec::new();
    let mut reasoning_parts = Vec::new();
    for block in content {
        match block {
            CanonicalContentBlock::Thinking {
                text,
                signature,
                encrypted_content,
                extensions,
            } if matches!(message.role, CanonicalRole::Assistant) => {
                if let Some(data) = encrypted_content.as_ref().filter(|value| !value.is_empty()) {
                    reasoning_parts.push(json!({
                        "type": "redacted_thinking",
                        "data": data,
                    }));
                    continue;
                }
                if !text.trim().is_empty() {
                    let omit_reasoning_content = extensions
                        .get("openai")
                        .and_then(|value| value.get("omit_reasoning_content"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let omit_reasoning_parts = extensions
                        .get("openai")
                        .and_then(|value| value.get("omit_reasoning_parts"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if !omit_reasoning_content {
                        reasoning_segments.push(text.clone());
                    }
                    if !omit_reasoning_parts {
                        let mut reasoning_part = Map::new();
                        reasoning_part
                            .insert("type".to_string(), Value::String("thinking".to_string()));
                        reasoning_part.insert("thinking".to_string(), Value::String(text.clone()));
                        if let Some(signature) =
                            signature.as_ref().filter(|value| !value.is_empty())
                        {
                            reasoning_part
                                .insert("signature".to_string(), Value::String(signature.clone()));
                        }
                        reasoning_parts.push(Value::Object(reasoning_part));
                    }
                }
            }
            CanonicalContentBlock::ToolUse {
                id,
                name,
                input,
                extensions,
            } => tool_calls.push(canonical_tool_use_to_openai_chat_tool_call(
                id, name, input, extensions,
            )),
            CanonicalContentBlock::ToolResult { .. } => {}
            other => {
                if let Some(part) = canonical_content_block_to_openai_part(other) {
                    content_parts.push(part);
                }
            }
        }
    }
    if !include_empty
        && content_parts.is_empty()
        && tool_calls.is_empty()
        && reasoning_segments.is_empty()
        && reasoning_parts.is_empty()
    {
        return None;
    }
    output.insert(
        "content".to_string(),
        if !tool_calls.is_empty() && content_parts.is_empty() {
            Value::Null
        } else {
            openai_content_value_from_parts(content_parts, false)
        },
    );
    if !tool_calls.is_empty() {
        output.insert("tool_calls".to_string(), Value::Array(tool_calls));
    }
    if !reasoning_segments.is_empty() {
        output.insert(
            "reasoning_content".to_string(),
            Value::String(reasoning_segments.join("")),
        );
    }
    if !reasoning_parts.is_empty() {
        output.insert("reasoning_parts".to_string(), Value::Array(reasoning_parts));
    }
    Some(Value::Object(output))
}

pub(crate) fn canonical_tool_result_to_openai_chat(block: &CanonicalContentBlock) -> Value {
    let CanonicalContentBlock::ToolResult {
        tool_use_id,
        content_text,
        output: result_output,
        is_error,
        extensions,
        ..
    } = block
    else {
        unreachable!("canonical_tool_result_to_openai_chat requires ToolResult");
    };

    let mut output = Map::new();
    output.insert("role".to_string(), Value::String("tool".to_string()));
    output.insert(
        "tool_call_id".to_string(),
        Value::String(tool_use_id.clone()),
    );
    let content = if is_claude_tool_result(extensions) {
        let content =
            openai_chat_tool_result_content(result_output.as_ref(), content_text.as_deref());
        if *is_error {
            openai_chat_tool_error_content(content)
        } else {
            content
        }
    } else if is_openai_responses_tool_result(extensions) {
        openai_responses_tool_result_content_for_chat(
            result_output.as_ref(),
            content_text.as_deref(),
        )
    } else {
        result_output
            .clone()
            .unwrap_or_else(|| Value::String(content_text.clone().unwrap_or_default()))
    };
    output.insert("content".to_string(), content);
    Value::Object(output)
}

pub(crate) fn claude_thinking_extensions(
    mut extensions: BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    canonical_extension_object_mut(&mut extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(CLAUDE_THINKING_SOURCE_MARKER.to_string()),
    );
    extensions
}

pub(crate) fn claude_raw_extensions(
    mut extensions: BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    canonical_extension_object_mut(&mut extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(CLAUDE_RAW_SOURCE_MARKER.to_string()),
    );
    extensions
}

pub(crate) fn openai_responses_raw_extensions(
    mut extensions: BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    canonical_extension_object_mut(&mut extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(OPENAI_RESPONSES_RAW_SOURCE_MARKER.to_string()),
    );
    extensions
}

pub(crate) fn openai_responses_raw_content_extensions(
    mut extensions: BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    canonical_extension_object_mut(&mut extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(OPENAI_RESPONSES_RAW_CONTENT_SOURCE_MARKER.to_string()),
    );
    extensions
}

pub(crate) fn mark_openai_responses_content_block(extensions: &mut BTreeMap<String, Value>) {
    canonical_extension_object_mut(extensions, AETHER_EXTENSION_NAMESPACE).insert(
        OPENAI_RESPONSES_CONTENT_MARKER.to_string(),
        Value::Bool(true),
    );
}

pub(crate) fn openai_thinking_extensions(
    mut extensions: BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    canonical_extension_object_mut(&mut extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(OPENAI_THINKING_SOURCE_MARKER.to_string()),
    );
    extensions
}

pub(crate) fn mark_openai_custom_tool_call(extensions: &mut BTreeMap<String, Value>) {
    canonical_extension_object_mut(extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(OPENAI_CUSTOM_TOOL_CALL_SOURCE_MARKER.to_string()),
    );
}

pub(crate) fn remember_openai_responses_tool_call_item_id(
    extensions: &mut BTreeMap<String, Value>,
    item_object: &Map<String, Value>,
) {
    if let Some(item_id) = item_object
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        canonical_extension_object_mut(extensions, OPENAI_RESPONSES_EXTENSION_NAMESPACE)
            .insert("item_id".to_string(), Value::String(item_id.to_string()));
    }
}

pub(crate) fn mark_openai_output_audio(extensions: &mut BTreeMap<String, Value>) {
    canonical_extension_object_mut(extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(OPENAI_OUTPUT_AUDIO_SOURCE_MARKER.to_string()),
    );
}

pub(crate) fn mark_openai_responses_input_message(extensions: &mut BTreeMap<String, Value>) {
    canonical_extension_object_mut(extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(OPENAI_RESPONSES_INPUT_MESSAGE_SOURCE_MARKER.to_string()),
    );
}

pub(crate) fn is_claude_thinking_block(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(CLAUDE_THINKING_SOURCE_MARKER)
}

pub(crate) fn is_claude_raw_block(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(CLAUDE_RAW_SOURCE_MARKER)
}

pub(crate) fn is_openai_responses_raw_block(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(OPENAI_RESPONSES_RAW_SOURCE_MARKER)
}

pub(crate) fn is_openai_responses_raw_content_block(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(OPENAI_RESPONSES_RAW_CONTENT_SOURCE_MARKER)
}

pub(crate) fn is_openai_responses_content_block(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get(OPENAI_RESPONSES_CONTENT_MARKER))
        .and_then(Value::as_bool)
        == Some(true)
}

pub(crate) fn is_openai_responses_input_message(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(OPENAI_RESPONSES_INPUT_MESSAGE_SOURCE_MARKER)
}

pub(crate) fn is_openai_thinking_block(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(OPENAI_THINKING_SOURCE_MARKER)
}

pub(crate) fn is_openai_custom_tool_call(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(OPENAI_CUSTOM_TOOL_CALL_SOURCE_MARKER)
}

pub(crate) fn is_openai_output_audio_block(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(OPENAI_OUTPUT_AUDIO_SOURCE_MARKER)
}

pub(crate) fn is_claude_tool_result(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(CLAUDE_TOOL_RESULT_SOURCE_MARKER)
}

pub(crate) fn is_cross_format_tool_result(extensions: &BTreeMap<String, Value>) -> bool {
    is_claude_tool_result(extensions)
        || is_openai_chat_tool_result(extensions)
        || is_openai_responses_tool_result(extensions)
}

pub(crate) fn is_openai_responses_tool_result(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(OPENAI_RESPONSES_TOOL_RESULT_SOURCE_MARKER)
}

pub(crate) fn openai_responses_tool_result_content_for_chat(
    output: Option<&Value>,
    content_text: Option<&str>,
) -> Value {
    if let Some(text) = content_text {
        return Value::String(text.to_string());
    }
    match output {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(value) => Value::String(value.to_string()),
        None => Value::String(String::new()),
    }
}

pub(crate) fn openai_chat_tool_result_content(
    output: Option<&Value>,
    content_text: Option<&str>,
) -> Value {
    match output {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(Value::Array(parts)) => anthropic_tool_result_blocks_to_openai_chat_content(parts),
        Some(value) => Value::String(value.to_string()),
        None => Value::String(content_text.unwrap_or_default().to_string()),
    }
}

pub(crate) fn openai_chat_tool_error_content(content: Value) -> Value {
    match content {
        Value::String(text) if text.is_empty() => {
            Value::String(OPENAI_CHAT_TOOL_ERROR_PREFIX.to_string())
        }
        Value::String(text) => Value::String(format!("{OPENAI_CHAT_TOOL_ERROR_PREFIX}\n{text}")),
        Value::Array(parts) => {
            let mut prefixed_parts = Vec::with_capacity(parts.len() + 1);
            prefixed_parts.push(openai_text_part(OPENAI_CHAT_TOOL_ERROR_PREFIX));
            prefixed_parts.extend(parts);
            Value::Array(prefixed_parts)
        }
        value => Value::String(format!("{OPENAI_CHAT_TOOL_ERROR_PREFIX}\n{value}")),
    }
}

pub(crate) fn anthropic_tool_result_blocks_to_openai_chat_content(parts: &[Value]) -> Value {
    if let Some(text) = anthropic_text_blocks_to_string(parts) {
        return Value::String(text);
    }

    let mut has_media_part = false;
    let mut converted_parts = Vec::with_capacity(parts.len());
    for part in parts {
        let Some(openai_part) = anthropic_tool_result_block_to_openai_chat_part(part) else {
            return Value::String(Value::Array(parts.to_vec()).to_string());
        };
        if !openai_chat_part_is_text(&openai_part) {
            has_media_part = true;
        }
        converted_parts.push(openai_part);
    }

    if has_media_part {
        Value::Array(converted_parts)
    } else {
        Value::String(openai_text_parts_to_string(&converted_parts))
    }
}

pub(crate) fn anthropic_text_blocks_to_string(parts: &[Value]) -> Option<String> {
    let mut texts = Vec::with_capacity(parts.len());
    for part in parts {
        let part_object = part.as_object()?;
        if part_object.get("type").and_then(Value::as_str) != Some("text") {
            return None;
        }
        texts.push(part_object.get("text").and_then(Value::as_str)?);
    }
    Some(texts.join("\n\n"))
}

pub(crate) fn anthropic_tool_result_block_to_openai_chat_part(part: &Value) -> Option<Value> {
    let part_object = part.as_object()?;
    match part_object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "text" => Some(openai_text_part(
            part_object
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )),
        "image" => anthropic_image_block_to_openai_chat_part(part_object),
        "document" | "file" => anthropic_document_block_to_openai_chat_part(part_object),
        _ => None,
    }
}

pub(crate) fn anthropic_image_block_to_openai_chat_part(
    block: &Map<String, Value>,
) -> Option<Value> {
    let source = block.get("source")?.as_object()?;
    match source
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "base64" => {
            let media_type = anthropic_source_media_type(source)?;
            let data = anthropic_source_str(source, "data")?;
            Some(json!({
                "type": "image_url",
                "image_url": {
                    "url": format!("data:{media_type};base64,{data}"),
                },
            }))
        }
        "url" => {
            let url = anthropic_source_str(source, "url")?;
            Some(json!({
                "type": "image_url",
                "image_url": {
                    "url": url,
                },
            }))
        }
        _ => None,
    }
}

pub(crate) fn anthropic_document_block_to_openai_chat_part(
    block: &Map<String, Value>,
) -> Option<Value> {
    let source = block.get("source")?.as_object()?;
    match source
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "base64" => {
            let media_type = anthropic_source_media_type(source)?;
            let data = anthropic_source_str(source, "data")?;
            Some(json!({
                "type": "file",
                "file": {
                    "file_data": format!("data:{media_type};base64,{data}"),
                },
            }))
        }
        "url" => {
            let url = anthropic_source_str(source, "url")?;
            Some(openai_text_part(format!("[File: {url}]")))
        }
        "text" => anthropic_source_str(source, "data").map(openai_text_part),
        _ => None,
    }
}

pub(crate) fn openai_text_part(text: impl Into<String>) -> Value {
    json!({
        "type": "text",
        "text": text.into(),
    })
}

pub(crate) fn openai_chat_part_is_text(part: &Value) -> bool {
    part.as_object()
        .and_then(|object| object.get("type"))
        .and_then(Value::as_str)
        == Some("text")
}

pub(crate) fn openai_text_parts_to_string(parts: &[Value]) -> String {
    parts
        .iter()
        .filter_map(|part| {
            part.as_object()
                .and_then(|object| object.get("text"))
                .and_then(Value::as_str)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(crate) fn anthropic_source_media_type(source: &Map<String, Value>) -> Option<&str> {
    source
        .get("media_type")
        .or_else(|| source.get("mime_type"))
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
}

pub(crate) fn anthropic_source_str<'a>(
    source: &'a Map<String, Value>,
    key: &str,
) -> Option<&'a str> {
    source
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
}
