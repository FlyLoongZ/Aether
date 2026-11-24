use super::*;

pub(crate) fn apply_gemini_request_extensions(
    output: &mut Value,
    extensions: &BTreeMap<String, Value>,
) -> Option<()> {
    let Some(gemini) = extensions.get("gemini").and_then(Value::as_object) else {
        return Some(());
    };
    let output_object = output.as_object_mut()?;

    let thinking_config = gemini.get("thinking_config").cloned();
    let response_modalities = gemini.get("response_modalities").cloned();
    let generation_config_extra = gemini
        .get("generation_config_extra")
        .and_then(Value::as_object)
        .cloned();
    if thinking_config.is_some()
        || response_modalities.is_some()
        || generation_config_extra.is_some()
    {
        let generation_config = output_object
            .entry("generationConfig".to_string())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()?;
        if let Some(thinking_config) = thinking_config {
            generation_config.insert("thinkingConfig".to_string(), thinking_config);
        }
        if let Some(response_modalities) = response_modalities {
            generation_config.insert("responseModalities".to_string(), response_modalities);
        }
        if let Some(extra) = generation_config_extra {
            for (key, value) in extra {
                generation_config.entry(key).or_insert(value);
            }
        }
    }

    if let Some(safety_settings) = gemini.get("safety_settings").cloned() {
        output_object.insert("safetySettings".to_string(), safety_settings);
    }
    if let Some(cached_content) = gemini.get("cached_content").cloned() {
        output_object.insert("cachedContent".to_string(), cached_content);
    }
    if let Some(raw_tools) = gemini.get("raw_tools").cloned() {
        if should_reuse_raw_gemini_tools(gemini) {
            output_object.insert("tools".to_string(), raw_tools);
        } else {
            output_object
                .entry("tools".to_string())
                .or_insert(raw_tools);
        }
    }
    if let Some(raw_tool_config) = gemini.get("raw_tool_config").cloned() {
        output_object.insert("toolConfig".to_string(), raw_tool_config);
    }
    for (key, value) in gemini {
        if GEMINI_REQUEST_EXTENSION_INTERNAL_KEYS.contains(&key.as_str()) {
            continue;
        }
        output_object
            .entry(key.clone())
            .or_insert_with(|| value.clone());
    }
    Some(())
}

const GEMINI_REQUEST_EXTENSION_INTERNAL_KEYS: &[&str] = &[
    "builtin_tools",
    "cached_content",
    "generation_config_extra",
    "grounding",
    "raw_tool_config",
    "raw_tools",
    "response_modalities",
    "safety_settings",
    "thinking_config",
];

pub(crate) fn should_reuse_raw_gemini_tools(gemini: &Map<String, Value>) -> bool {
    let Some(google_search) = gemini
        .get("grounding")
        .and_then(Value::as_object)
        .and_then(|grounding| grounding.get("google_search"))
        .and_then(Value::as_object)
    else {
        return true;
    };
    google_search
        .get("legacy")
        .and_then(Value::as_bool)
        .is_none_or(|legacy| !legacy)
        && google_search
            .get("source_field")
            .and_then(Value::as_str)
            .is_some_and(|source_field| source_field == "googleSearch")
}

