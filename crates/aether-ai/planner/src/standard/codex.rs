#[cfg(test)]
use aether_ai_formats::api::apply_codex_openai_responses_identity_headers;
#[cfg(test)]
use aether_ai_formats::api::apply_codex_openai_responses_special_body_edits;
pub use aether_ai_formats::api::apply_codex_openai_special_headers;
use aether_ai_formats::api::CodexResponsesModelCapabilities;
use aether_ai_formats::planner_pure::codex_model_capabilities;
use aether_provider_transport::GatewayProviderTransportSnapshot;

#[cfg(test)]
#[path = "codex/tests.rs"]
mod tests;

pub fn codex_model_capabilities_for_transport(
    transport: &GatewayProviderTransportSnapshot,
    provider_api_format: &str,
    provider_model: &str,
    source_model: &str,
) -> Option<CodexResponsesModelCapabilities> {
    codex_model_capabilities(
        &transport.provider.provider_type,
        provider_api_format,
        provider_model,
        source_model,
        transport.key.upstream_metadata.as_ref(),
    )
}
