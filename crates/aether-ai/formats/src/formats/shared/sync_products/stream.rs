use super::*;

pub fn aggregate_standard_chat_stream_sync_response(
    body: &[u8],
    provider_api_format: &str,
) -> Option<Value> {
    try_aggregate_standard_chat_stream_sync_response(body, provider_api_format)
        .ok()
        .flatten()
}

pub(super) fn try_aggregate_standard_chat_stream_sync_response(
    body: &[u8],
    provider_api_format: &str,
) -> Result<Option<Value>, AiSurfaceFinalizeError> {
    match aether_ai_formats::normalize_api_format_alias(provider_api_format).as_str() {
        "openai:chat" => try_aggregate_openai_chat_stream_sync_response(body),
        "openai:responses" | "openai:responses:compact" => {
            try_aggregate_openai_responses_stream_sync_response(body)
        }
        "claude:messages" => try_aggregate_claude_stream_sync_response(body),
        "gemini:generate_content" => try_aggregate_gemini_stream_sync_response(body),
        _ => Ok(None),
    }
}

pub fn convert_standard_chat_response(
    body_json: &Value,
    provider_api_format: &str,
    client_api_format: &str,
    report_context: &Value,
) -> Option<Value> {
    match convert_response_with_runtime_edits(
        provider_api_format,
        client_api_format,
        body_json,
        &format_context_from_report_context(report_context),
    ) {
        Ok(converted) => return Some(converted),
        Err(error) if response_conversion_error_requires_fail_closed(&error) => return None,
        Err(_) => {}
    }

    if matches!(
        provider_api_format.trim().to_ascii_lowercase().as_str(),
        "openai:chat"
    ) {
        return convert_openai_chat_canonical_chat_response(
            body_json,
            client_api_format,
            report_context,
        );
    }
    if matches!(
        provider_api_format.trim().to_ascii_lowercase().as_str(),
        "claude:messages"
    ) {
        return convert_claude_canonical_chat_response(
            body_json,
            client_api_format,
            report_context,
        );
    }
    if matches!(
        provider_api_format.trim().to_ascii_lowercase().as_str(),
        "gemini:generate_content"
    ) {
        return convert_gemini_canonical_chat_response(
            body_json,
            client_api_format,
            report_context,
        );
    }

    match normalize_openai_responses_family_api_format(provider_api_format).as_str() {
        "openai:responses" | "openai:responses:compact" => {
            convert_openai_responses_canonical_chat_response(
                body_json,
                client_api_format,
                report_context,
            )
        }
        _ => None,
    }
}

pub fn aggregate_standard_cli_stream_sync_response(
    body: &[u8],
    provider_api_format: &str,
) -> Option<Value> {
    aggregate_standard_chat_stream_sync_response(body, provider_api_format)
}

pub(super) fn try_aggregate_standard_cli_stream_sync_response(
    body: &[u8],
    provider_api_format: &str,
) -> Result<Option<Value>, AiSurfaceFinalizeError> {
    try_aggregate_standard_chat_stream_sync_response(body, provider_api_format)
}

pub fn convert_standard_cli_response(
    body_json: &Value,
    provider_api_format: &str,
    client_api_format: &str,
    report_context: &Value,
) -> Option<Value> {
    match convert_response_with_runtime_edits(
        provider_api_format,
        client_api_format,
        body_json,
        &format_context_from_report_context(report_context),
    ) {
        Ok(converted) => return Some(converted),
        Err(error) if response_conversion_error_requires_fail_closed(&error) => return None,
        Err(_) => {}
    }

    if matches!(
        provider_api_format.trim().to_ascii_lowercase().as_str(),
        "openai:chat"
    ) {
        return convert_openai_chat_canonical_cli_response(
            body_json,
            client_api_format,
            report_context,
        );
    }
    if matches!(
        provider_api_format.trim().to_ascii_lowercase().as_str(),
        "claude:messages"
    ) {
        return convert_claude_canonical_cli_response(body_json, client_api_format, report_context);
    }
    if matches!(
        provider_api_format.trim().to_ascii_lowercase().as_str(),
        "gemini:generate_content"
    ) {
        return convert_gemini_canonical_cli_response(body_json, client_api_format, report_context);
    }

    let canonical = match normalize_openai_responses_family_api_format(provider_api_format).as_str()
    {
        "openai:responses" | "openai:responses:compact" => {
            return convert_openai_responses_canonical_responses_response(
                body_json,
                client_api_format,
                report_context,
            )
        }
        _ => convert_standard_chat_response(
            body_json,
            provider_api_format,
            "openai:chat",
            report_context,
        )?,
    };

    match normalize_openai_responses_family_api_format(client_api_format).as_str() {
        "openai:responses" => {
            convert_openai_chat_response_to_openai_responses(&canonical, report_context, false)
        }
        "openai:responses:compact" => {
            convert_openai_chat_response_to_openai_responses(&canonical, report_context, true)
        }
        "claude:messages" => {
            convert_openai_chat_response_to_claude_chat(&canonical, report_context)
        }
        "gemini:generate_content" => {
            convert_openai_chat_response_to_gemini_chat(&canonical, report_context)
        }
        _ => None,
    }
}
