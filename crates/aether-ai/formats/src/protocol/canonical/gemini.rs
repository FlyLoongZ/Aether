use super::*;

pub(crate) fn gemini_system_to_canonical_instructions(
    system_instruction: Option<&Value>,
) -> Option<Vec<CanonicalInstruction>> {
    let Some(system_instruction) = system_instruction else {
        return Some(Vec::new());
    };
    match system_instruction {
        Value::String(text) => {
            if text.trim().is_empty() {
                Some(Vec::new())
            } else {
                Some(vec![CanonicalInstruction {
                    role: CanonicalRole::System,
                    text: text.clone(),
                    extensions: BTreeMap::new(),
                }])
            }
        }
        Value::Object(object) => {
            let parts = object.get("parts").and_then(Value::as_array)?;
            let mut instructions = Vec::new();
            for part in parts {
                let part = part.as_object()?;
                let text = part.get("text").and_then(Value::as_str).unwrap_or_default();
                if text.trim().is_empty() {
                    continue;
                }
                instructions.push(CanonicalInstruction {
                    role: CanonicalRole::System,
                    text: text.to_string(),
                    extensions: gemini_extensions(part, &["text"]),
                });
            }
            Some(instructions)
        }
        _ => None,
    }
}

pub(crate) fn gemini_contents_to_canonical_messages(
    contents: Option<&Value>,
) -> Option<Vec<CanonicalMessage>> {
    let Some(contents) = contents else {
        return Some(Vec::new());
    };
    let contents = contents.as_array()?;
    let mut messages = Vec::new();
    let mut reserved_tool_call_ids = contents
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|content| content.get("parts"))
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(|part| {
            part.get("functionCall")
                .or_else(|| part.get("function_call"))
                .or_else(|| part.get("functionResponse"))
                .or_else(|| part.get("function_response"))
                .and_then(Value::as_object)
                .and_then(gemini_explicit_function_id)
                .map(ToOwned::to_owned)
        })
        .collect::<BTreeSet<_>>();
    let mut pending_tool_calls = VecDeque::<(String, String)>::new();
    let mut next_generated_tool_call_index = 0usize;
    for content in contents {
        let content_object = content.as_object()?;
        let role = match content_object
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("user")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "model" => CanonicalRole::Assistant,
            "system" => CanonicalRole::System,
            "tool" | "function" => CanonicalRole::Tool,
            _ => CanonicalRole::User,
        };
        let parts = content_object.get("parts").and_then(Value::as_array)?;
        let mut blocks = Vec::new();
        for (index, part) in parts.iter().enumerate() {
            let mut block = gemini_part_to_canonical_block(part, index)?;
            match &mut block {
                CanonicalContentBlock::ToolUse { id, name, .. } => {
                    let has_explicit_id = part
                        .as_object()
                        .and_then(|part| {
                            part.get("functionCall")
                                .or_else(|| part.get("function_call"))
                        })
                        .and_then(Value::as_object)
                        .and_then(gemini_explicit_function_id)
                        .is_some();
                    if !has_explicit_id {
                        loop {
                            let generated = format!("call_auto_{next_generated_tool_call_index}");
                            next_generated_tool_call_index += 1;
                            if reserved_tool_call_ids.insert(generated.clone()) {
                                *id = generated;
                                break;
                            }
                        }
                    }
                    pending_tool_calls.push_back((id.clone(), name.clone()));
                }
                CanonicalContentBlock::ToolResult {
                    tool_use_id, name, ..
                } => {
                    let explicit_response_id = part
                        .as_object()
                        .and_then(|part| {
                            part.get("functionResponse")
                                .or_else(|| part.get("function_response"))
                        })
                        .and_then(Value::as_object)
                        .and_then(gemini_explicit_function_id);
                    let matched_position = explicit_response_id
                        .and_then(|response_id| {
                            pending_tool_calls
                                .iter()
                                .position(|(call_id, _)| call_id == response_id)
                        })
                        .or_else(|| {
                            if explicit_response_id.is_none() {
                                name.as_deref().and_then(|response_name| {
                                    pending_tool_calls
                                        .iter()
                                        .position(|(_, call_name)| call_name == response_name)
                                })
                            } else {
                                None
                            }
                        });
                    let matched_call = matched_position
                        .and_then(|position| pending_tool_calls.remove(position))
                        .or_else(|| {
                            if explicit_response_id.is_none() && name.is_none() {
                                pending_tool_calls.pop_front()
                            } else {
                                None
                            }
                        });
                    if let Some((call_id, call_name)) = matched_call {
                        *tool_use_id = call_id;
                        if name.is_none() {
                            *name = Some(call_name);
                        }
                    }
                }
                _ => {}
            }
            blocks.push(block);
        }
        if blocks.is_empty() {
            continue;
        }
        messages.push(CanonicalMessage {
            role,
            content: blocks,
            extensions: gemini_extensions(content_object, &["role", "parts"]),
        });
    }
    Some(messages)
}

pub(crate) fn gemini_part_to_canonical_block(
    part: &Value,
    index: usize,
) -> Option<CanonicalContentBlock> {
    let part_object = part.as_object()?;
    if let Some(text) = part_object.get("text").and_then(Value::as_str) {
        let thought_signature = part_object
            .get("thoughtSignature")
            .or_else(|| part_object.get("thought_signature"))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        let is_thinking = part_object
            .get("thought")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || (text.trim().is_empty() && thought_signature.is_some());
        if is_thinking {
            return Some(CanonicalContentBlock::Thinking {
                text: text.to_string(),
                signature: thought_signature,
                encrypted_content: None,
                extensions: gemini_extensions(
                    part_object,
                    &["text", "thought", "thoughtSignature", "thought_signature"],
                ),
            });
        }
        return Some(CanonicalContentBlock::Text {
            text: text.to_string(),
            extensions: gemini_extensions(part_object, &["text"]),
        });
    }
    if let Some(inline_data) = part_object
        .get("inlineData")
        .or_else(|| part_object.get("inline_data"))
        .and_then(Value::as_object)
    {
        return gemini_inline_data_to_canonical_block(inline_data, part_object);
    }
    if let Some(file_data) = part_object
        .get("fileData")
        .or_else(|| part_object.get("file_data"))
        .and_then(Value::as_object)
    {
        return gemini_file_data_to_canonical_block(file_data, part_object);
    }
    if let Some(function_call) = part_object
        .get("functionCall")
        .or_else(|| part_object.get("function_call"))
        .and_then(Value::as_object)
    {
        let name = function_call
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())?;
        let id = gemini_explicit_function_id(function_call)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("call_auto_{index}"));
        return Some(CanonicalContentBlock::ToolUse {
            id,
            name: name.to_string(),
            input: function_call
                .get("args")
                .cloned()
                .unwrap_or_else(|| json!({})),
            extensions: gemini_extensions(part_object, &["functionCall", "function_call"]),
        });
    }
    if let Some(function_response) = part_object
        .get("functionResponse")
        .or_else(|| part_object.get("function_response"))
        .and_then(Value::as_object)
    {
        let name = function_response
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        let tool_use_id = gemini_explicit_function_id(function_response)
            .map(ToOwned::to_owned)
            .or_else(|| name.clone())
            .unwrap_or_else(|| format!("toolu_response_{index}"));
        let response = function_response
            .get("response")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let output = match response {
            Value::Object(mut object) => object
                .remove("result")
                .unwrap_or_else(|| Value::Object(object)),
            other => other,
        };
        return Some(CanonicalContentBlock::ToolResult {
            tool_use_id,
            name,
            output: Some(output.clone()),
            content_text: Some(openai_responses_tool_output_text(&output)),
            is_error: false,
            extensions: gemini_extensions(part_object, &["functionResponse", "function_response"]),
        });
    }
    Some(CanonicalContentBlock::Unknown {
        raw_type: gemini_raw_part_type(part_object),
        payload: part.clone(),
        extensions: BTreeMap::from([("gemini".to_string(), part.clone())]),
    })
}

pub(crate) fn gemini_explicit_function_id(function: &Map<String, Value>) -> Option<&str> {
    ["id", "call_id", "callId"].iter().find_map(|field| {
        function
            .get(*field)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    })
}

pub(crate) fn gemini_inline_data_to_canonical_block(
    inline_data: &Map<String, Value>,
    part_object: &Map<String, Value>,
) -> Option<CanonicalContentBlock> {
    let media_type = inline_data
        .get("mimeType")
        .or_else(|| inline_data.get("mime_type"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?
        .to_string();
    let data = inline_data
        .get("data")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?
        .to_string();
    if media_type.starts_with("image/") {
        return Some(CanonicalContentBlock::Image {
            data: Some(data),
            url: None,
            media_type: Some(media_type),
            detail: None,
            extensions: gemini_extensions(part_object, &["inlineData", "inline_data"]),
        });
    }
    if let Some(format) = media_type.strip_prefix("audio/") {
        return Some(CanonicalContentBlock::Audio {
            data: Some(data),
            media_type: Some(media_type.clone()),
            format: Some(format.to_string()),
            extensions: gemini_extensions(part_object, &["inlineData", "inline_data"]),
        });
    }
    Some(CanonicalContentBlock::File {
        data: Some(data),
        file_id: None,
        file_url: None,
        media_type: Some(media_type),
        filename: None,
        extensions: gemini_extensions(part_object, &["inlineData", "inline_data"]),
    })
}

pub(crate) fn gemini_file_data_to_canonical_block(
    file_data: &Map<String, Value>,
    part_object: &Map<String, Value>,
) -> Option<CanonicalContentBlock> {
    let file_uri = file_data
        .get("fileUri")
        .or_else(|| file_data.get("file_uri"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?
        .to_string();
    let media_type = file_data
        .get("mimeType")
        .or_else(|| file_data.get("mime_type"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    if media_type
        .as_deref()
        .is_some_and(|value| value.starts_with("image/"))
    {
        return Some(CanonicalContentBlock::Image {
            data: None,
            url: Some(file_uri),
            media_type,
            detail: None,
            extensions: gemini_extensions(part_object, &["fileData", "file_data"]),
        });
    }
    Some(CanonicalContentBlock::File {
        data: None,
        file_id: None,
        file_url: Some(file_uri),
        media_type,
        filename: None,
        extensions: gemini_extensions(part_object, &["fileData", "file_data"]),
    })
}

pub(crate) fn gemini_raw_part_type(part: &Map<String, Value>) -> String {
    for key in [
        "executableCode",
        "executable_code",
        "codeExecutionResult",
        "code_execution_result",
        "videoMetadata",
        "video_metadata",
    ] {
        if part.contains_key(key) {
            return key.to_string();
        }
    }
    "unknown".to_string()
}

