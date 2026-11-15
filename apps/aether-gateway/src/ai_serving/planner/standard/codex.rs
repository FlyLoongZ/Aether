#[cfg(test)]
#[path = "codex/tests.rs"]
mod tests;

#[cfg(test)]
pub(crate) use crate::ai_serving::apply_codex_openai_responses_identity_headers;
#[cfg(test)]
pub(crate) use crate::ai_serving::apply_codex_openai_responses_special_body_edits;
pub(crate) use crate::ai_serving::apply_codex_openai_special_headers;
pub(crate) use aether_ai_formats::planner_pure::codex_model_capabilities;

pub(crate) fn codex_model_capabilities_for_transport(
    transport: &crate::ai_serving::GatewayProviderTransportSnapshot,
    provider_api_format: &str,
    provider_model: &str,
    source_model: &str,
) -> Option<crate::ai_serving::CodexResponsesModelCapabilities> {
    codex_model_capabilities(
        &transport.provider.provider_type,
        provider_api_format,
        provider_model,
        source_model,
        transport.key.upstream_metadata.as_ref(),
    )
}
