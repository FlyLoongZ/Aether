//! The admin surface's endpoint signatures.
//!
//! An "admin endpoint signature" is the canonical `api_format` string an admin UI
//! may read or write, such as `openai:chat` or `gemini:files`. It is not the same
//! set as [`crate::formats::FormatId`]: `openai:image` and `gemini:files` name
//! request shapes the execution pipeline never receives as a `FormatId`.
//!
//! Two copies of this table would each answer "does this endpoint exist" for
//! import/export validation and provider writes, so one path could accept a format
//! the other rejects.

use crate::formats::normalize_api_format_alias;

/// Every canonical admin endpoint signature, in the order the families appear.
pub const ADMIN_ENDPOINT_SIGNATURES: [&str; 18] = [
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
];

/// The canonical signature `api_format` names, after alias normalization.
pub fn normalize_admin_endpoint_signature(api_format: &str) -> Option<&'static str> {
    let normalized = normalize_api_format_alias(api_format);
    ADMIN_ENDPOINT_SIGNATURES
        .into_iter()
        .find(|signature| *signature == normalized)
}

/// `(signature, api family, endpoint kind)` for `api_format`.
pub fn admin_endpoint_signature_parts(
    api_format: &str,
) -> Option<(&'static str, &'static str, &'static str)> {
    let normalized = normalize_admin_endpoint_signature(api_format)?;
    let (api_family, endpoint_kind) = normalized.split_once(':')?;
    Some((normalized, api_family, endpoint_kind))
}

#[cfg(test)]
mod tests {
    use super::{
        admin_endpoint_signature_parts, normalize_admin_endpoint_signature,
        ADMIN_ENDPOINT_SIGNATURES,
    };

    #[test]
    fn every_listed_signature_round_trips() {
        for signature in ADMIN_ENDPOINT_SIGNATURES {
            assert_eq!(
                normalize_admin_endpoint_signature(signature),
                Some(signature)
            );
        }
    }

    #[test]
    fn aliases_resolve_to_the_canonical_spelling() {
        assert_eq!(
            normalize_admin_endpoint_signature("openai"),
            Some("openai:chat")
        );
        assert_eq!(
            normalize_admin_endpoint_signature("GEMINI_INTERACTIONS"),
            Some("gemini:interactions")
        );
        assert_eq!(
            normalize_admin_endpoint_signature("dashscope_embedding"),
            Some("aliyun:multimodal_embedding")
        );
    }

    #[test]
    fn unknown_signatures_are_rejected() {
        assert_eq!(normalize_admin_endpoint_signature("openai:video"), None);
        assert_eq!(normalize_admin_endpoint_signature(""), None);
    }

    #[test]
    fn parts_split_at_the_family_separator() {
        assert_eq!(
            admin_endpoint_signature_parts("openai:responses:compact"),
            Some(("openai:responses:compact", "openai", "responses:compact"))
        );
        assert_eq!(admin_endpoint_signature_parts("nope"), None);
    }
}
