use super::*;

pub(crate) fn openai_message_content_blocks(
    message: &Map<String, Value>,
) -> Option<Vec<CanonicalContentBlock>> {
    let role = openai_role_to_canonical(message.get("role").and_then(Value::as_str).unwrap_or(""));
    let mut blocks = if role == CanonicalRole::Tool {
        Vec::new()
    } else {
        openai_content_to_blocks(message.get("content"))?
    };
    if role == CanonicalRole::Assistant {
        let reasoning_blocks = openai_reasoning_blocks(message);
        if !reasoning_blocks.is_empty() {
            blocks.splice(0..0, reasoning_blocks);
        } else if let Some(reasoning_content) = message
            .get("reasoning_content")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
        {
            let mut extensions = BTreeMap::new();
            canonical_extension_object_mut(&mut extensions, "openai")
                .insert("omit_reasoning_parts".to_string(), Value::Bool(true));
            let extensions = openai_thinking_extensions(extensions);
            blocks.insert(
                0,
                CanonicalContentBlock::Thinking {
                    text: reasoning_content.to_string(),
                    signature: None,
                    encrypted_content: None,
                    extensions,
                },
            );
        }
        if let Some(audio_object) = message.get("audio").and_then(Value::as_object) {
            blocks.push(openai_chat_audio_to_canonical_block(audio_object));
        }
    }
    let mut saw_tool_calls = false;
    if let Some(tool_calls) = message.get("tool_calls").and_then(Value::as_array) {
        for tool_call in tool_calls {
            let tool_call = tool_call.as_object()?;
            let tool_call_type = tool_call
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("function")
                .trim()
                .to_ascii_lowercase();
            saw_tool_calls = true;
            let id = tool_call
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if tool_call_type == "custom" {
                let custom = tool_call.get("custom").and_then(Value::as_object)?;
                let name = custom
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("custom_tool")
                    .to_string();
                let mut extensions = openai_extensions(tool_call, &["id", "type"]);
                mark_openai_custom_tool_call(&mut extensions);
                blocks.push(CanonicalContentBlock::ToolUse {
                    id,
                    name,
                    input: parse_jsonish_value(
                        custom.get("input").or_else(|| custom.get("arguments")),
                    ),
                    extensions,
                });
            } else {
                let function = tool_call.get("function").and_then(Value::as_object)?;
                blocks.push(CanonicalContentBlock::ToolUse {
                    id,
                    name: function
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    input: parse_jsonish_value(function.get("arguments")),
                    extensions: openai_extensions(tool_call, &["id", "type", "function"]),
                });
            }
        }
    }
    if role == CanonicalRole::Assistant && !saw_tool_calls {
        if let Some(function_call) = message.get("function_call").and_then(Value::as_object) {
            let name = function_call
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            blocks.push(CanonicalContentBlock::ToolUse {
                id: message
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or(name.as_str())
                    .to_string(),
                name,
                input: parse_jsonish_value(function_call.get("arguments")),
                extensions: openai_extensions(message, &["role", "content", "function_call"]),
            });
        }
    }
    if role == CanonicalRole::Tool {
        let text = openai_content_text(message.get("content"));
        let mut extensions = openai_extensions(message, &["role", "content", "tool_call_id"]);
        extensions.insert(
            AETHER_EXTENSION_NAMESPACE.to_string(),
            json!({ "source": OPENAI_CHAT_TOOL_RESULT_SOURCE_MARKER }),
        );
        blocks.push(CanonicalContentBlock::ToolResult {
            tool_use_id: message
                .get("tool_call_id")
                .and_then(Value::as_str)
                .or_else(|| message.get("name").and_then(Value::as_str))
                .unwrap_or_default()
                .to_string(),
            name: None,
            output: message.get("content").cloned(),
            content_text: Some(if text.is_empty() {
                message
                    .get("content")
                    .map(openai_responses_tool_output_text)
                    .unwrap_or_default()
            } else {
                text
            }),
            is_error: false,
            extensions,
        });
    }
    Some(blocks)
}

pub(crate) fn openai_chat_audio_to_canonical_block(
    audio_object: &Map<String, Value>,
) -> CanonicalContentBlock {
    let mut extensions = BTreeMap::from([(
        "openai".to_string(),
        json!({ "audio": Value::Object(audio_object.clone()) }),
    )]);
    mark_openai_output_audio(&mut extensions);
    CanonicalContentBlock::Audio {
        data: audio_object
            .get("data")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        media_type: None,
        format: None,
        extensions,
    }
}

pub(crate) fn openai_reasoning_blocks(message: &Map<String, Value>) -> Vec<CanonicalContentBlock> {
    let Some(reasoning_parts) = message.get("reasoning_parts").and_then(Value::as_array) else {
        return Vec::new();
    };
    let omit_reasoning_content = message.get("reasoning_content").is_none();
    let mut blocks = Vec::new();
    for part in reasoning_parts {
        let Some(part_object) = part.as_object() else {
            continue;
        };
        match part_object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("thinking")
        {
            "thinking" => {
                let text = part_object
                    .get("thinking")
                    .or_else(|| part_object.get("text"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if text.trim().is_empty() {
                    continue;
                }
                let mut extensions =
                    openai_extensions(part_object, &["type", "thinking", "text", "signature"]);
                if omit_reasoning_content {
                    canonical_extension_object_mut(&mut extensions, "openai")
                        .insert("omit_reasoning_content".to_string(), Value::Bool(true));
                }
                let extensions = openai_thinking_extensions(extensions);
                blocks.push(CanonicalContentBlock::Thinking {
                    text: text.to_string(),
                    signature: part_object
                        .get("signature")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                        .map(ToOwned::to_owned),
                    encrypted_content: None,
                    extensions,
                });
            }
            "redacted_thinking" => {
                if let Some(data) = part_object
                    .get("data")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                {
                    let extensions = openai_thinking_extensions(openai_extensions(
                        part_object,
                        &["type", "data"],
                    ));
                    blocks.push(CanonicalContentBlock::Thinking {
                        text: String::new(),
                        signature: None,
                        encrypted_content: Some(data.to_string()),
                        extensions,
                    });
                }
            }
            _ => {}
        }
    }
    blocks
}

pub(crate) fn openai_responses_input_to_canonical_messages(
    input: Option<&Value>,
) -> Option<Vec<CanonicalMessage>> {
    let Some(input) = input else {
        return Some(Vec::new());
    };
    match input {
        Value::Null => Some(Vec::new()),
        Value::String(text) => {
            if text.trim().is_empty() {
                Some(Vec::new())
            } else {
                Some(vec![CanonicalMessage {
                    role: CanonicalRole::User,
                    content: vec![CanonicalContentBlock::Text {
                        text: text.clone(),
                        extensions: BTreeMap::new(),
                    }],
                    extensions: BTreeMap::new(),
                }])
            }
        }
        Value::Array(items) => {
            let mut messages = Vec::new();
            let mut next_generated_tool_call_index = 0usize;
            let mut pending_reasoning: Option<CanonicalContentBlock> = None;
            for item in items {
                if let Some(text) = item.as_str() {
                    if !text.trim().is_empty() {
                        messages.push(CanonicalMessage {
                            role: CanonicalRole::User,
                            content: vec![CanonicalContentBlock::Text {
                                text: text.to_string(),
                                extensions: BTreeMap::new(),
                            }],
                            extensions: BTreeMap::new(),
                        });
                    }
                    pending_reasoning = None;
                    continue;
                }
                let Some(item_object) = item.as_object() else {
                    messages.push(openai_responses_opaque_input_item_message(
                        item,
                        String::new(),
                    ));
                    pending_reasoning = None;
                    continue;
                };
                let item_type = item_object
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("message")
                    .trim()
                    .to_ascii_lowercase();
                match item_type.as_str() {
                    "reasoning" => {
                        let reasoning = openai_responses_reasoning_block_from_item(item_object);
                        let previous_signature = reasoning.as_ref().and_then(|block| match block {
                            CanonicalContentBlock::Thinking {
                                text,
                                encrypted_content: Some(carrier),
                                ..
                            } if text.trim().is_empty() => decode_gemini_tool_signature_carrier(
                                carrier,
                            )
                            .and_then(|(signature, direction)| {
                                (direction == GeminiToolSignatureCarrierDirection::Previous)
                                    .then_some(signature)
                            }),
                            _ => None,
                        });
                        if let Some(signature) = previous_signature {
                            if attach_gemini_signature_to_previous_tool_use(
                                &mut messages,
                                signature,
                            ) {
                                pending_reasoning = None;
                                continue;
                            }
                        }
                        pending_reasoning = reasoning;
                    }
                    "message" => {
                        let role = openai_role_to_canonical(
                            item_object
                                .get("role")
                                .and_then(Value::as_str)
                                .unwrap_or("user"),
                        );
                        let is_assistant = role == CanonicalRole::Assistant;
                        let mut extensions =
                            openai_responses_extensions(item_object, &["type", "role", "content"]);
                        mark_openai_responses_input_message(&mut extensions);
                        let mut message = CanonicalMessage {
                            role,
                            content: openai_responses_content_to_blocks(
                                item_object.get("content"),
                            )?,
                            extensions,
                        };
                        if is_assistant {
                            if let Some(reasoning) = pending_reasoning.take() {
                                prepend_openai_responses_reasoning_block(&mut message, reasoning);
                            }
                        } else {
                            pending_reasoning = None;
                        }
                        messages.push(message);
                    }
                    "function_call" => {
                        let name = item_object
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .unwrap_or_default()
                            .to_string();
                        let id = item_object
                            .get("call_id")
                            .or_else(|| item_object.get("id"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                            .map(ToOwned::to_owned)
                            .unwrap_or_else(|| {
                                let generated =
                                    format!("call_auto_{next_generated_tool_call_index}");
                                next_generated_tool_call_index += 1;
                                generated
                            });
                        let mut extensions = openai_responses_extensions(
                            item_object,
                            &["type", "call_id", "id", "name", "arguments"],
                        );
                        remember_openai_responses_tool_call_item_id(&mut extensions, item_object);
                        let tool_use = CanonicalContentBlock::ToolUse {
                            id,
                            name,
                            input: parse_jsonish_value(item_object.get("arguments")),
                            extensions,
                        };
                        append_openai_responses_tool_use(
                            &mut messages,
                            tool_use,
                            &mut pending_reasoning,
                        );
                    }
                    "custom_tool_call" => {
                        let name = item_object
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                            .unwrap_or("custom_tool")
                            .to_string();
                        let id = item_object
                            .get("call_id")
                            .or_else(|| item_object.get("id"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                            .map(ToOwned::to_owned)
                            .unwrap_or_else(|| {
                                let generated =
                                    format!("call_auto_{next_generated_tool_call_index}");
                                next_generated_tool_call_index += 1;
                                generated
                            });
                        let mut extensions = openai_responses_extensions(
                            item_object,
                            &[
                                "type",
                                "call_id",
                                "id",
                                "name",
                                "input",
                                "arguments",
                                "status",
                            ],
                        );
                        remember_openai_responses_tool_call_item_id(&mut extensions, item_object);
                        mark_openai_custom_tool_call(&mut extensions);
                        let tool_use = CanonicalContentBlock::ToolUse {
                            id,
                            name,
                            input: parse_jsonish_value(
                                item_object
                                    .get("input")
                                    .or_else(|| item_object.get("arguments")),
                            ),
                            extensions,
                        };
                        append_openai_responses_tool_use(
                            &mut messages,
                            tool_use,
                            &mut pending_reasoning,
                        );
                    }
                    "function_call_output" => {
                        let id = item_object
                            .get("call_id")
                            .or_else(|| item_object.get("tool_call_id"))
                            .or_else(|| item_object.get("id"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                            .map(ToOwned::to_owned)
                            .unwrap_or_else(|| {
                                let generated =
                                    format!("call_auto_{next_generated_tool_call_index}");
                                next_generated_tool_call_index += 1;
                                generated
                            });
                        let raw_output = item_object.get("output");
                        let output = Some(raw_output.cloned().unwrap_or_else(|| json!({})));
                        let mut extensions = openai_responses_extensions(
                            item_object,
                            &[
                                "type",
                                "call_id",
                                "tool_call_id",
                                "id",
                                "output",
                                "is_error",
                            ],
                        );
                        extensions.insert(
                            AETHER_EXTENSION_NAMESPACE.to_string(),
                            json!({ "source": OPENAI_RESPONSES_TOOL_RESULT_SOURCE_MARKER }),
                        );
                        messages.push(CanonicalMessage {
                            role: CanonicalRole::Tool,
                            content: vec![CanonicalContentBlock::ToolResult {
                                tool_use_id: id,
                                name: None,
                                content_text: raw_output.map(openai_responses_tool_output_text),
                                output,
                                is_error: item_object
                                    .get("is_error")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                                extensions,
                            }],
                            extensions: BTreeMap::new(),
                        });
                        pending_reasoning = None;
                    }
                    "custom_tool_call_output"
                    | "local_shell_call_output"
                    | "shell_call_output"
                    | "apply_patch_call_output"
                    | "computer_call_output" => {
                        messages.push(CanonicalMessage {
                            role: CanonicalRole::Tool,
                            content: vec![openai_responses_hosted_tool_result_to_block(
                                item_object,
                                item_type.as_str(),
                                next_generated_tool_call_index,
                            )],
                            extensions: BTreeMap::new(),
                        });
                        pending_reasoning = None;
                    }
                    _ => {
                        messages.push(openai_responses_opaque_input_item_message(item, item_type));
                        pending_reasoning = None;
                    }
                }
            }
            Some(messages)
        }
        Value::Object(_) => {
            openai_responses_input_to_canonical_messages(Some(&Value::Array(vec![input.clone()])))
        }
        _ => None,
    }
}

pub(crate) fn openai_responses_opaque_input_item_message(
    item: &Value,
    raw_type: String,
) -> CanonicalMessage {
    CanonicalMessage {
        role: CanonicalRole::Unknown,
        content: vec![CanonicalContentBlock::Unknown {
            raw_type,
            payload: item.clone(),
            extensions: openai_responses_raw_extensions(BTreeMap::new()),
        }],
        extensions: BTreeMap::new(),
    }
}

pub(crate) fn append_openai_responses_tool_use(
    messages: &mut Vec<CanonicalMessage>,
    mut tool_use: CanonicalContentBlock,
    pending_reasoning: &mut Option<CanonicalContentBlock>,
) {
    let mut reasoning = pending_reasoning.take();
    if let Some(CanonicalContentBlock::Thinking {
        text,
        encrypted_content: Some(carrier),
        ..
    }) = reasoning.as_ref()
    {
        if text.trim().is_empty() {
            if let Some((signature, GeminiToolSignatureCarrierDirection::Next)) =
                decode_gemini_tool_signature_carrier(carrier)
            {
                if let CanonicalContentBlock::ToolUse { extensions, .. } = &mut tool_use {
                    canonical_extension_object_mut(extensions, "gemini")
                        .insert("thoughtSignature".to_string(), Value::String(signature));
                    reasoning = None;
                }
            }
        }
    }
    if let Some(last_message) = messages.last_mut() {
        if last_message.role == CanonicalRole::Assistant
            && (!is_openai_responses_input_message(&last_message.extensions)
                || canonical_assistant_message_has_visible_content(last_message))
        {
            if let Some(reasoning) = reasoning {
                prepend_openai_responses_reasoning_block(last_message, reasoning);
            }
            last_message.content.push(tool_use);
            return;
        }
    }

    let mut content = Vec::new();
    if let Some(reasoning) = reasoning {
        content.push(reasoning);
    }
    content.push(tool_use);
    messages.push(CanonicalMessage {
        role: CanonicalRole::Assistant,
        content,
        extensions: BTreeMap::new(),
    });
}

pub(crate) fn attach_gemini_signature_to_previous_tool_use(
    messages: &mut [CanonicalMessage],
    signature: String,
) -> bool {
    let Some(message) = messages.last_mut() else {
        return false;
    };
    if message.role != CanonicalRole::Assistant {
        return false;
    }
    let Some(CanonicalContentBlock::ToolUse { extensions, .. }) = message.content.last_mut() else {
        return false;
    };
    canonical_extension_object_mut(extensions, "gemini")
        .insert("thoughtSignature".to_string(), Value::String(signature));
    true
}

pub(crate) fn canonical_assistant_message_has_visible_content(message: &CanonicalMessage) -> bool {
    message.content.iter().any(|block| match block {
        CanonicalContentBlock::Text { text, .. } | CanonicalContentBlock::Thinking { text, .. } => {
            !text.trim().is_empty()
        }
        CanonicalContentBlock::Unknown { payload, .. } => !payload.is_null(),
        CanonicalContentBlock::Image { .. }
        | CanonicalContentBlock::File { .. }
        | CanonicalContentBlock::Audio { .. }
        | CanonicalContentBlock::ToolUse { .. }
        | CanonicalContentBlock::ToolResult { .. } => true,
    })
}

pub(crate) fn prepend_openai_responses_reasoning_block(
    message: &mut CanonicalMessage,
    reasoning: CanonicalContentBlock,
) {
    if message
        .content
        .iter()
        .any(|block| matches!(block, CanonicalContentBlock::Thinking { .. }))
    {
        return;
    }
    message.content.insert(0, reasoning);
}

pub(crate) fn openai_responses_reasoning_block_from_item(
    item_object: &Map<String, Value>,
) -> Option<CanonicalContentBlock> {
    let text = openai_responses_reasoning_text(item_object);
    let encrypted_content = item_object
        .get("encrypted_content")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    if text.is_empty() && encrypted_content.is_none() {
        return None;
    }
    let mut extensions = BTreeMap::new();
    extensions.extend(openai_responses_extensions(
        item_object,
        &[
            "type",
            "id",
            "status",
            "summary",
            "content",
            "encrypted_content",
        ],
    ));
    canonical_extension_object_mut(&mut extensions, OPENAI_RESPONSES_EXTENSION_NAMESPACE).insert(
        "item_type".to_string(),
        Value::String("reasoning".to_string()),
    );
    canonical_extension_object_mut(&mut extensions, "openai")
        .insert("omit_reasoning_parts".to_string(), Value::Bool(true));
    let extensions = openai_thinking_extensions(extensions);
    Some(CanonicalContentBlock::Thinking {
        text,
        signature: None,
        encrypted_content,
        extensions,
    })
}

pub(crate) fn openai_responses_reasoning_text(item_object: &Map<String, Value>) -> String {
    let mut parts = openai_responses_reasoning_text_parts(item_object.get("content"));
    if parts.is_empty() {
        parts = openai_responses_reasoning_text_parts(item_object.get("summary"));
    }
    parts.join("\n")
}

pub(crate) fn openai_responses_reasoning_text_parts(raw: Option<&Value>) -> Vec<String> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    match raw {
        Value::Array(items) => items
            .iter()
            .filter_map(openai_responses_reasoning_text_part)
            .collect(),
        other => openai_responses_reasoning_text_part(other)
            .into_iter()
            .collect(),
    }
}

pub(crate) fn openai_responses_reasoning_text_part(raw: &Value) -> Option<String> {
    if let Some(text) = raw.as_str() {
        return (!text.is_empty()).then(|| text.to_string());
    }
    let raw_object = raw.as_object()?;
    let text = raw_object.get("text").and_then(Value::as_str)?;
    (!text.is_empty()).then(|| text.to_string())
}

pub(crate) fn openai_responses_content_to_blocks(
    content: Option<&Value>,
) -> Option<Vec<CanonicalContentBlock>> {
    let Some(content) = content else {
        return Some(Vec::new());
    };
    match content {
        Value::Null => Some(Vec::new()),
        Value::String(text) => Some(vec![CanonicalContentBlock::Text {
            text: text.clone(),
            extensions: BTreeMap::new(),
        }]),
        Value::Array(parts) => parts
            .iter()
            .map(openai_responses_part_to_canonical_block)
            .collect(),
        _ => None,
    }
}

pub(crate) fn openai_responses_output_to_canonical(
    output: Option<&Value>,
) -> Option<(Vec<CanonicalContentBlock>, BTreeMap<String, Value>)> {
    let Some(output) = output else {
        return Some((Vec::new(), BTreeMap::new()));
    };
    let output_items = output.as_array()?;
    let mut blocks = Vec::new();
    let mut message_item_provenance = Vec::new();
    for (index, item) in output_items.iter().enumerate() {
        let Some(item_object) = item.as_object() else {
            blocks.push(CanonicalContentBlock::Unknown {
                raw_type: String::new(),
                payload: item.clone(),
                extensions: openai_responses_raw_extensions(BTreeMap::new()),
            });
            continue;
        };
        let item_type = item_object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        match item_type.as_str() {
            "message" => {
                let message_extensions = openai_responses_extensions(
                    item_object,
                    &["type", "id", "status", "role", "content"],
                )
                .remove(OPENAI_RESPONSES_EXTENSION_NAMESPACE)
                .and_then(|value| value.as_object().cloned())
                .unwrap_or_default();
                if !message_extensions.is_empty() {
                    message_item_provenance.push(json!({
                        "output_index": index,
                        "fields": message_extensions,
                    }));
                }
                blocks.extend(openai_responses_content_to_blocks(
                    item_object.get("content"),
                )?);
            }
            "reasoning" => {
                let mut emitted = false;
                let encrypted_content = item_object
                    .get("encrypted_content")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned);
                let mut texts = openai_responses_reasoning_text_parts(item_object.get("content"));
                if texts.is_empty() {
                    texts = openai_responses_reasoning_text_parts(item_object.get("summary"));
                }
                for text in texts {
                    if text.trim().is_empty() {
                        continue;
                    }
                    let mut extensions = openai_responses_extensions(
                        item_object,
                        &[
                            "type",
                            "id",
                            "status",
                            "summary",
                            "content",
                            "encrypted_content",
                        ],
                    );
                    canonical_extension_object_mut(&mut extensions, "openai")
                        .insert("omit_reasoning_parts".to_string(), Value::Bool(true));
                    let extensions = openai_thinking_extensions(extensions);
                    blocks.push(CanonicalContentBlock::Thinking {
                        text,
                        signature: None,
                        encrypted_content: encrypted_content.clone(),
                        extensions,
                    });
                    emitted = true;
                }
                if !emitted && encrypted_content.is_some() {
                    let mut extensions = openai_responses_extensions(
                        item_object,
                        &[
                            "type",
                            "id",
                            "status",
                            "summary",
                            "content",
                            "encrypted_content",
                        ],
                    );
                    canonical_extension_object_mut(&mut extensions, "openai")
                        .insert("omit_reasoning_parts".to_string(), Value::Bool(true));
                    let extensions = openai_thinking_extensions(extensions);
                    blocks.push(CanonicalContentBlock::Thinking {
                        text: String::new(),
                        signature: None,
                        encrypted_content,
                        extensions,
                    });
                    emitted = true;
                }
                if !emitted {
                    blocks.push(CanonicalContentBlock::Unknown {
                        raw_type: item_type,
                        payload: item.clone(),
                        extensions: openai_responses_raw_extensions(BTreeMap::new()),
                    });
                }
            }
            "function_call" => {
                let name = item_object
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())?;
                let id = item_object
                    .get("call_id")
                    .or_else(|| item_object.get("id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("call_auto_{index}"));
                let mut extensions = openai_responses_extensions(
                    item_object,
                    &["type", "id", "call_id", "name", "arguments"],
                );
                remember_openai_responses_tool_call_item_id(&mut extensions, item_object);
                blocks.push(CanonicalContentBlock::ToolUse {
                    id,
                    name: name.to_string(),
                    input: parse_jsonish_value(item_object.get("arguments")),
                    extensions,
                });
            }
            "custom_tool_call" => {
                let name = item_object
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .unwrap_or("custom_tool");
                let id = item_object
                    .get("call_id")
                    .or_else(|| item_object.get("id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("call_auto_{index}"));
                let mut extensions = openai_responses_extensions(
                    item_object,
                    &[
                        "type",
                        "id",
                        "call_id",
                        "name",
                        "input",
                        "arguments",
                        "status",
                    ],
                );
                remember_openai_responses_tool_call_item_id(&mut extensions, item_object);
                mark_openai_custom_tool_call(&mut extensions);
                blocks.push(CanonicalContentBlock::ToolUse {
                    id,
                    name: name.to_string(),
                    input: parse_jsonish_value(
                        item_object
                            .get("input")
                            .or_else(|| item_object.get("arguments")),
                    ),
                    extensions,
                });
            }
            "web_search_call" => {
                let id = item_object
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("call_auto_{index}"));
                let query = item_object
                    .get("action")
                    .and_then(Value::as_object)
                    .and_then(|action| action.get("query"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                blocks.push(CanonicalContentBlock::ToolUse {
                    id,
                    name: "web_search".to_string(),
                    input: json!({ "query": query }),
                    extensions: openai_responses_extensions(
                        item_object,
                        &["type", "id", "status", "action"],
                    ),
                });
            }
            "local_shell_call" | "shell_call" | "apply_patch_call" | "computer_call" => {
                blocks.push(openai_responses_hosted_tool_call_to_block(
                    item_object,
                    item_type.as_str(),
                    index,
                )?);
            }
            "function_call_output" => {
                let id = item_object
                    .get("call_id")
                    .or_else(|| item_object.get("tool_call_id"))
                    .or_else(|| item_object.get("id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("call_auto_{index}"));
                let raw_output = item_object.get("output");
                let output = Some(raw_output.cloned().unwrap_or_else(|| json!({})));
                let mut extensions = openai_responses_extensions(
                    item_object,
                    &[
                        "type",
                        "id",
                        "call_id",
                        "tool_call_id",
                        "output",
                        "is_error",
                    ],
                );
                extensions.insert(
                    AETHER_EXTENSION_NAMESPACE.to_string(),
                    json!({ "source": OPENAI_RESPONSES_TOOL_RESULT_SOURCE_MARKER }),
                );
                blocks.push(CanonicalContentBlock::ToolResult {
                    tool_use_id: id,
                    name: None,
                    output,
                    content_text: raw_output.map(openai_responses_tool_output_text),
                    is_error: item_object
                        .get("is_error")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    extensions,
                });
            }
            "custom_tool_call_output"
            | "local_shell_call_output"
            | "shell_call_output"
            | "apply_patch_call_output"
            | "computer_call_output" => {
                blocks.push(openai_responses_hosted_tool_result_to_block(
                    item_object,
                    item_type.as_str(),
                    index,
                ));
            }
            "image_generation_call" => {
                blocks.push(openai_responses_image_generation_call_to_block(
                    item_object,
                )?);
            }
            "output_text" | "text" | "output_image" | "image_url" | "file" | "input_file"
            | "input_audio" | "output_audio" => {
                blocks.push(openai_responses_part_to_canonical_block(item)?)
            }
            _ => blocks.push(CanonicalContentBlock::Unknown {
                raw_type: item_type,
                payload: item.clone(),
                extensions: openai_responses_raw_extensions(BTreeMap::new()),
            }),
        }
    }
    let mut extensions = BTreeMap::new();
    if !message_item_provenance.is_empty() {
        extensions.insert(
            OPENAI_RESPONSES_EXTENSION_NAMESPACE.to_string(),
            json!({ "message_items": message_item_provenance }),
        );
    }
    Some((blocks, extensions))
}

pub(crate) fn openai_responses_hosted_tool_call_to_block(
    item_object: &Map<String, Value>,
    item_type: &str,
    index: usize,
) -> Option<CanonicalContentBlock> {
    let name = openai_responses_hosted_tool_name(item_type)?;
    let id = item_object
        .get("call_id")
        .or_else(|| item_object.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("call_auto_{index}"));
    let input = openai_responses_hosted_tool_input(item_object, item_type);
    let mut extensions = openai_responses_extensions(
        item_object,
        &[
            "type",
            "id",
            "call_id",
            "status",
            "action",
            "actions",
            "environment",
            "created_by",
            "max_output_length",
            "operation",
            "pending_safety_checks",
        ],
    );
    canonical_extension_object_mut(&mut extensions, OPENAI_RESPONSES_EXTENSION_NAMESPACE).insert(
        "item_type".to_string(),
        Value::String(item_type.to_string()),
    );
    Some(CanonicalContentBlock::ToolUse {
        id,
        name: name.to_string(),
        input,
        extensions,
    })
}

pub(crate) fn openai_responses_hosted_tool_result_to_block(
    item_object: &Map<String, Value>,
    item_type: &str,
    index: usize,
) -> CanonicalContentBlock {
    let id = item_object
        .get("call_id")
        .or_else(|| item_object.get("tool_call_id"))
        .or_else(|| item_object.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("call_auto_{index}"));
    let raw_output = item_object
        .get("output")
        .or_else(|| item_object.get("content"));
    let mut extensions = openai_responses_extensions(
        item_object,
        &[
            "type",
            "id",
            "call_id",
            "tool_call_id",
            "output",
            "content",
            "is_error",
        ],
    );
    extensions.insert(
        AETHER_EXTENSION_NAMESPACE.to_string(),
        json!({ "source": OPENAI_RESPONSES_TOOL_RESULT_SOURCE_MARKER }),
    );
    canonical_extension_object_mut(&mut extensions, OPENAI_RESPONSES_EXTENSION_NAMESPACE).insert(
        "item_type".to_string(),
        Value::String(item_type.to_string()),
    );
    CanonicalContentBlock::ToolResult {
        tool_use_id: id,
        name: openai_responses_hosted_tool_result_name(item_type).map(ToOwned::to_owned),
        output: raw_output.map(|_| parse_jsonish_value(raw_output)),
        content_text: raw_output.map(openai_responses_tool_output_text),
        is_error: item_object
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        extensions,
    }
}

pub(crate) fn openai_responses_hosted_tool_name(item_type: &str) -> Option<&'static str> {
    match item_type {
        "local_shell_call" => Some("local_shell"),
        "shell_call" => Some("shell"),
        "apply_patch_call" => Some("apply_patch"),
        "computer_call" => Some("computer"),
        _ => None,
    }
}

pub(crate) fn openai_responses_hosted_tool_result_name(item_type: &str) -> Option<&'static str> {
    match item_type {
        "local_shell_call_output" => Some("local_shell"),
        "shell_call_output" => Some("shell"),
        "apply_patch_call_output" => Some("apply_patch"),
        "computer_call_output" => Some("computer"),
        _ => None,
    }
}

pub(crate) fn openai_responses_hosted_tool_input(
    item_object: &Map<String, Value>,
    item_type: &str,
) -> Value {
    let fields = match item_type {
        "local_shell_call" | "shell_call" => &[
            "action",
            "environment",
            "status",
            "created_by",
            "max_output_length",
        ][..],
        "apply_patch_call" => &["operation", "status"][..],
        "computer_call" => &["action", "actions", "pending_safety_checks", "status"][..],
        _ => &[][..],
    };
    let mut input = Map::new();
    for field in fields {
        if let Some(value) = item_object.get(*field) {
            input.insert((*field).to_string(), value.clone());
        }
    }
    Value::Object(input)
}

pub(crate) fn openai_responses_image_generation_call_to_block(
    item_object: &Map<String, Value>,
) -> Option<CanonicalContentBlock> {
    let result = item_object
        .get("result")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let url = item_object
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let raw_image = result.or(url)?;
    let fallback_media_type = item_object
        .get("mime_type")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| {
            item_object
                .get("output_format")
                .and_then(Value::as_str)
                .map(openai_responses_output_format_to_mime_type)
        });
    let (media_type, data, url) = if raw_image.starts_with("data:image/") {
        split_data_url(Some(raw_image.to_string()), fallback_media_type)
    } else if raw_image.starts_with("http://") || raw_image.starts_with("https://") {
        (fallback_media_type, None, Some(raw_image.to_string()))
    } else if result.is_some() {
        (
            fallback_media_type.or_else(|| Some("image/png".to_string())),
            Some(raw_image.to_string()),
            None,
        )
    } else {
        (fallback_media_type, None, Some(raw_image.to_string()))
    };
    let mut extensions = openai_responses_extensions(
        item_object,
        &[
            "type",
            "id",
            "status",
            "action",
            "result",
            "url",
            "output_format",
            "mime_type",
        ],
    );
    canonical_extension_object_mut(&mut extensions, OPENAI_RESPONSES_EXTENSION_NAMESPACE).insert(
        "item_type".to_string(),
        Value::String("image_generation_call".to_string()),
    );
    Some(CanonicalContentBlock::Image {
        data,
        url,
        media_type,
        detail: None,
        extensions,
    })
}

pub(crate) fn openai_responses_output_format_to_mime_type(output_format: &str) -> String {
    match output_format.trim().to_ascii_lowercase().as_str() {
        "jpeg" | "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "image/png",
    }
    .to_string()
}

pub(crate) fn openai_responses_part_to_canonical_block(
    part: &Value,
) -> Option<CanonicalContentBlock> {
    let part_object = part.as_object()?;
    let raw_type = part_object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match raw_type.as_str() {
        "input_text" | "output_text" | "text" => Some(CanonicalContentBlock::Text {
            text: part_object
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            extensions: {
                let mut extensions = openai_responses_extensions(part_object, &["type", "text"]);
                mark_openai_responses_content_block(&mut extensions);
                extensions
            },
        }),
        "reasoning" | "thinking" => Some(CanonicalContentBlock::Thinking {
            text: part_object
                .get("text")
                .or_else(|| part_object.get("summary"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            signature: part_object
                .get("signature")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            encrypted_content: part_object
                .get("encrypted_content")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            extensions: {
                let mut extensions = openai_responses_extensions(
                    part_object,
                    &["type", "text", "summary", "signature", "encrypted_content"],
                );
                canonical_extension_object_mut(&mut extensions, "openai")
                    .insert("omit_reasoning_parts".to_string(), Value::Bool(true));
                openai_thinking_extensions(extensions)
            },
        }),
        "input_image" | "output_image" | "image_url" => {
            let image_object = part_object.get("image_url").and_then(Value::as_object);
            let url = part_object
                .get("image_url")
                .and_then(Value::as_str)
                .or_else(|| {
                    image_object
                        .and_then(|image| image.get("url"))
                        .and_then(Value::as_str)
                })
                .or_else(|| part_object.get("url").and_then(Value::as_str))
                .map(ToOwned::to_owned);
            let detail = part_object
                .get("detail")
                .and_then(Value::as_str)
                .or_else(|| {
                    image_object
                        .and_then(|image| image.get("detail"))
                        .and_then(Value::as_str)
                })
                .map(ToOwned::to_owned);
            let (media_type, data, url) = split_data_url(url, None);
            Some(CanonicalContentBlock::Image {
                data,
                url,
                media_type,
                detail,
                extensions: openai_responses_extensions(
                    part_object,
                    &["type", "image_url", "url", "detail"],
                ),
            })
        }
        "input_file" | "file" => {
            let file_object = part_object
                .get("file")
                .and_then(Value::as_object)
                .unwrap_or(part_object);
            let file_data = file_object
                .get("file_data")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let (media_type, data, file_url) = split_data_url(
                file_data.or_else(|| {
                    file_object
                        .get("file_url")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                }),
                file_object
                    .get("mime_type")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
            );
            Some(CanonicalContentBlock::File {
                data,
                file_id: file_object
                    .get("file_id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                file_url,
                media_type,
                filename: file_object
                    .get("filename")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                extensions: openai_responses_extensions(
                    part_object,
                    &[
                        "type",
                        "file_data",
                        "file_url",
                        "mime_type",
                        "file_id",
                        "filename",
                    ],
                ),
            })
        }
        "input_audio" | "audio" => {
            let audio_object = part_object
                .get("input_audio")
                .and_then(Value::as_object)
                .unwrap_or(part_object);
            let format = audio_object
                .get("format")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            Some(CanonicalContentBlock::Audio {
                data: audio_object
                    .get("data")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                media_type: audio_object
                    .get("media_type")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .or_else(|| format.as_ref().map(|value| format!("audio/{value}"))),
                format,
                extensions: openai_responses_extensions(part_object, &["type", "input_audio"]),
            })
        }
        "output_audio" => {
            let mut extensions = openai_responses_extensions(part_object, &["type", "data"]);
            canonical_extension_object_mut(&mut extensions, OPENAI_RESPONSES_EXTENSION_NAMESPACE)
                .insert(
                    "item_type".to_string(),
                    Value::String("output_audio".to_string()),
                );
            mark_openai_output_audio(&mut extensions);
            Some(CanonicalContentBlock::Audio {
                data: part_object
                    .get("data")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                media_type: None,
                format: None,
                extensions,
            })
        }
        "refusal" => Some(CanonicalContentBlock::Unknown {
            raw_type,
            payload: part.clone(),
            extensions: openai_responses_raw_content_extensions(BTreeMap::new()),
        }),
        _ => Some(CanonicalContentBlock::Unknown {
            raw_type,
            payload: part.clone(),
            extensions: openai_responses_raw_content_extensions(BTreeMap::new()),
        }),
    }
}

pub(crate) fn openai_content_to_blocks(
    content: Option<&Value>,
) -> Option<Vec<CanonicalContentBlock>> {
    let Some(content) = content else {
        return Some(Vec::new());
    };
    match content {
        Value::Null => Some(Vec::new()),
        Value::String(text) => Some(vec![CanonicalContentBlock::Text {
            text: text.clone(),
            extensions: BTreeMap::new(),
        }]),
        Value::Array(parts) => parts.iter().map(openai_part_to_canonical_block).collect(),
        _ => None,
    }
}

pub(crate) fn openai_part_to_canonical_block(part: &Value) -> Option<CanonicalContentBlock> {
    let part_object = part.as_object()?;
    let raw_type = part_object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match raw_type.as_str() {
        "text" | "input_text" | "output_text" => Some(CanonicalContentBlock::Text {
            text: part_object
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            extensions: openai_extensions(part_object, &["type", "text"]),
        }),
        "image_url" | "input_image" | "output_image" => {
            let image_object = part_object.get("image_url").and_then(Value::as_object);
            let url = part_object
                .get("image_url")
                .and_then(Value::as_str)
                .or_else(|| {
                    image_object
                        .and_then(|image| image.get("url"))
                        .and_then(Value::as_str)
                })
                .or_else(|| part_object.get("url").and_then(Value::as_str))
                .map(ToOwned::to_owned);
            let detail = part_object
                .get("detail")
                .and_then(Value::as_str)
                .or_else(|| {
                    image_object
                        .and_then(|image| image.get("detail"))
                        .and_then(Value::as_str)
                })
                .map(ToOwned::to_owned);
            let (media_type, data, url) = split_data_url(url, None);
            Some(CanonicalContentBlock::Image {
                data,
                url,
                media_type,
                detail,
                extensions: openai_extensions(part_object, &["type", "image_url", "url", "detail"]),
            })
        }
        "file" | "input_file" => {
            let file_object = part_object
                .get("file")
                .and_then(Value::as_object)
                .unwrap_or(part_object);
            let file_data = file_object
                .get("file_data")
                .and_then(Value::as_str)
                .map(str::to_string);
            let (media_type, data, file_url) = split_data_url(
                file_data.or_else(|| {
                    file_object
                        .get("file_url")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                }),
                file_object
                    .get("mime_type")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            );
            Some(CanonicalContentBlock::File {
                data,
                file_id: file_object
                    .get("file_id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                file_url,
                media_type,
                filename: file_object
                    .get("filename")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                extensions: openai_extensions(part_object, &["type", "file"]),
            })
        }
        "input_audio" => {
            let audio_object = part_object.get("input_audio").and_then(Value::as_object)?;
            let data = audio_object
                .get("data")
                .and_then(Value::as_str)
                .map(str::to_string);
            let format = audio_object
                .get("format")
                .and_then(Value::as_str)
                .map(str::to_string);
            Some(CanonicalContentBlock::Audio {
                data,
                media_type: format.as_ref().map(|value| format!("audio/{value}")),
                format,
                extensions: openai_extensions(part_object, &["type", "input_audio"]),
            })
        }
        _ => Some(CanonicalContentBlock::Unknown {
            raw_type,
            payload: part.clone(),
            extensions: BTreeMap::new(),
        }),
    }
}
