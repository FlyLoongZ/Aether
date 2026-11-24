use super::*;

fn maybe_encode_sync_capture_envelope_stream_body(
    body_json: Option<&Value>,
) -> Result<Option<String>, AiSurfaceFinalizeError> {
    let Some(body_json) = body_json else {
        return Ok(None);
    };
    let Some(body_object) = body_json.as_object() else {
        return Ok(None);
    };
    let Some(chunks) = body_object.get("chunks").and_then(Value::as_array) else {
        return Ok(None);
    };
    if is_error_like_sync_body(body_json) {
        return Ok(None);
    }
    if chunks.is_empty() {
        return Err(AiSurfaceFinalizeError::new(
            "Provider stream capture envelope contains no events",
        ));
    }

    if body_object
        .get("raw_response")
        .is_some_and(|value| !value.is_null())
    {
        return Err(AiSurfaceFinalizeError::new(
            "Provider stream capture envelope contains an unparsed raw response",
        ));
    }
    if let Some(metadata_value) = body_object.get("metadata") {
        let Some(metadata) = metadata_value.as_object() else {
            return Err(AiSurfaceFinalizeError::new(
                "Provider stream capture envelope metadata must be an object",
            ));
        };
        if metadata
            .get("parse_error")
            .is_some_and(|value| !value.is_null())
        {
            return Err(AiSurfaceFinalizeError::new(
                "Provider stream capture envelope reports a stream parse error",
            ));
        }
        if let Some(stream) = metadata.get("stream") {
            if stream.as_bool() != Some(true) {
                return Err(AiSurfaceFinalizeError::new(
                    "Provider stream capture envelope metadata.stream must be true",
                ));
            }
        }

        let dropped_chunks = sync_capture_metadata_u64(metadata, "dropped_chunks")?;
        let stored_chunks = sync_capture_metadata_u64(metadata, "stored_chunks")?;
        let total_chunks = sync_capture_metadata_u64(metadata, "total_chunks")?;
        if dropped_chunks.is_some_and(|dropped| dropped > 0) {
            return Err(incomplete_sync_capture_envelope_error());
        }
        match (stored_chunks, total_chunks) {
            (None, None) => {}
            (Some(stored), Some(total)) if stored == total && stored == chunks.len() as u64 => {}
            _ => return Err(incomplete_sync_capture_envelope_error()),
        }
    }

    let mut stream_body = Vec::new();
    for chunk in chunks {
        if !chunk.is_object() {
            return Err(AiSurfaceFinalizeError::new(
                "Provider stream capture envelope contains a non-object event",
            ));
        }
        stream_body.extend_from_slice(b"data: ");
        serde_json::to_writer(&mut stream_body, chunk)?;
        stream_body.extend_from_slice(b"\n\n");
    }

    Ok(Some(
        base64::engine::general_purpose::STANDARD.encode(stream_body),
    ))
}

fn sync_capture_metadata_u64(
    metadata: &Map<String, Value>,
    field: &str,
) -> Result<Option<u64>, AiSurfaceFinalizeError> {
    let Some(value) = metadata.get(field) else {
        return Ok(None);
    };
    value.as_u64().map(Some).ok_or_else(|| {
        AiSurfaceFinalizeError::new(format!(
            "Provider stream capture envelope metadata.{field} must be an unsigned integer"
        ))
    })
}

fn incomplete_sync_capture_envelope_error() -> AiSurfaceFinalizeError {
    AiSurfaceFinalizeError::new(
        "Provider stream capture envelope is incomplete and cannot be finalized losslessly",
    )
}

fn sync_finalize_supports_capture_envelope(
    report_kind: &str,
    report_context: Option<&Value>,
) -> bool {
    if !is_standard_chat_finalize_kind(report_kind) && !is_standard_cli_finalize_kind(report_kind) {
        return false;
    }
    let Some(report_context) = report_context else {
        return false;
    };
    let provider_api_format = report_context
        .get("provider_api_format")
        .and_then(Value::as_str)
        .unwrap_or_default();
    // Gemini private capture envelopes are normalized by provider_compat before this boundary.
    matches!(
        aether_ai_formats::normalize_api_format_alias(
            &provider_stream_event_api_format_for_report_context(
                report_context,
                provider_api_format,
            )
        )
        .as_str(),
        "openai:chat" | "openai:responses" | "openai:responses:compact" | "claude:messages"
    )
}

pub fn maybe_build_standard_sync_finalize_product_from_normalized_payload(
    report_kind: &str,
    status_code: u16,
    report_context: Option<&Value>,
    body_json: Option<&Value>,
    body_base64: Option<&str>,
) -> Result<Option<StandardSyncFinalizeNormalizedProduct>, AiSurfaceFinalizeError> {
    let capture_stream_body_base64 = if status_code < 400
        && body_base64.is_none()
        && sync_finalize_supports_capture_envelope(report_kind, report_context)
    {
        maybe_encode_sync_capture_envelope_stream_body(body_json)?
    } else {
        None
    };
    let capture_envelope_used = capture_stream_body_base64.is_some();
    let body_json = if capture_envelope_used {
        None
    } else {
        body_json
    };
    let body_base64 = body_base64.or(capture_stream_body_base64.as_deref());

    // Cross-format sync attempts can contain raw bytes because the plan requested a stream even
    // though the provider returned one complete JSON response. Do not feed that response into an
    // SSE aggregator. Capture envelopes and same-format responses retain their existing precedence.
    let non_stream_capture_body_json =
        if capture_envelope_used || !sync_finalize_needs_conversion(report_context) {
            None
        } else {
            body_base64.and_then(decode_non_stream_sync_capture_body)
        };
    let (body_json, body_base64) = match non_stream_capture_body_json.as_ref() {
        Some(capture_body_json) => (body_json.or(Some(capture_body_json)), None),
        None => (body_json, body_base64),
    };

    if let Some(body_json) = maybe_build_standard_same_format_sync_body_from_normalized_payload(
        report_kind,
        status_code,
        report_context,
        body_json,
        body_base64,
    )? {
        return Ok(Some(StandardSyncFinalizeNormalizedProduct::SuccessBody(
            body_json,
        )));
    }

    if let Some(body_json) =
        maybe_build_openai_responses_same_family_sync_body_from_normalized_payload(
            report_kind,
            status_code,
            report_context,
            body_json,
            body_base64,
        )?
    {
        return Ok(Some(StandardSyncFinalizeNormalizedProduct::SuccessBody(
            body_json,
        )));
    }

    if let Some(product) =
        maybe_build_openai_chat_cross_format_sync_product_from_normalized_payload(
            report_kind,
            status_code,
            report_context,
            body_json,
            body_base64,
        )?
    {
        return Ok(Some(StandardSyncFinalizeNormalizedProduct::CrossFormat(
            product,
        )));
    }

    if let Some(product) =
        maybe_build_openai_responses_cross_format_sync_product_from_normalized_payload(
            report_kind,
            status_code,
            report_context,
            body_json,
            body_base64,
        )?
    {
        return Ok(Some(StandardSyncFinalizeNormalizedProduct::CrossFormat(
            product,
        )));
    }

    if let Some(product) = maybe_build_embedding_cross_format_sync_product_from_normalized_payload(
        report_kind,
        status_code,
        report_context,
        body_json,
        body_base64,
    )? {
        return Ok(Some(StandardSyncFinalizeNormalizedProduct::CrossFormat(
            product,
        )));
    }

    let product = maybe_build_standard_cross_format_sync_product_from_normalized_payload(
        report_kind,
        status_code,
        report_context,
        body_json,
        body_base64,
    )?
    .map(StandardSyncFinalizeNormalizedProduct::CrossFormat);
    if capture_envelope_used && product.is_none() {
        return Err(AiSurfaceFinalizeError::new(
            "Provider stream capture envelope cannot be finalized losslessly",
        ));
    }
    Ok(product)
}

