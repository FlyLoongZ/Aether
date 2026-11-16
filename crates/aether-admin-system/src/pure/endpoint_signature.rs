//! Canonical admin endpoint signatures.
//!
//! This is `apps/aether-gateway/src/api/ai/registry.rs::normalize_admin_endpoint_signature`,
//! copied rather than moved, for the same reason `aether-admin-users` copied it:
//! the app's version is reached through `api/ai::{openai,claude,gemini,jina,doubao,aliyun}`
//! — six modules of a subsystem that has its own reasons to change (routing paths,
//! upstream bodies). A `SystemHost` method would have been the other option, but
//! the function is a pure allowlist with no host state, and putting it behind the
//! host would let two hosts disagree about which formats exist.
//!
//! The duplication is deliberate and narrow: 19 canonical signatures, all
//! identity-mapped. **If a provider family gains a format, every copy has to learn
//! it** — the app's `registry.rs`, this table, and
//! `aether-admin-users/src/shared/endpoint_signature.rs`. The right long-term home
//! is `aether_ai_formats` (`FormatId` already names most of them), at which point
//! all three collapse to one function and this module disappears.

use aether_ai_formats::normalize_api_format_alias;

/// The signature string the export path keys an endpoint format by.
pub(crate) fn admin_endpoint_signature(api_format: &str) -> Option<String> {
    let signature = match normalize_api_format_alias(api_format).as_str() {
        "openai:chat" => "openai:chat",
        "openai:embedding" => "openai:embedding",
        "openai:rerank" => "openai:rerank",
        "openai:responses" => "openai:responses",
        "openai:responses:compact" => "openai:responses:compact",
        "openai:realtime" => "openai:realtime",
        "openai:search" => "openai:search",
        "openai:image" => "openai:image",
        "codex:live" => "codex:live",
        "claude:messages" => "claude:messages",
        "gemini:generate_content" => "gemini:generate_content",
        "gemini:interactions" => "gemini:interactions",
        "gemini:embedding" => "gemini:embedding",
        "gemini:files" => "gemini:files",
        "jina:embedding" => "jina:embedding",
        "jina:rerank" => "jina:rerank",
        "doubao:embedding" => "doubao:embedding",
        "aliyun:multimodal_embedding" => "aliyun:multimodal_embedding",
        _ => return None,
    };
    Some(signature.to_string())
}

#[cfg(test)]
mod tests {
    use super::admin_endpoint_signature;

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
                admin_endpoint_signature(signature).as_deref(),
                Some(signature),
                "{signature} is a canonical signature"
            );
        }
    }

    #[test]
    fn aliases_resolve_to_their_canonical_signature() {
        assert_eq!(
            admin_endpoint_signature(" OPENAI:RERANK ").as_deref(),
            Some("openai:rerank")
        );
        assert_eq!(
            admin_endpoint_signature("/v1/chat/completions").as_deref(),
            Some("openai:chat")
        );
        assert_eq!(
            admin_endpoint_signature("dashscope_embedding").as_deref(),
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
            assert_eq!(admin_endpoint_signature(unsupported), None, "{unsupported}");
        }
    }
}
