pub mod chat;
pub mod responses;
#[cfg(test)]
mod tests;

pub use self::chat::{
    build_cross_format_openai_chat_request_body, build_cross_format_openai_chat_upstream_url,
    build_local_openai_chat_request_body, build_local_openai_chat_upstream_url,
};
#[cfg(test)]
pub use self::responses::{
    build_cross_format_openai_responses_request_body, build_local_openai_responses_request_body,
};
pub use self::responses::{
    build_cross_format_openai_responses_request_body_with_codex_model_capabilities,
    build_cross_format_openai_responses_upstream_url,
    build_local_openai_responses_request_body_with_codex_model_capabilities,
    build_local_openai_responses_request_body_with_codex_model_capabilities_for_websocket_continuation,
    build_local_openai_responses_upstream_url, CrossFormatResponsesBodyInput,
};

pub use crate::common::{enforce_provider_body_stream_policy, request_requires_body_stream_field};
pub use aether_ai_formats::planner_pure::validate_final_openai_provider_request;
