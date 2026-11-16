//! Which `allowed_api_formats` values a user API key may carry.
//!
//! This is `apps/aether-gateway/src/api/ai/registry.rs::normalize_admin_endpoint_signature`,
//! copied rather than moved: the app's version is reached through
//! `api/ai::{openai,claude,gemini,jina,doubao,aliyun}::normalized_signature`, six
//! modules of an app subsystem that has its own reasons to change (routing
//! paths, upstream bodies). A `UsersHost` method would have been the other
//! option, but the function is a pure allowlist with no host state, and putting
//! it behind the host would let two hosts disagree about which formats exist.
//!
//! The duplication is deliberate and narrow: 18 canonical signatures, all
//! identity-mapped. **If a provider family gains a format, both copies have to
//! learn it** — the app's `registry.rs` and this table. The right long-term home
//! is `aether_ai_formats` (`FormatId` already names 16 of the 18; it is missing
//! `openai:image` and `gemini:files`), at which point both call sites collapse to
//! one function and this module disappears.

use aether_ai_formats::normalize_api_format_alias;

/// Canonical admin endpoint signature for `api_format`, if it names one.
pub(crate) fn normalize_admin_endpoint_signature(api_format: &str) -> Option<&'static str> {
    match normalize_api_format_alias(api_format).as_str() {
        "openai:chat" => Some("openai:chat"),
        "openai:embedding" => Some("openai:embedding"),
        "openai:rerank" => Some("openai:rerank"),
        "openai:responses" => Some("openai:responses"),
        "openai:responses:compact" => Some("openai:responses:compact"),
        "openai:realtime" => Some("openai:realtime"),
        "openai:search" => Some("openai:search"),
        "openai:image" => Some("openai:image"),
        "codex:live" => Some("codex:live"),
        "claude:messages" => Some("claude:messages"),
        "gemini:generate_content" => Some("gemini:generate_content"),
        "gemini:interactions" => Some("gemini:interactions"),
        "gemini:embedding" => Some("gemini:embedding"),
        "gemini:files" => Some("gemini:files"),
        "jina:embedding" => Some("jina:embedding"),
        "jina:rerank" => Some("jina:rerank"),
        "doubao:embedding" => Some("doubao:embedding"),
        "aliyun:multimodal_embedding" => Some("aliyun:multimodal_embedding"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_admin_endpoint_signature;

    #[test]
    fn every_canonical_signature_round_trips() {
        for signature in [
            "openai:chat",
            "openai:embedding",
            "openai:rerank",
            "openai:responses",
            "openai:responses:compact",
            "openai:realtime",
            "openai:search",
            "openai:image",
            "codex:live",
            "claude:messages",
            "gemini:generate_content",
            "gemini:interactions",
            "gemini:embedding",
            "gemini:files",
            "jina:embedding",
            "jina:rerank",
            "doubao:embedding",
            "aliyun:multimodal_embedding",
        ] {
            assert_eq!(
                normalize_admin_endpoint_signature(signature),
                Some(signature),
                "{signature} is a canonical signature"
            );
        }
    }

    #[test]
    fn aliases_resolve_to_their_canonical_signature() {
        assert_eq!(
            normalize_admin_endpoint_signature(" OPENAI:RERANK "),
            Some("openai:rerank")
        );
        assert_eq!(
            normalize_admin_endpoint_signature("/v1/chat/completions"),
            Some("openai:chat")
        );
        assert_eq!(
            normalize_admin_endpoint_signature("dashscope_embedding"),
            Some("aliyun:multimodal_embedding")
        );
    }

    #[test]
    fn unknown_signatures_are_rejected() {
        for unsupported in [
            "claude",
            "unknown:chat",
            "openai:unknown",
            "gemini:generate",
        ] {
            assert_eq!(
                normalize_admin_endpoint_signature(unsupported),
                None,
                "{unsupported} should be rejected"
            );
        }
    }
}
