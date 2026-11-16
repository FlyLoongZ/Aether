#[cfg(test)]
#[cfg(test)]
pub(crate) use aether_ai_formats::api::{
    aggregate_claude_stream_sync_response, aggregate_gemini_stream_sync_response,
    aggregate_openai_chat_stream_sync_response, aggregate_openai_responses_stream_sync_response,
};

#[cfg(test)]
pub(crate) use aether_ai_formats::api::{
    build_standard_request_body, convert_claude_chat_response_to_openai_chat,
    convert_claude_response_to_openai_responses, convert_gemini_chat_response_to_openai_chat,
    convert_gemini_response_to_openai_responses, convert_openai_chat_response_to_openai_responses,
    convert_openai_responses_response_to_openai_chat,
};

pub(crate) use aether_ai_formats::api::{
    api_format_alias_matches, apply_codex_openai_compact_terminal_headers,
    apply_codex_openai_responses_identity_headers,
    apply_codex_openai_responses_lite_header_for_request_body_with_capabilities,
    apply_codex_openai_special_headers, apply_model_directive_mapping_patch,
    apply_xai_upstream_payload_edits, build_codex_openai_image_api_provider_request_body,
    build_core_error_body_for_client_format,
    build_gemini_image_request_body_from_openai_image_request,
    build_local_openai_responses_request_body_with_model_directives,
    build_local_success_background_report, build_local_success_conversion_background_report,
    build_openai_image_api_provider_request_body,
    build_openai_image_request_body_from_gemini_image_request,
    build_standard_request_body_with_model_directives_and_request_headers_and_reasoning_replay_policy,
    default_model_for_openai_image_operation,
    finalize_openai_provider_request_with_codex_model_capabilities_and_reasoning_replay_policy,
    finalize_openai_provider_request_with_codex_model_capabilities_and_reasoning_replay_policy_for_websocket_continuation,
    gemini_request_is_image_generation, is_openai_responses_family_format,
    maybe_bridge_standard_sync_json_to_stream, maybe_build_ai_surface_stream_rewriter,
    maybe_build_openai_image_sync_finalize_product, maybe_build_provider_private_stream_normalizer,
    maybe_build_standard_sync_finalize_product_from_normalized_payload, normalize_api_format_alias,
    normalize_openai_image_request, normalize_openai_image_request_with_options,
    normalize_provider_private_report_context, normalize_provider_private_response_value,
    project_codex_openai_image_api_request_body, project_openai_image_api_request_body,
    provider_private_response_allows_sync_finalize, request_candidate_api_formats,
    request_conversion_kind, resolve_claude_stream_spec, resolve_claude_sync_spec,
    resolve_codex_responses_model_capabilities, resolve_gemini_files_stream_spec,
    resolve_gemini_files_sync_spec, resolve_gemini_stream_spec, resolve_gemini_sync_spec,
    resolve_local_image_stream_spec, resolve_local_image_sync_spec,
    resolve_local_same_format_stream_spec, resolve_local_same_format_sync_spec,
    resolve_openai_embedding_sync_spec, resolve_openai_responses_stream_spec,
    resolve_openai_responses_sync_spec, resolve_requested_openai_image_model_for_request,
    sanitize_request_path_and_query, stream_body_contains_error_event, AiSurfaceFinalizeError,
    AiSurfaceStreamRewriter, CodexResponsesModelCapabilities, ExecutionRuntimeAuthContext,
    LocalCoreSyncErrorKind, LocalGeminiFilesSpec, LocalOpenAiImageSpec, LocalOpenAiResponsesSpec,
    LocalSameFormatProviderSpec, LocalStandardSpec, LocalSyncReportParts,
    OpenAiImageNormalizeOptions, OpenAiImageOperation, OpenAiProviderRequestFinalization,
    OpenAiResponsesReasoningReplayPolicy, ProviderPrivateStreamNormalizer, RequestConversionKind,
    StandardSyncFinalizeNormalizedProduct, SyncToStreamBridgeOutcome, CODEX_LIVE_STREAM_PLAN_KIND,
    GEMINI_FILES_DELETE_PLAN_KIND, GEMINI_FILES_DOWNLOAD_PLAN_KIND, GEMINI_FILES_GET_PLAN_KIND,
    GEMINI_FILES_UPLOAD_PLAN_KIND, OPENAI_MEMORIES_SYNC_PLAN_KIND,
    OPENAI_RESPONSES_STREAM_PLAN_KIND,
};
#[cfg(test)]
pub(crate) use aether_ai_formats::api::{
    build_codex_model_catalog_metadata, OPENAI_REALTIME_STREAM_PLAN_KIND,
};
#[cfg(test)]
pub(crate) use aether_ai_formats::strip_incompatible_openai_responses_reasoning_items_with_policy;
pub(crate) use aether_ai_formats::{
    codex_responses_lite_tool_is_client_executed, openai_responses_request_operation, ApiOperation,
    ClientSurface,
};

pub(crate) use aether_ai_planner::route::plan_kind_matches_api_operation;
