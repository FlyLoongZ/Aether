pub(crate) fn local_path(api_format: &str) -> Option<&'static str> {
    match crate::ai_serving::normalize_api_format_alias(api_format).as_str() {
        "openai" | "openai:chat" => Some("/v1/chat/completions"),
        "openai:embedding" => Some("/v1/embeddings"),
        "openai:rerank" => Some("/v1/rerank"),
        "openai:responses" => Some("/v1/responses"),
        "openai:responses:compact" => Some("/v1/responses/compact"),
        "openai:realtime" => Some("/v1/realtime"),
        "openai:search" => Some("/v1/alpha/search"),
        "openai:image" => Some("/v1/images/generations"),
        "codex:live" => Some("/v1/live"),
        _ => None,
    }
}
