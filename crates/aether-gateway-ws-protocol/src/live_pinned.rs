//! The provider/endpoint/key triple a Responses WebSocket is bound to.
//!
//! A `previous_response_id` chain cannot move to another provider connection, but
//! it still has to pass the current scheduler runtime checks on every turn. The
//! planner uses this identity as a filter rather than selecting an arbitrary
//! eligible replacement.

use aether_ai_formats::planner_pure::non_empty_decision_identity;
use aether_ai_serving::AiExecutionDecision;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResponsesWebSocketPinnedCandidate {
    provider_id: String,
    endpoint_id: String,
    key_id: String,
}

impl ResponsesWebSocketPinnedCandidate {
    pub fn new(provider_id: &str, endpoint_id: &str, key_id: &str) -> Option<Self> {
        Some(Self {
            provider_id: non_empty_decision_identity(Some(provider_id))?,
            endpoint_id: non_empty_decision_identity(Some(endpoint_id))?,
            key_id: non_empty_decision_identity(Some(key_id))?,
        })
    }

    pub fn from_decision(decision: &AiExecutionDecision) -> Option<Self> {
        Self::new(
            decision.provider_id.as_deref()?,
            decision.endpoint_id.as_deref()?,
            decision.key_id.as_deref()?,
        )
    }

    pub fn provider_id(&self) -> &str {
        self.provider_id.as_str()
    }

    pub fn endpoint_id(&self) -> &str {
        self.endpoint_id.as_str()
    }

    pub fn key_id(&self) -> &str {
        self.key_id.as_str()
    }

    pub fn matches(
        &self,
        candidate: &aether_scheduler_core::SchedulerMinimalCandidateSelectionCandidate,
    ) -> bool {
        candidate.provider_id == self.provider_id
            && candidate.endpoint_id == self.endpoint_id
            && candidate.key_id == self.key_id
    }
}
