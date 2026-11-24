use super::*;

pub(crate) fn openai_usage_to_canonical(value: Option<&Value>) -> Option<CanonicalUsage> {
    let usage = value?.as_object()?;
    let input_tokens = usage
        .get("prompt_tokens")
        .or_else(|| usage.get("input_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = usage
        .get("completion_tokens")
        .or_else(|| usage.get("output_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning_tokens = usage
        .get("completion_tokens_details")
        .or_else(|| usage.get("output_tokens_details"))
        .and_then(Value::as_object)
        .and_then(|details| details.get("reasoning_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_read_tokens = usage
        .get("prompt_tokens_details")
        .or_else(|| usage.get("input_tokens_details"))
        .and_then(Value::as_object)
        .and_then(|details| details.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_write_tokens = usage
        .get("prompt_tokens_details")
        .or_else(|| usage.get("input_tokens_details"))
        .and_then(Value::as_object)
        .and_then(|details| {
            details
                .get("cache_write_tokens")
                .or_else(|| details.get("cached_creation_tokens"))
                .or_else(|| details.get("cache_creation_tokens"))
        })
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Some(CanonicalUsage {
        input_tokens,
        input_tokens_include_cache: cache_read_tokens > 0 || cache_write_tokens > 0,
        output_tokens,
        total_tokens: usage
            .get("total_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(input_tokens.saturating_add(output_tokens)),
        cache_read_tokens,
        cache_write_tokens,
        reasoning_tokens,
        extensions: openai_extensions(
            usage,
            &["prompt_tokens", "completion_tokens", "total_tokens"],
        ),
        ..CanonicalUsage::default()
    })
}

pub(crate) fn openai_responses_usage_to_canonical(value: Option<&Value>) -> Option<CanonicalUsage> {
    let usage = value?.as_object()?;
    let mut canonical = openai_usage_to_canonical(value)?;
    let provider_fields = usage
        .iter()
        .filter(|(key, _)| {
            !matches!(
                key.as_str(),
                "input_tokens" | "output_tokens" | "total_tokens"
            )
        })
        .map(|(key, value)| {
            let value = if key == "input_tokens_details" {
                let mut details = value.as_object().cloned().unwrap_or_default();
                details.remove("cached_creation_tokens");
                details.remove("cache_creation_tokens");
                Value::Object(details)
            } else {
                value.clone()
            };
            (key.clone(), value)
        })
        .collect::<Map<String, Value>>();
    canonical.extensions = if provider_fields.is_empty() {
        BTreeMap::new()
    } else {
        BTreeMap::from([(
            OPENAI_RESPONSES_EXTENSION_NAMESPACE.to_string(),
            Value::Object(provider_fields),
        )])
    };
    Some(canonical)
}

pub(crate) fn claude_usage_to_canonical(value: Option<&Value>) -> Option<CanonicalUsage> {
    let usage = value?.as_object()?;
    let input_tokens = usage
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = usage
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_read_tokens = usage
        .get("cache_read_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_write_tokens = usage
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning_tokens = usage
        .get("output_tokens_details")
        .and_then(Value::as_object)
        .and_then(|details| {
            details
                .get("thinking_tokens")
                .or_else(|| details.get("reasoning_tokens"))
        })
        .or_else(|| usage.get("reasoning_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Some(CanonicalUsage {
        input_tokens,
        input_tokens_include_cache: false,
        output_tokens,
        total_tokens: input_tokens.saturating_add(output_tokens),
        cache_read_tokens,
        cache_write_tokens,
        cache_creation_ephemeral_5m_tokens: usage
            .get("cache_creation")
            .and_then(Value::as_object)
            .and_then(|value| value.get("ephemeral_5m_input_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_creation_ephemeral_1h_tokens: usage
            .get("cache_creation")
            .and_then(Value::as_object)
            .and_then(|value| value.get("ephemeral_1h_input_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        extensions: claude_extensions(
            usage,
            &[
                "input_tokens",
                "output_tokens",
                "cache_read_input_tokens",
                "cache_creation_input_tokens",
                "cache_creation",
                "output_tokens_details",
                "reasoning_tokens",
            ],
        ),
        reasoning_tokens,
    })
}

pub(crate) fn gemini_usage_to_canonical(value: Option<&Value>) -> Option<CanonicalUsage> {
    let usage = value?.as_object()?;
    let input_tokens = usage
        .get("promptTokenCount")
        .or_else(|| usage.get("prompt_token_count"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let visible_output_tokens = usage
        .get("candidatesTokenCount")
        .or_else(|| usage.get("candidates_token_count"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning_tokens = usage
        .get("thoughtsTokenCount")
        .or_else(|| usage.get("thoughts_token_count"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_read_tokens = usage
        .get("cachedContentTokenCount")
        .or_else(|| usage.get("cached_content_token_count"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = visible_output_tokens + reasoning_tokens;
    Some(CanonicalUsage {
        input_tokens,
        input_tokens_include_cache: cache_read_tokens > 0,
        output_tokens,
        total_tokens: usage
            .get("totalTokenCount")
            .or_else(|| usage.get("total_token_count"))
            .and_then(Value::as_u64)
            .unwrap_or(input_tokens + output_tokens),
        cache_read_tokens,
        reasoning_tokens,
        extensions: gemini_extensions(
            usage,
            &[
                "promptTokenCount",
                "prompt_token_count",
                "cachedContentTokenCount",
                "cached_content_token_count",
                "candidatesTokenCount",
                "candidates_token_count",
                "thoughtsTokenCount",
                "thoughts_token_count",
                "totalTokenCount",
                "total_token_count",
            ],
        ),
        ..CanonicalUsage::default()
    })
}

pub(crate) fn canonical_usage_to_openai(value: &CanonicalUsage) -> Value {
    let input_tokens = canonical_usage_total_input_tokens(value);
    let total_tokens = canonical_usage_total_tokens_for_inclusive_input(value, input_tokens);
    let mut output = json!({
        "prompt_tokens": input_tokens,
        "completion_tokens": value.output_tokens,
        "total_tokens": total_tokens,
    });
    if value.reasoning_tokens > 0 {
        output["completion_tokens_details"] = json!({
            "reasoning_tokens": value.reasoning_tokens,
        });
    }
    if value.cache_read_tokens > 0 {
        output["prompt_tokens_details"] = json!({
            "cached_tokens": value.cache_read_tokens,
        });
    }
    if value.cache_write_tokens > 0 {
        if output.get("prompt_tokens_details").is_none() {
            output["prompt_tokens_details"] = json!({});
        }
        output["prompt_tokens_details"]["cache_write_tokens"] =
            Value::from(value.cache_write_tokens);
    }
    output
}

pub(crate) fn canonical_usage_to_openai_responses_usage(value: &CanonicalUsage) -> Value {
    let input_tokens = canonical_usage_total_input_tokens(value);
    let total_tokens = canonical_usage_total_tokens_for_inclusive_input(value, input_tokens);
    let mut output = json!({
        "input_tokens": input_tokens,
        "output_tokens": value.output_tokens,
        "total_tokens": total_tokens,
    });
    if value.reasoning_tokens > 0 {
        output["output_tokens_details"] = json!({
            "reasoning_tokens": value.reasoning_tokens,
        });
    }
    if value.cache_read_tokens > 0 {
        output["input_tokens_details"] = json!({
            "cached_tokens": value.cache_read_tokens,
        });
    }
    if value.cache_write_tokens > 0 {
        if output.get("input_tokens_details").is_none() {
            output["input_tokens_details"] = json!({});
        }
        output["input_tokens_details"]["cache_write_tokens"] =
            Value::from(value.cache_write_tokens);
    }
    if let (Some(output), Some(provider_fields)) = (
        output.as_object_mut(),
        openai_responses_extension(&value.extensions).and_then(Value::as_object),
    ) {
        merge_json_object_missing(output, provider_fields);
    }
    output
}

pub(crate) fn merge_json_object_missing(
    target: &mut Map<String, Value>,
    source: &Map<String, Value>,
) {
    for (key, source_value) in source {
        match (target.get_mut(key), source_value) {
            (Some(Value::Object(target_object)), Value::Object(source_object)) => {
                merge_json_object_missing(target_object, source_object);
            }
            (Some(_), _) => {}
            (None, _) => {
                target.insert(key.clone(), source_value.clone());
            }
        }
    }
}

pub(crate) fn canonical_usage_to_claude(value: &CanonicalUsage) -> Value {
    let mut output = json!({
        "input_tokens": canonical_usage_uncached_input_tokens(value),
        "output_tokens": value.output_tokens,
    });
    if value.cache_read_tokens > 0 {
        output["cache_read_input_tokens"] = Value::from(value.cache_read_tokens);
    }
    if value.cache_write_tokens > 0 {
        output["cache_creation_input_tokens"] = Value::from(value.cache_write_tokens);
    }
    if value.cache_creation_ephemeral_5m_tokens > 0 || value.cache_creation_ephemeral_1h_tokens > 0
    {
        output["cache_creation"] = json!({
            "ephemeral_5m_input_tokens": value.cache_creation_ephemeral_5m_tokens,
            "ephemeral_1h_input_tokens": value.cache_creation_ephemeral_1h_tokens,
        });
    }
    if value.reasoning_tokens > 0 {
        output["output_tokens_details"] = json!({
            "thinking_tokens": value.reasoning_tokens,
        });
    }
    output
}

pub(crate) fn canonical_usage_cache_creation_tokens(value: &CanonicalUsage) -> u64 {
    if value.cache_write_tokens > 0 {
        value.cache_write_tokens
    } else {
        value
            .cache_creation_ephemeral_5m_tokens
            .saturating_add(value.cache_creation_ephemeral_1h_tokens)
    }
}

pub(crate) fn canonical_usage_cache_input_tokens(value: &CanonicalUsage) -> u64 {
    value
        .cache_read_tokens
        .saturating_add(canonical_usage_cache_creation_tokens(value))
}

pub(crate) fn canonical_usage_uncached_input_tokens(value: &CanonicalUsage) -> u64 {
    if value.input_tokens_include_cache {
        value
            .input_tokens
            .saturating_sub(canonical_usage_cache_input_tokens(value))
    } else {
        value.input_tokens
    }
}

pub(crate) fn canonical_usage_total_input_tokens(value: &CanonicalUsage) -> u64 {
    if value.input_tokens_include_cache {
        value.input_tokens
    } else {
        value
            .input_tokens
            .saturating_add(canonical_usage_cache_input_tokens(value))
    }
}

pub(crate) fn canonical_usage_total_tokens_for_inclusive_input(
    value: &CanonicalUsage,
    input_tokens: u64,
) -> u64 {
    if value.total_tokens > 0
        && (value.input_tokens_include_cache || canonical_usage_cache_input_tokens(value) == 0)
    {
        value.total_tokens
    } else {
        input_tokens.saturating_add(value.output_tokens)
    }
}
