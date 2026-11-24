use super::*;

pub fn maybe_build_embedding_cross_format_sync_product_from_normalized_payload(
    report_kind: &str,
    status_code: u16,
    report_context: Option<&Value>,
    body_json: Option<&Value>,
    body_base64: Option<&str>,
) -> Result<Option<StandardCrossFormatSyncProduct>, AiSurfaceFinalizeError> {
    if report_kind != crate::contracts::OPENAI_EMBEDDING_SYNC_FINALIZE_REPORT_KIND
        || status_code >= 400
    {
        return Ok(None);
    }

    let Some(report_context) = report_context else {
        return Ok(None);
    };
    let provider_api_format = report_context
        .get("provider_api_format")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let client_api_format = report_context
        .get("client_api_format")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();

    if provider_api_format == client_api_format {
        return Ok(None);
    }

    let Some(provider_namespace) =
        embedding_response_namespace_for_api_format(&provider_api_format)
    else {
        return Ok(None);
    };
    let Some(client_namespace) = embedding_response_namespace_for_api_format(&client_api_format)
    else {
        return Ok(None);
    };

    let provider_body_json = match body_base64 {
        Some(body_base64) => {
            let body_bytes = decode_sync_report_body_base64(body_base64)?;
            serde_json::from_slice::<Value>(&body_bytes).ok()
        }
        None => body_json.cloned(),
    };
    let Some(provider_body_json) =
        provider_body_json.filter(|value| !is_error_like_sync_body(value))
    else {
        return Ok(None);
    };

    let mut canonical =
        match from_embedding_to_canonical_response(&provider_body_json, provider_namespace) {
            Some(canonical) => canonical,
            None => return Ok(None),
        };
    apply_report_context_model_fallback(&mut canonical.model, report_context);
    let Some(client_body_json) = canonical_to_embedding_response(&canonical, client_namespace)
    else {
        return Ok(None);
    };
    let client_body_json =
        client_body_with_report_context_model(client_body_json, report_context, &client_api_format);

    Ok(Some(StandardCrossFormatSyncProduct {
        client_body_json,
        provider_body_json,
    }))
}

fn embedding_response_namespace_for_api_format(api_format: &str) -> Option<&'static str> {
    match aether_ai_formats::normalize_api_format_alias(api_format).as_str() {
        "openai:embedding" => Some("openai"),
        "jina:embedding" => Some("jina"),
        "gemini:embedding" => Some("gemini"),
        "aliyun:multimodal_embedding" => Some("aliyun"),
        _ => None,
    }
}

