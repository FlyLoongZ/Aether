use super::*;

pub(crate) fn claude_system_to_canonical_instructions(
    system: Option<&Value>,
) -> Option<Vec<CanonicalInstruction>> {
    let Some(system) = system else {
        return Some(Vec::new());
    };
    match system {
        Value::String(text) => {
            let text = strip_claude_billing_header(text);
            if text.trim().is_empty() {
                Some(Vec::new())
            } else {
                Some(vec![CanonicalInstruction {
                    role: CanonicalRole::System,
                    text,
                    extensions: claude_system_instruction_extensions(BTreeMap::new()),
                }])
            }
        }
        Value::Array(blocks) => {
            let mut instructions = Vec::new();
            for block in blocks {
                let block = block.as_object()?;
                if block.get("type").and_then(Value::as_str).unwrap_or("text") != "text" {
                    continue;
                }
                let text = block
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !text.trim().is_empty() {
                    instructions.push(CanonicalInstruction {
                        role: CanonicalRole::System,
                        text: strip_claude_billing_header(text),
                        extensions: claude_system_instruction_extensions(claude_extensions(
                            block,
                            &["type", "text"],
                        )),
                    });
                }
            }
            Some(instructions)
        }
        _ => None,
    }
}

pub(crate) fn claude_system_instruction_extensions(
    mut extensions: BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    canonical_extension_object_mut(&mut extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(CLAUDE_SYSTEM_SOURCE_MARKER.to_string()),
    );
    extensions
}

pub(crate) fn mark_claude_messages_request_source(extensions: &mut BTreeMap<String, Value>) {
    canonical_extension_object_mut(extensions, AETHER_EXTENSION_NAMESPACE).insert(
        "source".to_string(),
        Value::String(CLAUDE_MESSAGES_REQUEST_SOURCE_MARKER.to_string()),
    );
}

pub(crate) fn is_claude_messages_request(extensions: &BTreeMap<String, Value>) -> bool {
    extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(CLAUDE_MESSAGES_REQUEST_SOURCE_MARKER)
}

pub(crate) fn is_claude_system_instruction(instruction: &CanonicalInstruction) -> bool {
    instruction
        .extensions
        .get(AETHER_EXTENSION_NAMESPACE)
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str)
        == Some(CLAUDE_SYSTEM_SOURCE_MARKER)
}

pub(crate) fn claude_messages_to_canonical(
    messages: Option<&Value>,
) -> Option<Vec<CanonicalMessage>> {
    let Some(messages) = messages else {
        return Some(Vec::new());
    };
    let messages = messages.as_array()?;
    messages
        .iter()
        .map(|message| {
            let message = message.as_object()?;
            let role = openai_role_to_canonical(
                message
                    .get("role")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            );
            Some(CanonicalMessage {
                role,
                content: claude_content_to_canonical_blocks(message.get("content"))?,
                extensions: claude_extensions(message, &["role", "content"]),
            })
        })
        .collect()
}

pub(crate) fn claude_content_to_canonical_blocks(
    content: Option<&Value>,
) -> Option<Vec<CanonicalContentBlock>> {
    let Some(content) = content else {
        return Some(Vec::new());
    };
    match content {
        Value::Null => Some(Vec::new()),
        Value::String(text) => {
            if text.is_empty() {
                Some(Vec::new())
            } else {
                Some(vec![CanonicalContentBlock::Text {
                    text: text.clone(),
                    extensions: BTreeMap::new(),
                }])
            }
        }
        Value::Array(blocks) => {
            let mut canonical = Vec::new();
            let mut next_generated_tool_use_index = 0usize;
            for block in blocks {
                let mut canonical_block = claude_block_to_canonical_block(block)?;
                if let CanonicalContentBlock::ToolUse { id, .. } = &mut canonical_block {
                    if id.trim().is_empty() {
                        *id = format!("toolu_auto_{next_generated_tool_use_index}");
                        next_generated_tool_use_index += 1;
                    }
                }
                canonical.push(canonical_block);
            }
            Some(canonical)
        }
        _ => None,
    }
}

pub(crate) fn claude_block_to_canonical_block(block: &Value) -> Option<CanonicalContentBlock> {
    let block_object = block.as_object()?;
    let raw_type = block_object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match raw_type.as_str() {
        "text" => Some(CanonicalContentBlock::Text {
            text: block_object
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            extensions: claude_extensions(block_object, &["type", "text"]),
        }),
        "thinking" => Some(CanonicalContentBlock::Thinking {
            text: block_object
                .get("thinking")
                .or_else(|| block_object.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            signature: block_object
                .get("signature")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned),
            encrypted_content: None,
            extensions: claude_thinking_extensions(claude_extensions(
                block_object,
                &["type", "thinking", "text", "signature"],
            )),
        }),
        "redacted_thinking" => Some(CanonicalContentBlock::Thinking {
            text: String::new(),
            signature: None,
            encrypted_content: block_object
                .get("data")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            extensions: claude_thinking_extensions(claude_extensions(
                block_object,
                &["type", "data"],
            )),
        }),
        "image" => claude_media_block_to_canonical(block_object, true),
        "document" => claude_media_block_to_canonical(block_object, false),
        "tool_use" => Some(CanonicalContentBlock::ToolUse {
            id: block_object
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            name: block_object
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            input: block_object
                .get("input")
                .cloned()
                .unwrap_or_else(|| json!({})),
            extensions: claude_extensions(block_object, &["type", "id", "name", "input"]),
        }),
        "tool_result" => {
            let content = block_object.get("content").cloned();
            let mut extensions = claude_extensions(
                block_object,
                &["type", "tool_use_id", "content", "is_error"],
            );
            extensions.insert(
                AETHER_EXTENSION_NAMESPACE.to_string(),
                json!({ "source": CLAUDE_TOOL_RESULT_SOURCE_MARKER }),
            );
            Some(CanonicalContentBlock::ToolResult {
                tool_use_id: block_object
                    .get("tool_use_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                name: None,
                output: content.clone(),
                content_text: content.as_ref().map(openai_responses_tool_output_text),
                is_error: block_object
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                extensions,
            })
        }
        _ => Some(CanonicalContentBlock::Unknown {
            raw_type,
            payload: block.clone(),
            extensions: claude_raw_extensions(BTreeMap::new()),
        }),
    }
}

pub(crate) fn claude_media_block_to_canonical(
    block: &Map<String, Value>,
    image: bool,
) -> Option<CanonicalContentBlock> {
    let source = block.get("source")?.as_object()?;
    let source_type = source
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let media_type = source
        .get("media_type")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    match (image, source_type) {
        (true, "base64") => Some(CanonicalContentBlock::Image {
            data: source
                .get("data")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            url: None,
            media_type,
            detail: None,
            extensions: claude_extensions(block, &["type", "source"]),
        }),
        (true, "url") => Some(CanonicalContentBlock::Image {
            data: None,
            url: source
                .get("url")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            media_type: None,
            detail: None,
            extensions: claude_extensions(block, &["type", "source"]),
        }),
        (false, "base64")
            if media_type
                .as_deref()
                .is_some_and(|value| value.starts_with("audio/")) =>
        {
            let format = media_type
                .as_deref()
                .and_then(|value| value.strip_prefix("audio/"))
                .map(ToOwned::to_owned);
            Some(CanonicalContentBlock::Audio {
                data: source
                    .get("data")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                media_type,
                format,
                extensions: claude_extensions(block, &["type", "source"]),
            })
        }
        (false, "base64") => Some(CanonicalContentBlock::File {
            data: source
                .get("data")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            file_id: None,
            file_url: None,
            media_type,
            filename: None,
            extensions: claude_extensions(block, &["type", "source"]),
        }),
        (false, "url") => Some(CanonicalContentBlock::File {
            data: None,
            file_id: None,
            file_url: source
                .get("url")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            media_type: None,
            filename: None,
            extensions: claude_extensions(block, &["type", "source"]),
        }),
        _ => Some(CanonicalContentBlock::Unknown {
            raw_type: block
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            payload: Value::Object(block.clone()),
            extensions: claude_raw_extensions(BTreeMap::new()),
        }),
    }
}

