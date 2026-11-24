use super::*;

pub(crate) fn canonical_content_block_to_openai_part(
    block: &CanonicalContentBlock,
) -> Option<Value> {
    match block {
        CanonicalContentBlock::Text { text, extensions } => {
            let mut part = Map::new();
            part.insert("type".to_string(), Value::String("text".to_string()));
            part.insert("text".to_string(), Value::String(text.clone()));
            insert_openai_prompt_cache_breakpoint(&mut part, extensions);
            Some(Value::Object(part))
        }
        CanonicalContentBlock::Image {
            data,
            url,
            media_type,
            detail,
            extensions,
        } => {
            let mut image = Map::new();
            image.insert(
                "url".to_string(),
                Value::String(media_data_or_url(media_type, data, url)),
            );
            if let Some(detail) = detail {
                image.insert("detail".to_string(), Value::String(detail.clone()));
            }
            let mut part = Map::new();
            part.insert("type".to_string(), Value::String("image_url".to_string()));
            part.insert("image_url".to_string(), Value::Object(image));
            insert_openai_prompt_cache_breakpoint(&mut part, extensions);
            Some(Value::Object(part))
        }
        CanonicalContentBlock::File {
            data,
            file_id,
            file_url,
            media_type,
            filename,
            extensions,
        } => {
            let mut file = Map::new();
            if let Some(value) = file_id {
                file.insert("file_id".to_string(), Value::String(value.clone()));
            }
            if data.is_some() || file_url.is_some() {
                if data.is_some() {
                    file.insert(
                        "file_data".to_string(),
                        Value::String(media_data_or_url(media_type, data, file_url)),
                    );
                } else if let Some(value) = file_url {
                    file.insert("file_url".to_string(), Value::String(value.clone()));
                }
            }
            if let Some(value) = filename {
                file.insert("filename".to_string(), Value::String(value.clone()));
            }
            let mut part = Map::new();
            part.insert("type".to_string(), Value::String("file".to_string()));
            part.insert("file".to_string(), Value::Object(file));
            insert_openai_prompt_cache_breakpoint(&mut part, extensions);
            Some(Value::Object(part))
        }
        CanonicalContentBlock::Audio {
            data,
            format,
            extensions,
            ..
        } => {
            let mut part = Map::new();
            part.insert("type".to_string(), Value::String("input_audio".to_string()));
            part.insert(
                "input_audio".to_string(),
                json!({
                    "data": data.clone().unwrap_or_default(),
                    "format": format.clone().unwrap_or_else(|| "mp3".to_string()),
                }),
            );
            insert_openai_prompt_cache_breakpoint(&mut part, extensions);
            Some(Value::Object(part))
        }
        CanonicalContentBlock::Thinking { text, .. } => Some(json!({
            "type": "text",
            "text": text,
        })),
        CanonicalContentBlock::ToolUse { .. }
        | CanonicalContentBlock::ToolResult { .. }
        | CanonicalContentBlock::Unknown { .. } => None,
    }
}

pub(crate) fn openai_prompt_cache_breakpoint_from_extensions(
    extensions: &BTreeMap<String, Value>,
) -> Option<Value> {
    [
        "openai",
        OPENAI_RESPONSES_EXTENSION_NAMESPACE,
        OPENAI_RESPONSES_LEGACY_EXTENSION_NAMESPACE,
    ]
    .into_iter()
    .find_map(|namespace| {
        extensions
            .get(namespace)
            .and_then(|value| value.get("prompt_cache_breakpoint"))
            .cloned()
    })
}

pub(crate) fn insert_openai_prompt_cache_breakpoint(
    part: &mut Map<String, Value>,
    extensions: &BTreeMap<String, Value>,
) {
    if let Some(value) = openai_prompt_cache_breakpoint_from_extensions(extensions) {
        part.insert("prompt_cache_breakpoint".to_string(), value);
    }
}

pub(crate) fn canonical_content_block_to_openai_responses_part(
    block: &CanonicalContentBlock,
) -> Option<Value> {
    match block {
        CanonicalContentBlock::Text { text, extensions } => {
            let mut part = json!({
                "type": "output_text",
                "text": text,
                "annotations": [],
            });
            if let Some(annotations) = openai_responses_extension(extensions)
                .and_then(|value| value.get("annotations"))
                .cloned()
            {
                part["annotations"] = annotations;
            }
            Some(part)
        }
        CanonicalContentBlock::Image {
            data,
            url,
            media_type,
            detail,
            ..
        } => {
            let mut part = Map::new();
            part.insert(
                "type".to_string(),
                Value::String("output_image".to_string()),
            );
            part.insert(
                "image_url".to_string(),
                Value::String(media_data_or_url(media_type, data, url)),
            );
            if let Some(detail) = detail {
                part.insert("detail".to_string(), Value::String(detail.clone()));
            }
            Some(Value::Object(part))
        }
        CanonicalContentBlock::File {
            data,
            file_id,
            file_url,
            media_type,
            filename,
            ..
        } => {
            let mut file = Map::new();
            if let Some(value) = file_id {
                file.insert("file_id".to_string(), Value::String(value.clone()));
            }
            if data.is_some() || file_url.is_some() {
                if data.is_some() {
                    file.insert(
                        "file_data".to_string(),
                        Value::String(media_data_or_url(media_type, data, file_url)),
                    );
                } else if let Some(value) = file_url {
                    file.insert("file_url".to_string(), Value::String(value.clone()));
                }
            }
            if let Some(value) = filename {
                file.insert("filename".to_string(), Value::String(value.clone()));
            }
            Some(json!({
                "type": "file",
                "file": Value::Object(file),
            }))
        }
        CanonicalContentBlock::Audio {
            data,
            format,
            extensions,
            ..
        } => {
            if is_openai_output_audio_block(extensions) {
                let mut part = Map::new();
                part.insert(
                    "type".to_string(),
                    Value::String("output_audio".to_string()),
                );
                if let Some(data) = data.as_ref().filter(|value| !value.is_empty()) {
                    part.insert("data".to_string(), Value::String(data.clone()));
                } else if let Some(raw_data) = openai_responses_extension(extensions)
                    .and_then(|value| value.get("data"))
                    .cloned()
                {
                    part.insert("data".to_string(), raw_data);
                }
                if let Some(transcript) = openai_responses_extension(extensions)
                    .and_then(|value| value.get("transcript"))
                    .cloned()
                    .or_else(|| {
                        extensions
                            .get("openai")
                            .and_then(|value| value.get("audio"))
                            .and_then(|value| value.get("transcript"))
                            .cloned()
                    })
                {
                    part.insert("transcript".to_string(), transcript);
                }
                return Some(Value::Object(part));
            }
            Some(json!({
                "type": "input_audio",
                "input_audio": {
                    "data": data.clone().unwrap_or_default(),
                    "format": format.clone().unwrap_or_else(|| "mp3".to_string()),
                }
            }))
        }
        CanonicalContentBlock::Thinking { .. }
        | CanonicalContentBlock::ToolUse { .. }
        | CanonicalContentBlock::ToolResult { .. }
        | CanonicalContentBlock::Unknown { .. } => None,
    }
}

pub(crate) fn flush_openai_responses_message_item(
    output: &mut Vec<Value>,
    message_content: &mut Vec<Value>,
    response_id: &str,
    message_index: &mut usize,
) {
    if message_content.is_empty() {
        return;
    }
    let id = openai_responses_message_item_id(response_id, *message_index);
    output.push(json!({
        "type": "message",
        "id": id,
        "role": "assistant",
        "status": "completed",
        "content": coalesce_openai_responses_text_content(std::mem::take(message_content)),
    }));
    *message_index += 1;
}

pub(crate) fn openai_content_value_from_parts(parts: Vec<Value>, tool_only: bool) -> Value {
    if parts.is_empty() && tool_only {
        return Value::Null;
    }
    if parts.is_empty() {
        return Value::String(String::new());
    }
    if parts.len() == 1 {
        if let Some(text) = parts[0]
            .as_object()
            .and_then(|object| object.get("text"))
            .and_then(Value::as_str)
        {
            return Value::String(text.to_string());
        }
    }
    if parts.iter().all(|part| {
        part.as_object()
            .and_then(|object| object.get("text"))
            .and_then(Value::as_str)
            .is_some()
            && part
                .as_object()
                .and_then(|object| object.get("type"))
                .and_then(Value::as_str)
                .is_none_or(|part_type| part_type == "text")
    }) {
        return Value::String(
            parts
                .iter()
                .filter_map(|part| {
                    part.as_object()
                        .and_then(|object| object.get("text"))
                        .and_then(Value::as_str)
                })
                .collect::<Vec<_>>()
                .join(""),
        );
    }
    Value::Array(parts)
}

pub(crate) fn coalesce_openai_responses_text_content(content: Vec<Value>) -> Vec<Value> {
    if content.len() <= 1 {
        return content;
    }
    let mut text = String::new();
    let mut annotations = Vec::new();
    for part in &content {
        let Some(part_object) = part.as_object() else {
            return content;
        };
        let part_type = part_object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !matches!(part_type, "output_text" | "text") {
            return content;
        }
        let Some(part_text) = part_object.get("text").and_then(Value::as_str) else {
            return content;
        };
        text.push_str(part_text);
        if let Some(part_annotations) = part_object.get("annotations").and_then(Value::as_array) {
            annotations.extend(part_annotations.iter().cloned());
        }
    }
    vec![json!({
        "type": "output_text",
        "text": text,
        "annotations": annotations,
    })]
}

pub(crate) fn openai_content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| {
                part.as_object()
                    .and_then(|object| object.get("text"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

