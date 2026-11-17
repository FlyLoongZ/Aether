use crate::ai_serving::is_json_request;

pub(crate) use crate::ai_serving::{
    build_local_gemini_files_stream_attempt_source_for_kind,
    build_local_gemini_files_sync_attempt_source_for_kind,
    build_local_image_stream_attempt_source_for_kind,
    build_local_image_sync_attempt_source_for_kind,
    build_local_openai_chat_stream_attempt_source_for_kind,
    build_local_openai_chat_sync_attempt_source_for_kind,
    build_local_openai_responses_stream_attempt_source_for_kind,
    build_local_openai_responses_sync_attempt_source_for_kind,
    build_local_same_format_stream_attempt_source, build_local_same_format_sync_attempt_source,
    build_standard_family_stream_attempt_source, build_standard_family_sync_attempt_source,
    maybe_build_stream_plan_payload, maybe_build_sync_plan_payload,
    set_local_openai_chat_execution_exhausted_diagnostic,
    set_local_openai_image_execution_exhausted_diagnostic,
};

#[cfg(test)]
pub(crate) use crate::ai_serving::{
    build_gemini_stream_plan_from_decision, build_gemini_sync_plan_from_decision,
    build_openai_responses_stream_plan_from_decision,
    build_openai_responses_sync_plan_from_decision, build_passthrough_sync_plan_from_decision,
    build_standard_stream_plan_from_decision, build_standard_sync_plan_from_decision,
    AiExecutionDecision,
};
pub(crate) use crate::ai_serving::{
    maybe_build_stream_response_rewriter, maybe_build_sync_finalize_outcome,
    maybe_compile_sync_finalize_response, LocalCoreSyncFinalizeOutcome,
};
pub(crate) use crate::ai_serving::{AiStreamAttempt, AiSyncAttempt};
pub(crate) use aether_ai_formats::api::{
    build_core_error_body_for_client_format, normalize_provider_private_response_value,
    provider_private_response_allows_sync_finalize, resolve_claude_stream_spec,
    resolve_claude_sync_spec, resolve_gemini_stream_spec, resolve_gemini_sync_spec,
    resolve_local_same_format_stream_spec, resolve_local_same_format_sync_spec,
    sanitize_request_query_string, LocalCoreSyncErrorKind, LocalStandardSpec,
    CLAUDE_CHAT_STREAM_PLAN_KIND, CLAUDE_CLI_STREAM_PLAN_KIND, GEMINI_CHAT_STREAM_PLAN_KIND,
    GEMINI_FILES_DOWNLOAD_PLAN_KIND, OPENAI_CHAT_STREAM_PLAN_KIND, OPENAI_IMAGE_STREAM_PLAN_KIND,
    OPENAI_RESPONSES_COMPACT_STREAM_PLAN_KIND, OPENAI_RESPONSES_STREAM_PLAN_KIND,
};
pub(crate) use aether_ai_formats::CODEX_RESPONSES_LITE_HEADER;
pub(crate) fn parse_direct_request_body(
    parts: &http::request::Parts,
    body_bytes: &axum::body::Bytes,
) -> Option<(serde_json::Value, Option<String>)> {
    let is_json_request = is_json_request(&parts.headers);
    let body_bytes = if is_json_request {
        crate::ai_serving::decoded_request_body_bytes(&parts.headers, body_bytes.as_ref()).ok()?
    } else {
        std::borrow::Cow::Borrowed(body_bytes.as_ref())
    };
    aether_ai_formats::api::parse_direct_request_body(is_json_request, body_bytes.as_ref())
}

pub(crate) use aether_ai_planner::route::{
    resolve_execution_runtime_stream_plan_kind, resolve_execution_runtime_sync_plan_kind,
};

pub(crate) fn is_matching_stream_request(
    plan_kind: &str,
    parts: &http::request::Parts,
    body_json: &serde_json::Value,
    body_base64: Option<&str>,
) -> bool {
    crate::ai_serving::planner_is_matching_stream_request(plan_kind, parts, body_json, body_base64)
}

pub(crate) fn supports_sync_execution_decision_kind(plan_kind: &str) -> bool {
    aether_ai_formats::api::supports_sync_execution_decision_kind(plan_kind)
}

pub(crate) fn supports_stream_execution_decision_kind(plan_kind: &str) -> bool {
    aether_ai_formats::api::supports_stream_execution_decision_kind(plan_kind)
}

// 名字保留 `gemini_generate_content_` 前缀：三个调用点问的都是「上游回 2xx 但没有任何
// 可见输出」，判定本身覆盖 Gemini、OpenAI chat 与 OpenAI responses 三种响应形状。
pub(crate) use aether_ai_formats::formats::shared::visible_output::response_body_has_visible_output as gemini_generate_content_response_has_visible_output;

#[cfg(test)]
mod tests {
    use super::parse_direct_request_body;
    use axum::body::Bytes;
    use axum::http::{header, Request};

    #[test]
    fn parse_direct_request_body_reads_zstd_encoded_json_body() {
        let (parts, _) = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_ENCODING, "zstd")
            .body(())
            .expect("request should build")
            .into_parts();
        let encoded =
            zstd::stream::encode_all(br#"{"model":"gpt-5.4","stream":true}"#.as_slice(), 0)
                .expect("zstd body should encode");

        let (body_json, body_base64) =
            parse_direct_request_body(&parts, &Bytes::from(encoded)).expect("body should parse");

        assert_eq!(body_json["model"].as_str(), Some("gpt-5.4"));
        assert_eq!(body_json["stream"].as_bool(), Some(true));
        assert!(body_base64.is_none());
    }
}
