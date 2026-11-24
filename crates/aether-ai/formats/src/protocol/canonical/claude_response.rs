use super::*;

pub(crate) fn canonical_instructions_to_claude_system(
    instructions: &[CanonicalInstruction],
) -> Option<Value> {
    let instructions = instructions
        .iter()
        .filter(|instruction| !instruction.text.trim().is_empty())
        .collect::<Vec<_>>();
    if instructions.is_empty() {
        return None;
    }
    let mut blocks = Vec::new();
    let mut has_structured_extensions = false;
    for instruction in &instructions {
        let mut block = Map::new();
        block.insert("type".to_string(), Value::String("text".to_string()));
        block.insert("text".to_string(), Value::String(instruction.text.clone()));
        let extra = namespace_extension_object(&instruction.extensions, "claude", &block);
        if !extra.is_empty() {
            has_structured_extensions = true;
            block.extend(extra);
        }
        blocks.push(Value::Object(block));
    }
    if has_structured_extensions {
        Some(Value::Array(blocks))
    } else {
        Some(Value::String(
            instructions
                .iter()
                .map(|instruction| instruction.text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n"),
        ))
    }
}

pub(crate) fn canonical_messages_to_claude(canonical: &CanonicalRequest) -> Option<Vec<Value>> {
    let mut messages = Vec::new();
    for message in &canonical.messages {
        let role = match message.role {
            CanonicalRole::Assistant => "assistant",
            CanonicalRole::Tool => "user",
            CanonicalRole::System | CanonicalRole::Developer => continue,
            CanonicalRole::Unknown | CanonicalRole::User => "user",
        };
        let blocks = canonical_blocks_to_claude(&message.content, message.role.clone())?;
        if blocks.is_empty() {
            continue;
        }
        messages.push(json!({
            "role": role,
            "content": simplify_canonical_claude_content(blocks),
        }));
    }
    Some(messages)
}

pub(crate) fn canonical_blocks_to_claude(
    blocks: &[CanonicalContentBlock],
    role: CanonicalRole,
) -> Option<Vec<Value>> {
    let mut out = Vec::new();
    for block in blocks {
        if let Some(value) = canonical_block_to_claude(block, &role)? {
            out.push(value);
        }
    }
    Some(out)
}

pub(crate) fn canonical_block_to_claude(
    block: &CanonicalContentBlock,
    role: &CanonicalRole,
) -> Option<Option<Value>> {
    match block {
        CanonicalContentBlock::Text { text, extensions } => {
            if text.trim().is_empty() {
                return Some(None);
            }
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("text".to_string()));
            out.insert("text".to_string(), Value::String(text.clone()));
            out.extend(namespace_extension_object(
                extensions,
                CLAUDE_EXTENSION_NAMESPACE,
                &out,
            ));
            Some(Some(Value::Object(out)))
        }
        CanonicalContentBlock::Thinking {
            text,
            signature,
            encrypted_content,
            extensions,
        } => {
            if let Some(data) = encrypted_content
                .as_ref()
                .filter(|value| !value.is_empty())
                .filter(|_| is_claude_thinking_block(extensions))
            {
                let mut out = Map::new();
                out.insert(
                    "type".to_string(),
                    Value::String("redacted_thinking".to_string()),
                );
                out.insert("data".to_string(), Value::String(data.clone()));
                out.extend(namespace_extension_object(
                    extensions,
                    CLAUDE_EXTENSION_NAMESPACE,
                    &out,
                ));
                return Some(Some(Value::Object(out)));
            }
            if !matches!(role, CanonicalRole::Assistant) {
                if text.trim().is_empty() {
                    return Some(None);
                }
                return Some(Some(json!({
                    "type": "text",
                    "text": text,
                })));
            }
            if text.trim().is_empty() {
                return Some(None);
            }
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("thinking".to_string()));
            out.insert("thinking".to_string(), Value::String(text.clone()));
            if let Some(signature) = signature.as_ref().filter(|value| !value.is_empty()) {
                out.insert("signature".to_string(), Value::String(signature.clone()));
            }
            out.extend(namespace_extension_object(
                extensions,
                CLAUDE_EXTENSION_NAMESPACE,
                &out,
            ));
            Some(Some(Value::Object(out)))
        }
        CanonicalContentBlock::Image {
            data,
            url,
            media_type,
            extensions,
            ..
        } => {
            if !matches!(
                role,
                CanonicalRole::User | CanonicalRole::Tool | CanonicalRole::Unknown
            ) {
                return Some(Some(json!({
                    "type": "text",
                    "text": assistant_image_placeholder(url.as_deref(), data.is_some()),
                })));
            }
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("image".to_string()));
            out.insert(
                "source".to_string(),
                claude_source_value(media_type.as_deref(), data.as_deref(), url.as_deref())?,
            );
            out.extend(namespace_extension_object(
                extensions,
                CLAUDE_EXTENSION_NAMESPACE,
                &out,
            ));
            Some(Some(Value::Object(out)))
        }
        CanonicalContentBlock::File {
            data,
            file_id,
            file_url,
            media_type,
            extensions,
            ..
        } => {
            if let Some(file_id) = file_id.as_ref().filter(|value| !value.is_empty()) {
                return Some(Some(json!({
                    "type": "text",
                    "text": format!("[File: {file_id}]"),
                })));
            }
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("document".to_string()));
            out.insert(
                "source".to_string(),
                claude_source_value(media_type.as_deref(), data.as_deref(), file_url.as_deref())?,
            );
            out.extend(namespace_extension_object(
                extensions,
                CLAUDE_EXTENSION_NAMESPACE,
                &out,
            ));
            Some(Some(Value::Object(out)))
        }
        CanonicalContentBlock::Audio {
            data,
            media_type,
            format,
            extensions,
        } => {
            let fallback_media_type = format.as_ref().map(|value| format!("audio/{value}"));
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("document".to_string()));
            out.insert(
                "source".to_string(),
                claude_source_value(
                    media_type.as_deref().or(fallback_media_type.as_deref()),
                    data.as_deref(),
                    None,
                )?,
            );
            out.extend(namespace_extension_object(
                extensions,
                CLAUDE_EXTENSION_NAMESPACE,
                &out,
            ));
            Some(Some(Value::Object(out)))
        }
        CanonicalContentBlock::ToolUse {
            id,
            name,
            input,
            extensions,
        } => {
            let input = remove_empty_pages_from_tool_input_value(name, input);
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("tool_use".to_string()));
            out.insert(
                "id".to_string(),
                Value::String(claude_compatible_tool_use_id(id)),
            );
            out.insert("name".to_string(), Value::String(name.clone()));
            out.insert("input".to_string(), input);
            out.extend(namespace_extension_object(
                extensions,
                CLAUDE_EXTENSION_NAMESPACE,
                &out,
            ));
            Some(Some(Value::Object(out)))
        }
        CanonicalContentBlock::ToolResult {
            tool_use_id,
            output,
            content_text,
            is_error,
            extensions,
            ..
        } => {
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("tool_result".to_string()));
            out.insert(
                "tool_use_id".to_string(),
                Value::String(claude_compatible_tool_use_id(tool_use_id)),
            );
            out.insert(
                "content".to_string(),
                canonical_tool_result_content_to_claude(
                    output.as_ref(),
                    content_text.as_deref(),
                    role,
                    extensions,
                ),
            );
            if *is_error {
                out.insert("is_error".to_string(), Value::Bool(true));
            }
            out.extend(namespace_extension_object(
                extensions,
                CLAUDE_EXTENSION_NAMESPACE,
                &out,
            ));
            Some(Some(Value::Object(out)))
        }
        CanonicalContentBlock::Unknown {
            payload,
            extensions,
            ..
        } if is_claude_raw_block(extensions) => Some(Some(payload.clone())),
        CanonicalContentBlock::Unknown { .. } => Some(None),
    }
}

pub(crate) fn canonical_tool_result_content_to_claude(
    output: Option<&Value>,
    content_text: Option<&str>,
    role: &CanonicalRole,
    extensions: &BTreeMap<String, Value>,
) -> Value {
    if matches!(role, CanonicalRole::Assistant) {
        return output
            .cloned()
            .unwrap_or_else(|| Value::String(content_text.unwrap_or_default().to_string()));
    }

    if is_openai_chat_tool_result(extensions) {
        let text = content_text
            .map(ToOwned::to_owned)
            .or_else(|| output.map(openai_responses_tool_output_text))
            .unwrap_or_default();
        return Value::String(non_empty_tool_result_text(&text));
    }

    match output {
        Some(Value::String(text)) => Value::String(non_empty_tool_result_text(text)),
        Some(Value::Array(parts)) if claude_tool_result_content_blocks_are_wire_safe(parts) => {
            Value::Array(parts.clone())
        }
        Some(Value::Null) => Value::String(non_empty_tool_result_text("")),
        Some(value) => serde_json::to_string(value)
            .map(|text| Value::String(non_empty_tool_result_text(&text)))
            .unwrap_or_else(|_| {
                Value::String(non_empty_tool_result_text(content_text.unwrap_or_default()))
            }),
        None => Value::String(non_empty_tool_result_text(content_text.unwrap_or_default())),
    }
}

pub(crate) fn is_openai_chat_tool_result(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(OPENAI_CHAT_TOOL_RESULT_SOURCE_MARKER)
}

pub(crate) fn non_empty_tool_result_text(text: &str) -> String {
    if text.trim().is_empty() {
        "(empty)".to_string()
    } else {
        text.to_string()
    }
}

pub(crate) fn claude_compatible_tool_use_id(id: &str) -> String {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return "toolu_".to_string();
    }
    if trimmed.starts_with("toolu_") || trimmed.starts_with("call_") {
        trimmed.to_string()
    } else {
        format!("toolu_{trimmed}")
    }
}

pub(crate) fn claude_tool_result_content_blocks_are_wire_safe(parts: &[Value]) -> bool {
    !parts.is_empty()
        && parts.iter().all(|part| {
            part.as_object()
                .and_then(|object| object.get("type"))
                .and_then(Value::as_str)
                .is_some_and(|block_type| {
                    matches!(block_type, "text" | "image" | "document" | "file")
                })
        })
}

pub(crate) fn claude_source_value(
    media_type: Option<&str>,
    data: Option<&str>,
    url: Option<&str>,
) -> Option<Value> {
    if let Some(data) = data.filter(|value| !value.is_empty()) {
        return Some(json!({
            "type": "base64",
            "media_type": media_type.unwrap_or("application/octet-stream"),
            "data": data,
        }));
    }
    url.filter(|value| !value.is_empty()).map(|url| {
        json!({
            "type": "url",
            "url": url,
        })
    })
}

pub(crate) fn simplify_canonical_claude_content(blocks: Vec<Value>) -> Value {
    if blocks.is_empty() {
        return Value::String(String::new());
    }
    let mut text_values = Vec::new();
    for block in &blocks {
        let Some(block_object) = block.as_object() else {
            return Value::Array(blocks);
        };
        if block_object.len() == 2
            && block_object.get("type").and_then(Value::as_str) == Some("text")
        {
            if let Some(text) = block_object.get("text").and_then(Value::as_str) {
                text_values.push(text.to_string());
                continue;
            }
        }
        return Value::Array(blocks);
    }
    Value::String(text_values.join("\n"))
}

pub(crate) fn compact_canonical_claude_messages(messages: Vec<Value>) -> Vec<Value> {
    let mut compact: Vec<Value> = Vec::new();
    for message in messages {
        let role = message
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if let Some(last) = compact.last_mut() {
            let last_role = last
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if last_role == role {
                merge_canonical_claude_message_content(last, message);
                continue;
            }
        }
        compact.push(message);
    }
    if compact
        .first()
        .and_then(|value| value.get("role"))
        .and_then(Value::as_str)
        .is_some_and(|value| value == "assistant")
    {
        compact.insert(0, json!({ "role": "user", "content": "" }));
    }
    compact
}

pub(crate) fn merge_canonical_claude_message_content(target: &mut Value, message: Value) {
    let Some(target_object) = target.as_object_mut() else {
        return;
    };
    let incoming_content = message.get("content").cloned().unwrap_or(Value::Null);
    let merged_blocks = extract_canonical_claude_content_blocks(target_object.get("content"))
        .into_iter()
        .chain(extract_canonical_claude_content_blocks(Some(
            &incoming_content,
        )))
        .collect::<Vec<_>>();
    target_object.insert(
        "content".to_string(),
        simplify_canonical_claude_content(merged_blocks),
    );
}

pub(crate) fn extract_canonical_claude_content_blocks(content: Option<&Value>) -> Vec<Value> {
    match content {
        Some(Value::String(text)) if !text.is_empty() => vec![json!({
            "type": "text",
            "text": text,
        })],
        Some(Value::Array(blocks)) => blocks.clone(),
        _ => Vec::new(),
    }
}

pub(crate) fn canonical_tools_to_claude(canonical: &CanonicalRequest) -> Vec<Value> {
    let mut tools = canonical
        .tools
        .iter()
        .map(|tool| {
            let mut out = Map::new();
            out.insert("name".to_string(), Value::String(tool.name.clone()));
            if let Some(description) = &tool.description {
                out.insert(
                    "description".to_string(),
                    Value::String(description.clone()),
                );
            }
            out.insert(
                "input_schema".to_string(),
                tool.extensions
                    .get("claude")
                    .and_then(Value::as_object)
                    .and_then(|value| value.get("raw_input_schema"))
                    .cloned()
                    .unwrap_or_else(|| {
                        claude_input_schema_from_tool_parameters(tool.parameters.as_ref())
                    }),
            );
            let mut extra = namespace_extension_object(&tool.extensions, "claude", &out);
            extra.remove("raw_input_schema");
            out.extend(extra);
            Value::Object(out)
        })
        .collect::<Vec<_>>();
    if let Some(builtin_tools) = canonical
        .extensions
        .get("claude")
        .and_then(Value::as_object)
        .and_then(|value| value.get("builtin_tools"))
        .and_then(Value::as_array)
    {
        tools.extend(builtin_tools.iter().cloned());
    }
    tools
}

pub(crate) fn claude_input_schema_from_tool_parameters(parameters: Option<&Value>) -> Value {
    match parameters {
        Some(Value::Object(schema)) => {
            let mut schema = schema.clone();
            schema
                .entry("type".to_string())
                .or_insert_with(|| Value::String("object".to_string()));
            schema
                .entry("properties".to_string())
                .or_insert_with(|| json!({}));
            Value::Object(schema)
        }
        Some(Value::Null) | None => json!({"type": "object", "properties": {}}),
        Some(_) => json!({"type": "object", "properties": {}}),
    }
}

pub(crate) fn canonical_tool_choice_to_claude(
    choice: Option<&CanonicalToolChoice>,
    parallel_tool_calls: Option<bool>,
) -> Option<Value> {
    let mut out = match choice {
        Some(CanonicalToolChoice::None) => Some(json!({ "type": "none" })),
        Some(CanonicalToolChoice::Required) => Some(json!({ "type": "any" })),
        Some(CanonicalToolChoice::Auto) => Some(json!({ "type": "auto" })),
        Some(CanonicalToolChoice::Tool { name }) => Some(json!({
            "type": "tool",
            "name": name,
        })),
        None => parallel_tool_calls.map(|_| json!({ "type": "auto" })),
    }?;
    if let Some(parallel_tool_calls) = parallel_tool_calls {
        if let Some(object) = out.as_object_mut() {
            if object.get("type").and_then(Value::as_str) != Some("none") {
                object.insert(
                    "disable_parallel_tool_use".to_string(),
                    Value::Bool(!parallel_tool_calls),
                );
            }
        }
    }
    Some(out)
}

