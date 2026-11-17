//! The candidate a Live socket plans to bind, and how it authenticates.

use crate::live_pinned::ResponsesWebSocketPinnedCandidate;
use aether_ai_serving::AiExecutionDecision;
use aether_provider_transport::ProviderOutboundRequestContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveAuthMode {
    ApiKey,
    ChatGptOauth,
}

#[derive(Debug)]
pub struct PlannedLiveCandidate {
    pub execution: AiExecutionDecision,
    pub pinned_candidate: ResponsesWebSocketPinnedCandidate,
    pub provider_outbound_context: ProviderOutboundRequestContext,
    pub client_model: String,
    pub provider_model: String,
    pub auth_mode: LiveAuthMode,
    /// Domain-separated digest of the stable upstream auth/account/origin
    /// identity. It deliberately excludes bearer tokens so an OAuth refresh
    /// does not invalidate an in-flight WebRTC call.
    pub routing_fingerprint: String,
}
