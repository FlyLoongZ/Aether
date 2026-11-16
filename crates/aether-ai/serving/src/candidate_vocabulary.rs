//! The two candidate records planning produces and everything downstream reads.
//!
//! They used to live in the gateway app: the records in `planner::candidate_resolution`
//! and the orchestration metadata in `orchestration::attempt`. That put the app's
//! `dispatch` and `cache` modules above the planner — both hold these records, so
//! neither could move. The four types below are plain data with `CacheWeight` impls;
//! nothing in them reads a host, so they belong here, under everything that names them.

use std::sync::Arc;

use aether_provider_transport::GatewayProviderTransportSnapshot;
use aether_runtime_state::RuntimeLockLease;
use aether_scheduler_core::{SchedulerMinimalCandidateSelectionCandidate, SchedulerRankingOutcome};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalExecutionCandidateMetadata {
    pub candidate_group_id: Option<String>,
    pub pool_key_index: Option<u32>,
    pub pool_key_lease: Option<RuntimeLockLease>,
    pub scheduler_affinity_epoch: Option<u64>,
    /// Routing-policy `sticky_key_attempts` in effect for this request. `None`
    /// means the policy default applies.
    pub sticky_key_attempts: Option<u32>,
}

impl aether_cache::CacheWeight for LocalExecutionCandidateMetadata {
    fn cache_weight(&self) -> usize {
        aether_cache::value_weight::<Self>(
            self.candidate_group_id.as_ref().map_or(0, String::capacity),
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EligibleLocalExecutionCandidate {
    pub kind: LocalExecutionCandidateKind,
    pub candidate: SchedulerMinimalCandidateSelectionCandidate,
    pub transport: Arc<GatewayProviderTransportSnapshot>,
    pub provider_api_format: String,
    pub orchestration: LocalExecutionCandidateMetadata,
    pub ranking: Option<SchedulerRankingOutcome>,
}

// Both candidate records only *borrow* their transport snapshot through an Arc
// that ProviderTransportSnapshotCache owns and accounts for. Weighing it here
// would charge the same snapshot once per candidate and per cached page, so the
// weight below covers only what the record itself owns.
impl aether_cache::CacheWeight for EligibleLocalExecutionCandidate {
    fn cache_weight(&self) -> usize {
        aether_cache::value_weight::<Self>(
            self.candidate.cache_weight()
                + self.provider_api_format.capacity()
                + self.orchestration.cache_weight()
                + self
                    .ranking
                    .as_ref()
                    .map_or(0, |ranking| ranking.cache_weight()),
        )
    }
}

impl aether_cache::CacheWeight for SkippedLocalExecutionCandidate {
    fn cache_weight(&self) -> usize {
        aether_cache::value_weight::<Self>(
            self.candidate.cache_weight()
                + self
                    .ranking
                    .as_ref()
                    .map_or(0, |ranking| ranking.cache_weight())
                + self
                    .extra_data
                    .as_ref()
                    .map_or(0, aether_cache::CacheWeight::cache_weight),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocalExecutionCandidateKind {
    #[default]
    SingleKey,
    PoolGroup,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkippedLocalExecutionCandidate {
    pub candidate: SchedulerMinimalCandidateSelectionCandidate,
    pub skip_reason: &'static str,
    pub transport: Option<Arc<GatewayProviderTransportSnapshot>>,
    pub ranking: Option<SchedulerRankingOutcome>,
    pub extra_data: Option<serde_json::Value>,
}

impl SkippedLocalExecutionCandidate {
    pub fn transport_ref(&self) -> Option<&GatewayProviderTransportSnapshot> {
        self.transport.as_deref()
    }
}
