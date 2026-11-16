//! Re-export of the pure OpenAI chat / responses request-body and upstream-URL
//! builders that now live in `aether-ai-planner`.
//!
//! The bodies moved verbatim; this module exists only so the
//! `planner::standard::normalize::…` call sites keep their name.

pub(crate) use aether_ai_planner::standard::normalize::chat::{
    build_cross_format_openai_chat_request_body, build_cross_format_openai_chat_upstream_url,
    build_local_openai_chat_request_body, build_local_openai_chat_upstream_url,
};
pub(crate) use aether_ai_planner::standard::normalize::responses::{
    build_cross_format_openai_responses_request_body_with_codex_model_capabilities,
    build_cross_format_openai_responses_upstream_url,
    build_local_openai_responses_request_body_with_codex_model_capabilities,
    build_local_openai_responses_request_body_with_codex_model_capabilities_for_websocket_continuation,
    build_local_openai_responses_upstream_url, CrossFormatResponsesBodyInput,
};
