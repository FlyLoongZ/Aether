use super::*;

pub(crate) fn canonical_blocks_to_openai_chat_message(content: &[CanonicalContentBlock]) -> Value {
    let mut message = Map::new();
    message.insert("role".to_string(), Value::String("assistant".to_string()));
    let mut visible_blocks = Vec::new();
    let mut reasoning_text = Vec::new();
    let mut reasoning_parts = Vec::new();
    let mut tool_calls = Vec::new();
    let mut annotations = Vec::new();
    let mut refusal = Vec::new();
    let mut audio = None;
    let mut text_offset = 0_i64;
    for block in content {
        match block {
            CanonicalContentBlock::Thinking {
                text,
                signature,
                encrypted_content,
                extensions,
            } => {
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
                        reasoning_text.push(text.clone());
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
            CanonicalContentBlock::Audio {
                data, extensions, ..
            } if is_openai_output_audio_block(extensions) => {
                audio = canonical_audio_to_openai_chat_audio(data.as_deref(), extensions);
            }
            CanonicalContentBlock::Text { text, extensions } => {
                if let Some(raw_annotations) = extensions
                    .get(OPENAI_RESPONSES_EXTENSION_NAMESPACE)
                    .or_else(|| extensions.get(OPENAI_RESPONSES_LEGACY_EXTENSION_NAMESPACE))
                    .and_then(|value| value.get("annotations"))
                    .and_then(Value::as_array)
                {
                    annotations.extend(raw_annotations.iter().map(|annotation| {
                        offset_openai_annotation_indices(annotation, text_offset)
                    }));
                }
                text_offset += text.chars().count() as i64;
                if let Some(part) = canonical_content_block_to_openai_part(block) {
                    visible_blocks.push(part);
                }
            }
            CanonicalContentBlock::Unknown {
                raw_type, payload, ..
            } if raw_type == "refusal" => {
                if let Some(text) = payload.get("refusal").and_then(Value::as_str) {
                    if !text.trim().is_empty() {
                        refusal.push(text.to_string());
                    }
                }
            }
            other => {
                if let Some(part) = canonical_content_block_to_openai_part(other) {
                    if let Some(text) = part
                        .as_object()
                        .and_then(|object| object.get("text"))
                        .and_then(Value::as_str)
                    {
                        text_offset += text.chars().count() as i64;
                    }
                    visible_blocks.push(part);
                }
            }
        }
    }
    if !reasoning_text.is_empty() {
        message.insert(
            "reasoning_content".to_string(),
            Value::String(reasoning_text.join("")),
        );
    }
    if !reasoning_parts.is_empty() {
        message.insert("reasoning_parts".to_string(), Value::Array(reasoning_parts));
    }
    if !tool_calls.is_empty() {
        message.insert("tool_calls".to_string(), Value::Array(tool_calls.clone()));
    }
    if !refusal.is_empty() {
        message.insert("refusal".to_string(), Value::String(refusal.join("\n")));
    }
    if let Some(audio) = audio {
        message.insert("audio".to_string(), audio);
    }
    if !annotations.is_empty() {
        message.insert("annotations".to_string(), Value::Array(annotations));
    }
    message.insert(
        "content".to_string(),
        openai_content_value_from_parts(visible_blocks, !tool_calls.is_empty()),
    );
    Value::Object(message)
}

pub(crate) fn canonical_tool_use_to_openai_chat_tool_call(
    id: &str,
    name: &str,
    input: &Value,
    extensions: &BTreeMap<String, Value>,
) -> Value {
    if is_openai_custom_tool_call(extensions) {
        let mut custom = extensions
            .get("openai")
            .and_then(|value| value.get("custom"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        custom.insert("name".to_string(), Value::String(name.to_string()));
        custom.insert(
            "input".to_string(),
            Value::String(openai_custom_tool_input_text(input)),
        );
        return json!({
            "id": id,
            "type": "custom",
            "custom": Value::Object(custom),
        });
    }
    json!({
        "id": id,
        "type": "function",
        "function": {
            "name": name,
            "arguments": canonicalize_tool_arguments(input),
        }
    })
}

pub(crate) fn canonical_tool_use_to_openai_responses_item(
    id: &str,
    name: &str,
    input: &Value,
    extensions: &BTreeMap<String, Value>,
) -> Value {
    if let Some(item_type) = openai_responses_hosted_tool_call_item_type(extensions) {
        let mut item = Map::new();
        item.insert("type".to_string(), Value::String(item_type.to_string()));
        item.insert("id".to_string(), Value::String(id.to_string()));
        item.insert("call_id".to_string(), Value::String(id.to_string()));
        item.insert("status".to_string(), Value::String("completed".to_string()));
        if let Some(input_object) = input.as_object() {
            for field in openai_responses_hosted_tool_input_fields(item_type) {
                if let Some(value) = input_object.get(*field) {
                    item.insert((*field).to_string(), value.clone());
                }
            }
        } else if item_type == "apply_patch_call" {
            item.insert("operation".to_string(), input.clone());
        } else if !name.trim().is_empty() {
            item.insert("name".to_string(), Value::String(name.to_string()));
        }
        let extension_fields = openai_responses_item_extension_object(extensions, &item);
        item.extend(extension_fields);
        return Value::Object(item);
    }
    if is_openai_custom_tool_call(extensions) {
        let item_id = openai_responses_tool_call_item_id(id, extensions);
        let mut item = Map::new();
        item.insert(
            "type".to_string(),
            Value::String("custom_tool_call".to_string()),
        );
        item.insert("id".to_string(), Value::String(item_id));
        item.insert("call_id".to_string(), Value::String(id.to_string()));
        item.insert("status".to_string(), Value::String("completed".to_string()));
        item.insert("name".to_string(), Value::String(name.to_string()));
        item.insert(
            "input".to_string(),
            Value::String(openai_custom_tool_input_text(input)),
        );
        let extension_fields = openai_responses_item_extension_object(extensions, &item);
        item.extend(extension_fields);
        return Value::Object(item);
    }
    let item_id = openai_responses_tool_call_item_id(id, extensions);
    let mut item = Map::new();
    item.insert(
        "type".to_string(),
        Value::String("function_call".to_string()),
    );
    item.insert("id".to_string(), Value::String(item_id));
    item.insert("call_id".to_string(), Value::String(id.to_string()));
    item.insert("name".to_string(), Value::String(name.to_string()));
    item.insert(
        "arguments".to_string(),
        Value::String(canonicalize_tool_arguments(input)),
    );
    let extension_fields = openai_responses_item_extension_object(extensions, &item);
    item.extend(extension_fields);
    Value::Object(item)
}

pub(crate) fn canonical_tool_use_to_openai_responses_input_item(
    id: &str,
    name: &str,
    input: &Value,
    extensions: &BTreeMap<String, Value>,
) -> Value {
    if let Some(item_type) = openai_responses_hosted_tool_call_item_type(extensions) {
        let mut item = Map::new();
        item.insert("type".to_string(), Value::String(item_type.to_string()));
        item.insert("id".to_string(), Value::String(id.to_string()));
        item.insert("call_id".to_string(), Value::String(id.to_string()));
        item.insert("status".to_string(), Value::String("completed".to_string()));
        if let Some(input_object) = input.as_object() {
            for field in openai_responses_hosted_tool_input_fields(item_type) {
                if let Some(value) = input_object.get(*field) {
                    item.insert((*field).to_string(), value.clone());
                }
            }
        } else if item_type == "apply_patch_call" {
            item.insert("operation".to_string(), input.clone());
        } else if !name.trim().is_empty() {
            item.insert("name".to_string(), Value::String(name.to_string()));
        }
        let extension_fields = openai_responses_item_extension_object(extensions, &item);
        item.extend(extension_fields);
        return Value::Object(item);
    }
    if is_openai_custom_tool_call(extensions) {
        let mut item = Map::new();
        item.insert(
            "type".to_string(),
            Value::String("custom_tool_call".to_string()),
        );
        if let Some(item_id) = openai_responses_request_tool_call_item_id(extensions, "ctc") {
            item.insert("id".to_string(), Value::String(item_id));
        }
        item.insert("call_id".to_string(), Value::String(id.to_string()));
        item.insert("status".to_string(), Value::String("completed".to_string()));
        item.insert("name".to_string(), Value::String(name.to_string()));
        item.insert(
            "input".to_string(),
            Value::String(openai_custom_tool_input_text(input)),
        );
        let extension_fields = openai_responses_item_extension_object(extensions, &item);
        item.extend(extension_fields);
        return Value::Object(item);
    }
    let mut item = Map::new();
    item.insert(
        "type".to_string(),
        Value::String("function_call".to_string()),
    );
    if let Some(item_id) = openai_responses_request_tool_call_item_id(extensions, "fc") {
        item.insert("id".to_string(), Value::String(item_id));
    }
    item.insert("call_id".to_string(), Value::String(id.to_string()));
    item.insert("name".to_string(), Value::String(name.to_string()));
    item.insert(
        "arguments".to_string(),
        Value::String(canonicalize_tool_arguments(input)),
    );
    let extension_fields = openai_responses_item_extension_object(extensions, &item);
    item.extend(extension_fields);
    Value::Object(item)
}

pub(crate) fn openai_responses_tool_call_item_id(
    call_id: &str,
    extensions: &BTreeMap<String, Value>,
) -> String {
    if let Some(item_id) = openai_responses_extension(extensions)
        .and_then(|value| value.get("item_id").or_else(|| value.get("id")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return item_id.to_string();
    }
    let trimmed = call_id.trim();
    if trimmed.is_empty() {
        "call_auto".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn openai_responses_request_tool_call_item_id(
    extensions: &BTreeMap<String, Value>,
    prefix: &str,
) -> Option<String> {
    openai_responses_extension(extensions)
        .and_then(|value| value.get("item_id").or_else(|| value.get("id")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| value.starts_with(prefix))
        .map(ToString::to_string)
}

pub(crate) fn openai_responses_hosted_tool_call_item_type(
    extensions: &BTreeMap<String, Value>,
) -> Option<&str> {
    let item_type = openai_responses_extension(extensions)
        .and_then(|value| value.get("item_type"))
        .and_then(Value::as_str)?;
    openai_responses_hosted_tool_name(item_type).map(|_| item_type)
}

pub(crate) fn openai_responses_hosted_tool_input_fields(
    item_type: &str,
) -> &'static [&'static str] {
    match item_type {
        "local_shell_call" | "shell_call" => &[
            "action",
            "environment",
            "status",
            "created_by",
            "max_output_length",
        ],
        "apply_patch_call" => &["operation", "status"],
        "computer_call" => &["action", "actions", "pending_safety_checks", "status"],
        _ => &[],
    }
}

pub(crate) fn openai_custom_tool_input_text(input: &Value) -> String {
    match input {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        value => value.to_string(),
    }
}

pub(crate) fn canonical_audio_to_openai_chat_audio(
    data: Option<&str>,
    extensions: &BTreeMap<String, Value>,
) -> Option<Value> {
    let mut audio = extensions
        .get("openai")
        .and_then(|value| value.get("audio"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(data) = data.filter(|value| !value.is_empty()) {
        audio.insert("data".to_string(), Value::String(data.to_string()));
    }
    if !audio.contains_key("transcript") {
        if let Some(transcript) = openai_responses_extension(extensions)
            .and_then(|value| value.get("transcript"))
            .cloned()
        {
            audio.insert("transcript".to_string(), transcript);
        }
    }
    (!audio.is_empty()).then_some(Value::Object(audio))
}
