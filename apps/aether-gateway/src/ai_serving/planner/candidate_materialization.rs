use crate::request_candidate_runtime::LocalCandidatePersistenceInput;
#[cfg(test)]
use aether_ai_serving::AiAvailableCandidatePersistencePort;
use aether_ai_serving::{
    ai_candidate_extra_data_with_ranking, run_ai_candidate_materialization,
    run_ai_skipped_candidate_persistence, AiCandidateMaterializationOutcome,
    AiCandidateMaterializationPort, AiCandidatePreselectionOutcome,
    AiSkippedCandidatePersistencePort,
};
use aether_dispatch_core::{DispatchSequence, DispatchSequenceItem};
use aether_routing_core::{
    rank_vector_for_candidate, CandidateKind, ResolvedRoutingPolicy, RoutingCandidateFacts,
    RoutingCandidateTrace, RoutingDecisionTrace, RoutingExecutionPolicy,
};
use aether_scheduler_core::{
    ClientSessionAffinity, SchedulerMinimalCandidateSelectionCandidate, SchedulerRankingOutcome,
};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::{BTreeSet, VecDeque};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
use uuid::Uuid;

use crate::ai_serving::planner::candidate_affinity_cache::remember_scheduler_affinity_for_candidate_with_routing_policy_at_epoch;
use crate::ai_serving::planner::candidate_ranking::scheduler_ordering_config_for_routing_policy;
use crate::ai_serving::planner::candidate_resolution::{
    resolve_and_rank_logical_local_execution_candidates, EligibleLocalExecutionCandidate,
    SkippedLocalExecutionCandidate,
};
use crate::ai_serving::planner::candidate_source::{
    LocalCandidatePreselectionKeyMode, LocalCandidatePreselectionPageCursor,
};
use crate::ai_serving::planner::materialization_policy::LocalCandidatePersistencePolicy;
use crate::ai_serving::planner::runtime_miss::record_local_runtime_candidate_skip_reason;
use crate::ai_serving::planner::CandidateFailureDiagnostic;
use crate::ai_serving::{GatewayAuthApiKeySnapshot, PlannerAppState};
use crate::candidate_selection::is_auth_api_key_concurrency_limit_skip_reason;
use crate::clock::current_unix_ms;
use crate::dispatch::refs::dispatch_ref_for_local_candidate;
use crate::orchestration::ExecutionAttemptIdentity;
use crate::{AppState, GatewayError};
use aether_gateway_cache::candidate_page::CandidateResolvedPageSnapshot;
use aether_gateway_cache::{
    candidate_page_cache_max_stale_age, candidate_page_cache_ttl_from_env,
    CandidateResolvedPageCacheKey,
};
use aether_runtime_state::stage_metrics::observe_gateway_stage_ms;
use aether_scheduler_core::SchedulerSchedulingMode;

const AUTH_API_KEY_CONCURRENCY_WAIT_BUDGET: Duration = Duration::from_millis(100);
const AUTH_API_KEY_CONCURRENCY_RETRY_DELAY: Duration = Duration::from_millis(10);

#[derive(Debug, Clone)]
pub(crate) struct LocalExecutionCandidateAttempt {
    pub(crate) eligible: EligibleLocalExecutionCandidate,
    pub(crate) candidate_index: u32,
    pub(crate) retry_index: u32,
    pub(crate) candidate_id: String,
}

pub(crate) struct LocalExecutionCandidateAttemptSource<'a> {
    items: VecDeque<LocalExecutionCandidateAttemptSourceItem<'a>>,
    skipped_provider_ids: BTreeSet<String>,
    skipped_endpoint_ids: BTreeSet<String>,
    skipped_credential_ids: BTreeSet<String>,
}

type DecorateSkippedCandidateFn<'a> = Arc<
    dyn Fn(SkippedLocalExecutionCandidate) -> SkippedLocalExecutionCandidate + Send + Sync + 'a,
>;

#[async_trait]
pub(crate) trait LocalExecutionAttemptSource<T>: Send {
    async fn next_execution_attempt(&mut self) -> Result<Option<T>, GatewayError>;

    /// Returns the request-scoped execution behaviour selected by routing.
    /// Execution wrappers use this snapshot before consuming the first
    /// attempt, avoiding a second lookup against mutable system settings.
    fn routing_execution_policy(&self) -> Option<RoutingExecutionPolicy> {
        None
    }

    async fn drain_execution_attempts(&mut self) -> Result<Vec<T>, GatewayError>;

    async fn skip_credential(&mut self, key_id: &str) -> Result<(), GatewayError>;

    async fn skip_endpoint(&mut self, endpoint_id: &str) -> Result<(), GatewayError>;

    async fn skip_provider(&mut self, provider_id: &str) -> Result<(), GatewayError>;
}

enum LocalExecutionCandidateAttemptSourceItem<'a> {
    Static {
        attempts: DispatchSequence<LocalExecutionCandidateAttempt>,
    },
    RequestedModelPage {
        cursor: Box<RequestedModelAttemptPageCursor<'a>>,
    },
}

impl<'a> LocalExecutionCandidateAttemptSource<'a> {
    pub(crate) fn from_static_attempts_for_image_bridge(
        attempts: Vec<LocalExecutionCandidateAttempt>,
    ) -> Self {
        let mut items = VecDeque::new();
        if !attempts.is_empty() {
            items.push_back(LocalExecutionCandidateAttemptSourceItem::Static {
                attempts: dispatch_sequence_from_attempts(attempts),
            });
        }
        Self {
            items,
            skipped_provider_ids: BTreeSet::new(),
            skipped_endpoint_ids: BTreeSet::new(),
            skipped_credential_ids: BTreeSet::new(),
        }
    }

    pub(crate) async fn next_attempt(
        &mut self,
    ) -> Result<Option<LocalExecutionCandidateAttempt>, GatewayError> {
        loop {
            let Some(front) = self.items.front_mut() else {
                return Ok(None);
            };
            match front {
                LocalExecutionCandidateAttemptSourceItem::Static { attempts } => {
                    if dispatch_sequence_candidate_is_skipped(
                        attempts,
                        &self.skipped_provider_ids,
                        &self.skipped_endpoint_ids,
                        &self.skipped_credential_ids,
                    ) {
                        self.items.pop_front();
                        continue;
                    }
                    if let Some(attempt) = next_attempt_from_dispatch_sequence(attempts) {
                        if dispatch_sequence_exhausted(attempts) {
                            self.items.pop_front();
                        }
                        return Ok(Some(attempt));
                    }
                    self.items.pop_front();
                }
                LocalExecutionCandidateAttemptSourceItem::RequestedModelPage { cursor } => {
                    for provider_id in &self.skipped_provider_ids {
                        cursor.skip_provider(provider_id);
                    }
                    for endpoint_id in &self.skipped_endpoint_ids {
                        cursor.skip_endpoint(endpoint_id);
                    }
                    for key_id in &self.skipped_credential_ids {
                        cursor.skip_credential(key_id);
                    }
                    let Some(attempt) = cursor.next_attempt().await? else {
                        self.items.pop_front();
                        continue;
                    };
                    return Ok(Some(attempt));
                }
            }
        }
    }

    pub(crate) fn drain_static_attempts(&mut self) -> Vec<LocalExecutionCandidateAttempt> {
        self.items.clear();
        Vec::new()
    }

    pub(crate) fn skip_provider(&mut self, provider_id: &str) {
        let provider_id = provider_id.trim();
        if provider_id.is_empty() {
            return;
        }
        self.skipped_provider_ids.insert(provider_id.to_string());
        for item in &mut self.items {
            if let LocalExecutionCandidateAttemptSourceItem::RequestedModelPage { cursor } = item {
                cursor.skip_provider(provider_id);
            }
        }
    }

    pub(crate) fn skip_endpoint(&mut self, endpoint_id: &str) {
        let endpoint_id = endpoint_id.trim();
        if endpoint_id.is_empty() {
            return;
        }
        self.skipped_endpoint_ids.insert(endpoint_id.to_string());
        for item in &mut self.items {
            if let LocalExecutionCandidateAttemptSourceItem::RequestedModelPage { cursor } = item {
                cursor.skip_endpoint(endpoint_id);
            }
        }
    }

    pub(crate) fn skip_credential(&mut self, key_id: &str) {
        let key_id = key_id.trim();
        if key_id.is_empty() {
            return;
        }
        self.skipped_credential_ids.insert(key_id.to_string());
        for item in &mut self.items {
            if let LocalExecutionCandidateAttemptSourceItem::RequestedModelPage { cursor } = item {
                cursor.skip_credential(key_id);
            }
        }
    }
}

impl LocalExecutionCandidateAttempt {
    pub(crate) fn attempt_identity(&self) -> ExecutionAttemptIdentity {
        ExecutionAttemptIdentity::new(self.candidate_index, self.retry_index)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LocalAvailableCandidatePersistenceContext<'a> {
    pub(crate) user_id: &'a str,
    pub(crate) api_key_id: &'a str,
    pub(crate) required_capabilities: Option<&'a Value>,
    pub(crate) error_context: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LocalSkippedCandidatePersistenceContext<'a> {
    pub(crate) user_id: &'a str,
    pub(crate) api_key_id: &'a str,
    pub(crate) required_capabilities: Option<&'a Value>,
    pub(crate) error_context: &'static str,
    pub(crate) record_runtime_miss_diagnostic: bool,
}

#[cfg(test)]
pub(crate) use aether_ai_serving::run_ai_available_candidate_persistence;
pub(crate) use aether_ai_serving::AiCandidateResolutionMode as LocalCandidateResolutionMode;

struct GatewayLocalCandidateMaterializationPort<'a, F, G> {
    state: PlannerAppState<'a>,
    trace_id: &'a str,
    client_api_format: &'a str,
    requested_model: Option<&'a str>,
    auth_snapshot: Option<&'a GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&'a ClientSessionAffinity>,
    required_capabilities: Option<&'a Value>,
    routing_policy: Option<&'a ResolvedRoutingPolicy>,
    sticky_session_token: Option<&'a str>,
    request_auth_channel: Option<&'a str>,
    persistence_policy: LocalCandidatePersistencePolicy<'a>,
    resolution_mode: LocalCandidateResolutionMode,
    scheduler_cache_affinity_enabled: bool,
    build_available_extra_data: F,
    decorate_skipped_candidate: G,
}

#[cfg(test)]
struct GatewayAvailableCandidatePersistencePort<'a, F> {
    state: PlannerAppState<'a>,
    trace_id: &'a str,
    user_id: &'a str,
    api_key_id: &'a str,
    required_capabilities: Option<&'a Value>,
    error_context: &'static str,
    created_at: u64,
    build_extra_data: F,
}

struct GatewaySkippedCandidatePersistencePort<'a> {
    state: &'a AppState,
    trace_id: &'a str,
    user_id: &'a str,
    api_key_id: &'a str,
    required_capabilities: Option<&'a Value>,
    error_context: &'static str,
    record_runtime_miss_diagnostic: bool,
}

#[async_trait]
impl<F, G> AiCandidateMaterializationPort for GatewayLocalCandidateMaterializationPort<'_, F, G>
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync,
    G: Fn(SkippedLocalExecutionCandidate) -> SkippedLocalExecutionCandidate + Send + Sync,
{
    type Candidate = SchedulerMinimalCandidateSelectionCandidate;
    type Eligible = EligibleLocalExecutionCandidate;
    type Skipped = SkippedLocalExecutionCandidate;
    type Attempt = LocalExecutionCandidateAttempt;
    type Error = Infallible;

    async fn resolve_and_rank_candidates(
        &self,
        candidates: Vec<Self::Candidate>,
    ) -> Result<(Vec<Self::Eligible>, Vec<Self::Skipped>), Self::Error> {
        let resolved = resolve_and_rank_logical_local_execution_candidates(
            self.state,
            candidates,
            self.client_api_format,
            self.requested_model,
            self.auth_snapshot,
            self.client_session_affinity,
            self.required_capabilities,
            self.routing_policy,
            self.sticky_session_token,
            self.request_auth_channel,
            self.resolution_mode,
        )
        .await;
        Ok(resolved)
    }

    fn decorate_skipped_candidate(&self, skipped: Self::Skipped) -> Self::Skipped {
        (self.decorate_skipped_candidate)(skipped)
    }

    fn remember_first_candidate_affinity(&self, candidates: &[Self::Eligible]) {
        if !self.scheduler_cache_affinity_enabled {
            return;
        }
        remember_first_local_candidate_affinity(
            self.state,
            self.auth_snapshot,
            self.client_session_affinity,
            self.client_api_format,
            self.requested_model,
            self.routing_policy,
            candidates,
        );
    }

    async fn persist_available_candidates(
        &self,
        candidates: Vec<Self::Eligible>,
    ) -> Result<Vec<Self::Attempt>, Self::Error> {
        Ok(materialize_logical_local_execution_candidate_attempts(
            self.state,
            self.trace_id,
            self.persistence_policy.available,
            self.persistence_policy
                .skipped
                .record_runtime_miss_diagnostic,
            candidates,
            self.routing_policy,
            self.client_api_format,
            self.sticky_session_token,
            self.requested_model,
            self.request_auth_channel,
            &self.build_available_extra_data,
        )
        .await)
    }

    async fn persist_skipped_candidates(
        &self,
        starting_candidate_index: u32,
        skipped_candidates: Vec<Self::Skipped>,
    ) -> Result<(), Self::Error> {
        let skipped_candidates = attach_routing_trace_to_skipped_candidates(
            self.routing_policy,
            self.client_api_format,
            starting_candidate_index,
            skipped_candidates,
        );
        persist_skipped_local_execution_candidates_with_context(
            self.state.app(),
            self.trace_id,
            self.persistence_policy.skipped,
            starting_candidate_index,
            skipped_candidates,
        )
        .await;
        Ok(())
    }
}

#[cfg(test)]
#[async_trait]
impl<F> AiAvailableCandidatePersistencePort for GatewayAvailableCandidatePersistencePort<'_, F>
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync,
{
    type Candidate = EligibleLocalExecutionCandidate;
    type Attempt = LocalExecutionCandidateAttempt;
    type ExtraData = Value;
    type Error = Infallible;

    fn build_extra_data(&self, candidate: &Self::Candidate) -> Option<Self::ExtraData> {
        available_candidate_extra_data_with_dispatch_ref(candidate, &self.build_extra_data)
    }

    fn generate_candidate_id(&self) -> String {
        Uuid::new_v4().to_string()
    }

    fn should_persist_available_candidate(&self, candidate: &Self::Candidate) -> bool {
        should_persist_available_local_candidate(candidate)
    }

    async fn persist_available_candidate(
        &self,
        candidate: &Self::Candidate,
        candidate_index: u32,
        retry_index: u32,
        generated_candidate_id: &str,
        extra_data: Option<Self::ExtraData>,
    ) -> Result<String, Self::Error> {
        Ok(self
            .state
            .persist_available_local_candidate(
                LocalCandidatePersistenceInput {
                    trace_id: self.trace_id,
                    user_id: self.user_id,
                    api_key_id: self.api_key_id,
                    candidate: &candidate.candidate,
                    candidate_index,
                    retry_index,
                    candidate_id: generated_candidate_id,
                    required_capabilities: self.required_capabilities,
                    extra_data,
                    error_context: self.error_context,
                },
                self.created_at,
            )
            .await)
    }

    fn build_attempt(
        &self,
        candidate: Self::Candidate,
        candidate_index: u32,
        retry_index: u32,
        candidate_id: String,
    ) -> Self::Attempt {
        LocalExecutionCandidateAttempt {
            eligible: candidate,
            candidate_index,
            retry_index,
            candidate_id,
        }
    }
}

#[async_trait]
impl AiSkippedCandidatePersistencePort for GatewaySkippedCandidatePersistencePort<'_> {
    type Skipped = SkippedLocalExecutionCandidate;
    type ExtraData = Value;
    type Error = Infallible;

    fn should_persist_skipped_candidate(&self, candidate: &Self::Skipped) -> bool {
        should_persist_skipped_local_candidate(candidate)
    }

    fn build_extra_data(&self, candidate: &Self::Skipped) -> Option<Self::ExtraData> {
        ai_candidate_extra_data_with_ranking(
            candidate.extra_data.clone(),
            candidate.ranking.as_ref(),
        )
    }

    fn generate_candidate_id(&self) -> String {
        Uuid::new_v4().to_string()
    }

    async fn persist_skipped_candidate(
        &self,
        candidate: &Self::Skipped,
        candidate_index: u32,
        generated_candidate_id: &str,
        extra_data: Option<Self::ExtraData>,
    ) -> Result<(), Self::Error> {
        persist_skipped_local_execution_candidate(
            self.state,
            self.trace_id,
            self.user_id,
            self.api_key_id,
            &candidate.candidate,
            candidate_index,
            generated_candidate_id,
            self.required_capabilities,
            candidate.skip_reason,
            extra_data,
            self.error_context,
            self.record_runtime_miss_diagnostic,
        )
        .await;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn materialize_local_execution_candidates_with_serving<F, G>(
    state: PlannerAppState<'_>,
    trace_id: &str,
    client_api_format: &str,
    requested_model: Option<&str>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    required_capabilities: Option<&Value>,
    routing_policy: Option<&ResolvedRoutingPolicy>,
    sticky_session_token: Option<&str>,
    request_auth_channel: Option<&str>,
    persistence_policy: LocalCandidatePersistencePolicy<'_>,
    candidates: Vec<SchedulerMinimalCandidateSelectionCandidate>,
    preselection_skipped: Vec<SkippedLocalExecutionCandidate>,
    resolution_mode: LocalCandidateResolutionMode,
    build_available_extra_data: F,
    decorate_skipped_candidate: G,
) -> AiCandidateMaterializationOutcome<LocalExecutionCandidateAttempt>
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync,
    G: Fn(SkippedLocalExecutionCandidate) -> SkippedLocalExecutionCandidate + Send + Sync,
{
    let scheduler_cache_affinity_enabled =
        scheduler_cache_affinity_enabled(state, routing_policy).await;
    let port = GatewayLocalCandidateMaterializationPort {
        state,
        trace_id,
        client_api_format,
        requested_model,
        auth_snapshot,
        client_session_affinity,
        required_capabilities,
        routing_policy,
        sticky_session_token,
        request_auth_channel,
        persistence_policy,
        resolution_mode,
        scheduler_cache_affinity_enabled,
        build_available_extra_data,
        decorate_skipped_candidate,
    };

    match run_ai_candidate_materialization(&port, candidates, preselection_skipped).await {
        Ok(outcome) => outcome,
        Err(error) => match error {},
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn build_local_execution_candidate_attempt_source_with_serving<'a, F, G>(
    state: PlannerAppState<'a>,
    trace_id: &str,
    client_api_format: &str,
    requested_model: Option<&str>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    required_capabilities: Option<&Value>,
    routing_policy: Option<&ResolvedRoutingPolicy>,
    sticky_session_token: Option<&str>,
    request_auth_channel: Option<&str>,
    persistence_policy: LocalCandidatePersistencePolicy<'_>,
    candidates: Vec<SchedulerMinimalCandidateSelectionCandidate>,
    preselection_skipped: Vec<SkippedLocalExecutionCandidate>,
    resolution_mode: LocalCandidateResolutionMode,
    build_available_extra_data: F,
    decorate_skipped_candidate: G,
) -> (LocalExecutionCandidateAttemptSource<'a>, usize)
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync,
    G: Fn(SkippedLocalExecutionCandidate) -> SkippedLocalExecutionCandidate + Send + Sync,
{
    let scheduler_cache_affinity_enabled =
        scheduler_cache_affinity_enabled(state, routing_policy).await;
    let _ = build_available_extra_data;
    let (candidates, resolved_skipped) = resolve_and_rank_logical_local_execution_candidates(
        state,
        candidates,
        client_api_format,
        requested_model,
        auth_snapshot,
        client_session_affinity,
        required_capabilities,
        routing_policy,
        sticky_session_token,
        request_auth_channel,
        resolution_mode,
    )
    .await;
    let skipped_candidate_count = preselection_skipped.len() + resolved_skipped.len();
    let skipped_candidates = preselection_skipped
        .into_iter()
        .chain(resolved_skipped)
        .map(decorate_skipped_candidate)
        .collect::<Vec<_>>();
    let candidate_count = candidates.len() + skipped_candidate_count;

    if scheduler_cache_affinity_enabled {
        remember_first_local_candidate_affinity(
            state,
            auth_snapshot,
            client_session_affinity,
            client_api_format,
            requested_model,
            routing_policy,
            &candidates,
        );
    }
    persist_skipped_local_execution_candidates_with_context(
        state.app(),
        trace_id,
        persistence_policy.skipped,
        u32::try_from(candidates.len()).unwrap_or(u32::MAX),
        attach_routing_trace_to_skipped_candidates(
            routing_policy,
            client_api_format,
            u32::try_from(candidates.len()).unwrap_or(u32::MAX),
            skipped_candidates,
        ),
    )
    .await;

    let (items, _) = build_logical_candidate_items(candidates, 0);

    (
        LocalExecutionCandidateAttemptSource {
            items,
            skipped_provider_ids: BTreeSet::new(),
            skipped_endpoint_ids: BTreeSet::new(),
            skipped_credential_ids: BTreeSet::new(),
        },
        candidate_count,
    )
}

fn build_logical_candidate_items<'a>(
    candidates: Vec<EligibleLocalExecutionCandidate>,
    starting_candidate_index: u32,
) -> (VecDeque<LocalExecutionCandidateAttemptSourceItem<'a>>, u32) {
    let mut items = VecDeque::new();
    let mut next_candidate_index = starting_candidate_index;
    for candidate in candidates {
        let candidate_index = next_candidate_index;
        next_candidate_index = next_candidate_index.saturating_add(1);
        let attempts =
            build_unpersisted_local_execution_candidate_attempts(candidate, candidate_index);
        if !attempts.is_empty() {
            items.push_back(LocalExecutionCandidateAttemptSourceItem::Static {
                attempts: dispatch_sequence_from_attempts(attempts.into()),
            });
        }
    }
    (items, next_candidate_index)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn build_lazy_requested_model_execution_candidate_attempt_source_with_serving<
    'a,
    F,
    G,
>(
    state: PlannerAppState<'a>,
    model_directive_policy: &crate::system_features::ModelDirectivePolicySnapshot,
    trace_id: &str,
    client_api_format: &str,
    requested_model: &str,
    request_operation: Option<&str>,
    require_streaming: bool,
    auth_snapshot: &GatewayAuthApiKeySnapshot,
    client_session_affinity: Option<&ClientSessionAffinity>,
    required_capabilities: Option<&Value>,
    routing_policy: Option<&ResolvedRoutingPolicy>,
    sticky_session_token: Option<&str>,
    request_auth_channel: Option<&str>,
    persistence_policy: LocalCandidatePersistencePolicy<'_>,
    use_api_format_alias_match: bool,
    key_mode: LocalCandidatePreselectionKeyMode,
    resolution_mode: LocalCandidateResolutionMode,
    build_available_extra_data: F,
    decorate_skipped_candidate: G,
) -> (LocalExecutionCandidateAttemptSource<'a>, usize)
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync + 'a,
    G: Fn(SkippedLocalExecutionCandidate) -> SkippedLocalExecutionCandidate + Send + Sync + 'a,
{
    let scheduler_cache_affinity_enabled =
        scheduler_cache_affinity_enabled(state, routing_policy).await;
    let _ = build_available_extra_data;
    let decorate_skipped_candidate = Arc::new(decorate_skipped_candidate);
    let record_runtime_miss_diagnostic = persistence_policy.skipped.record_runtime_miss_diagnostic;
    let page_cursor = LocalCandidatePreselectionPageCursor::new(
        state,
        model_directive_policy,
        client_api_format,
        requested_model,
        request_operation,
        require_streaming,
        required_capabilities,
        auth_snapshot,
        routing_policy,
        client_session_affinity,
        request_auth_channel,
        use_api_format_alias_match,
        key_mode,
        sticky_session_token.is_none(),
        Some(trace_id),
    )
    .await;
    let mut cursor = RequestedModelAttemptPageCursor {
        state,
        trace_id: trace_id.to_string(),
        client_api_format: client_api_format.to_string(),
        requested_model: requested_model.to_string(),
        auth_snapshot: auth_snapshot.clone(),
        client_session_affinity: client_session_affinity.cloned(),
        required_capabilities: required_capabilities.cloned(),
        routing_policy: routing_policy.cloned(),
        sticky_session_token: sticky_session_token.map(str::to_string),
        request_auth_channel: request_auth_channel.map(str::to_string),
        skipped_user_id: persistence_policy.skipped.user_id.to_string(),
        skipped_api_key_id: persistence_policy.skipped.api_key_id.to_string(),
        skipped_required_capabilities: persistence_policy.skipped.required_capabilities.cloned(),
        skipped_error_context: persistence_policy.skipped.error_context,
        record_runtime_miss_diagnostic,
        resolution_mode,
        decorate_skipped_candidate,
        page_cursor,
        pending_items: VecDeque::new(),
        skipped_provider_ids: BTreeSet::new(),
        skipped_endpoint_ids: BTreeSet::new(),
        skipped_credential_ids: BTreeSet::new(),
        candidate_count: 0,
        next_candidate_index: 0,
        remembered_affinity: false,
        scheduler_cache_affinity_enabled,
        auth_api_key_concurrency_wait_deadline: None,
        deferred_error: None,
    };
    if let Err(error) = cursor.load_next_page().await {
        cursor.deferred_error = Some(error);
    }
    let candidate_count = cursor.candidate_count;
    let mut items = VecDeque::new();
    if !cursor.pending_items.is_empty() || cursor.deferred_error.is_some() {
        items.push_back(
            LocalExecutionCandidateAttemptSourceItem::RequestedModelPage {
                cursor: Box::new(cursor),
            },
        );
    }
    (
        LocalExecutionCandidateAttemptSource {
            items,
            skipped_provider_ids: BTreeSet::new(),
            skipped_endpoint_ids: BTreeSet::new(),
            skipped_credential_ids: BTreeSet::new(),
        },
        candidate_count,
    )
}

struct RequestedModelAttemptPageCursor<'a> {
    state: PlannerAppState<'a>,
    trace_id: String,
    client_api_format: String,
    requested_model: String,
    auth_snapshot: GatewayAuthApiKeySnapshot,
    client_session_affinity: Option<ClientSessionAffinity>,
    required_capabilities: Option<Value>,
    routing_policy: Option<ResolvedRoutingPolicy>,
    sticky_session_token: Option<String>,
    request_auth_channel: Option<String>,
    skipped_user_id: String,
    skipped_api_key_id: String,
    skipped_required_capabilities: Option<Value>,
    skipped_error_context: &'static str,
    record_runtime_miss_diagnostic: bool,
    resolution_mode: LocalCandidateResolutionMode,
    decorate_skipped_candidate: DecorateSkippedCandidateFn<'a>,
    page_cursor: LocalCandidatePreselectionPageCursor<'a>,
    pending_items: VecDeque<LocalExecutionCandidateAttemptSourceItem<'a>>,
    skipped_provider_ids: BTreeSet<String>,
    skipped_endpoint_ids: BTreeSet<String>,
    skipped_credential_ids: BTreeSet<String>,
    candidate_count: usize,
    next_candidate_index: u32,
    remembered_affinity: bool,
    scheduler_cache_affinity_enabled: bool,
    auth_api_key_concurrency_wait_deadline: Option<Instant>,
    deferred_error: Option<GatewayError>,
}

impl<'a> RequestedModelAttemptPageCursor<'a> {
    fn skip_provider(&mut self, provider_id: &str) {
        self.skipped_provider_ids.insert(provider_id.to_string());
    }

    fn skip_endpoint(&mut self, endpoint_id: &str) {
        self.skipped_endpoint_ids.insert(endpoint_id.to_string());
    }

    fn skip_credential(&mut self, key_id: &str) {
        self.skipped_credential_ids.insert(key_id.to_string());
    }

    async fn next_attempt(
        &mut self,
    ) -> Result<Option<LocalExecutionCandidateAttempt>, GatewayError> {
        if let Some(error) = self.deferred_error.take() {
            return Err(error);
        }
        loop {
            if let Some(attempt) = pop_attempt_from_items(
                &mut self.pending_items,
                &self.skipped_provider_ids,
                &self.skipped_endpoint_ids,
                &self.skipped_credential_ids,
            )
            .await
            {
                return Ok(Some(attempt));
            }
            if !self.load_next_page().await? {
                return Ok(None);
            }
        }
    }

    async fn load_next_page(&mut self) -> Result<bool, GatewayError> {
        loop {
            let page_started_at = std::time::Instant::now();
            let page = match self.page_cursor.next_page().await {
                Ok(Some(page)) => page,
                Ok(None) => {
                    observe_gateway_stage_ms(
                        "candidate_page_load",
                        page_started_at.elapsed().as_millis() as u64,
                    );
                    return Ok(false);
                }
                Err(error) => {
                    observe_gateway_stage_ms(
                        "candidate_page_load",
                        page_started_at.elapsed().as_millis() as u64,
                    );
                    return Err(error);
                }
            };
            observe_gateway_stage_ms(
                "candidate_page_load",
                page_started_at.elapsed().as_millis() as u64,
            );

            if page_is_exact_auth_api_key_concurrency_limited(&page) {
                if self.wait_for_auth_api_key_concurrency_retry().await? {
                    continue;
                }
                self.persist_final_auth_api_key_concurrency_skips(page.skipped_candidates)
                    .await;
                return Ok(false);
            }

            let resolve_started_at = std::time::Instant::now();
            let (candidates, resolved_skipped) =
                resolve_priority_candidate_page_with_cache(self, page.candidates).await;
            observe_gateway_stage_ms(
                "candidate_page_resolve",
                resolve_started_at.elapsed().as_millis() as u64,
            );
            let skipped_candidates = page
                .skipped_candidates
                .into_iter()
                .chain(resolved_skipped)
                .map(|skipped| (self.decorate_skipped_candidate)(skipped))
                .collect::<Vec<_>>();
            let skipped_candidate_count = skipped_candidates.len();
            self.candidate_count = self
                .candidate_count
                .saturating_add(candidates.len() + skipped_candidate_count);
            if self.scheduler_cache_affinity_enabled
                && !self.remembered_affinity
                && !candidates.is_empty()
            {
                remember_first_local_candidate_affinity(
                    self.state,
                    Some(&self.auth_snapshot),
                    self.client_session_affinity.as_ref(),
                    &self.client_api_format,
                    Some(&self.requested_model),
                    self.routing_policy.as_ref(),
                    &candidates,
                );
                self.remembered_affinity = true;
            }
            let (items, next_candidate_index) =
                build_logical_candidate_items(candidates, self.next_candidate_index);
            self.next_candidate_index = next_candidate_index
                .saturating_add(u32::try_from(skipped_candidate_count).unwrap_or(u32::MAX));
            if !items.is_empty() {
                self.pending_items = items;
                return Ok(true);
            }
            let skipped_starting_candidate_index = next_candidate_index;
            let skipped_persistence = LocalSkippedCandidatePersistenceContext {
                user_id: self.skipped_user_id.as_str(),
                api_key_id: self.skipped_api_key_id.as_str(),
                required_capabilities: self.skipped_required_capabilities.as_ref(),
                error_context: self.skipped_error_context,
                record_runtime_miss_diagnostic: self.record_runtime_miss_diagnostic,
            };
            persist_skipped_local_execution_candidates_with_context(
                self.state.app(),
                &self.trace_id,
                skipped_persistence,
                skipped_starting_candidate_index,
                attach_routing_trace_to_skipped_candidates(
                    self.routing_policy.as_ref(),
                    &self.client_api_format,
                    skipped_starting_candidate_index,
                    skipped_candidates,
                ),
            )
            .await;
        }
    }

    async fn wait_for_auth_api_key_concurrency_retry(&mut self) -> Result<bool, GatewayError> {
        let now = Instant::now();
        let deadline = *self
            .auth_api_key_concurrency_wait_deadline
            .get_or_insert(now + AUTH_API_KEY_CONCURRENCY_WAIT_BUDGET);
        if !crate::candidate_selection::wait_for_auth_api_key_concurrency_retry(
            self.state.app(),
            Some(&self.auth_snapshot),
            deadline,
            AUTH_API_KEY_CONCURRENCY_RETRY_DELAY,
        )
        .await?
        {
            return Ok(false);
        }
        self.page_cursor.restart_scan();
        Ok(true)
    }

    async fn persist_final_auth_api_key_concurrency_skips(
        &mut self,
        skipped_candidates: Vec<SkippedLocalExecutionCandidate>,
    ) {
        let skipped_candidates = skipped_candidates
            .into_iter()
            .map(|skipped| (self.decorate_skipped_candidate)(skipped))
            .collect::<Vec<_>>();
        let skipped_candidate_count = skipped_candidates.len();
        self.candidate_count = self.candidate_count.saturating_add(skipped_candidate_count);
        let skipped_persistence = LocalSkippedCandidatePersistenceContext {
            user_id: self.skipped_user_id.as_str(),
            api_key_id: self.skipped_api_key_id.as_str(),
            required_capabilities: self.skipped_required_capabilities.as_ref(),
            error_context: self.skipped_error_context,
            record_runtime_miss_diagnostic: self.record_runtime_miss_diagnostic,
        };
        persist_skipped_local_execution_candidates_with_context(
            self.state.app(),
            &self.trace_id,
            skipped_persistence,
            self.next_candidate_index,
            attach_routing_trace_to_skipped_candidates(
                self.routing_policy.as_ref(),
                &self.client_api_format,
                self.next_candidate_index,
                skipped_candidates,
            ),
        )
        .await;
        self.next_candidate_index = self
            .next_candidate_index
            .saturating_add(u32::try_from(skipped_candidate_count).unwrap_or(u32::MAX));
    }
}

fn page_is_exact_auth_api_key_concurrency_limited(
    page: &AiCandidatePreselectionOutcome<
        SchedulerMinimalCandidateSelectionCandidate,
        SkippedLocalExecutionCandidate,
    >,
) -> bool {
    page.candidates.is_empty()
        && !page.skipped_candidates.is_empty()
        && page
            .skipped_candidates
            .iter()
            .all(|skipped| is_auth_api_key_concurrency_limit_skip_reason(skipped.skip_reason))
}

async fn pop_attempt_from_items(
    items: &mut VecDeque<LocalExecutionCandidateAttemptSourceItem<'_>>,
    skipped_provider_ids: &BTreeSet<String>,
    skipped_endpoint_ids: &BTreeSet<String>,
    skipped_credential_ids: &BTreeSet<String>,
) -> Option<LocalExecutionCandidateAttempt> {
    loop {
        let front = items.front_mut()?;
        match front {
            LocalExecutionCandidateAttemptSourceItem::Static { attempts } => {
                if dispatch_sequence_candidate_is_skipped(
                    attempts,
                    skipped_provider_ids,
                    skipped_endpoint_ids,
                    skipped_credential_ids,
                ) {
                    items.pop_front();
                    continue;
                }
                if let Some(attempt) = next_attempt_from_dispatch_sequence(attempts) {
                    if dispatch_sequence_exhausted(attempts) {
                        items.pop_front();
                    }
                    return Some(attempt);
                }
                items.pop_front();
            }
            LocalExecutionCandidateAttemptSourceItem::RequestedModelPage { .. } => {
                items.pop_front();
            }
        }
    }
}

async fn scheduler_cache_affinity_enabled(
    _statee: PlannerAppState<'_>,
    routing_policy: Option<&ResolvedRoutingPolicy>,
) -> bool {
    scheduler_ordering_config_for_routing_policy(routing_policy, cfg!(test)).scheduling_mode
        == SchedulerSchedulingMode::CacheAffinity
}

pub(crate) fn remember_first_local_candidate_affinity(
    state: PlannerAppState<'_>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    client_api_format: &str,
    requested_model: Option<&str>,
    routing_policy: Option<&ResolvedRoutingPolicy>,
    candidates: &[EligibleLocalExecutionCandidate],
) {
    let Some(first_candidate) = candidates.first() else {
        return;
    };
    let affinity_requested_model = requested_model
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(first_candidate.candidate.global_model_name.as_str());
    remember_scheduler_affinity_for_candidate_with_routing_policy_at_epoch(
        state,
        auth_snapshot,
        client_session_affinity,
        client_api_format,
        affinity_requested_model,
        &first_candidate.candidate,
        routing_policy,
        first_candidate.orchestration.scheduler_affinity_epoch,
    );
}

async fn resolve_priority_candidate_page_with_cache(
    cursor: &RequestedModelAttemptPageCursor<'_>,
    page_candidates: Vec<SchedulerMinimalCandidateSelectionCandidate>,
) -> (
    Vec<EligibleLocalExecutionCandidate>,
    Vec<SkippedLocalExecutionCandidate>,
) {
    if !should_cache_resolved_candidate_page(cursor) {
        return resolve_and_rank_logical_local_execution_candidates(
            cursor.state,
            page_candidates,
            &cursor.client_api_format,
            Some(&cursor.requested_model),
            Some(&cursor.auth_snapshot),
            cursor.client_session_affinity.as_ref(),
            cursor.required_capabilities.as_ref(),
            cursor.routing_policy.as_ref(),
            cursor.sticky_session_token.as_deref(),
            cursor.request_auth_channel.as_deref(),
            cursor.resolution_mode,
        )
        .await;
    }

    let key = CandidateResolvedPageCacheKey::new(
        &cursor.requested_model,
        cursor.page_cursor.resolved_page_cache_request_operation(),
        &cursor.client_api_format,
        true,
        &cursor.auth_snapshot,
        cursor.required_capabilities.as_ref(),
        cursor.routing_policy.as_ref(),
        cursor.request_auth_channel.as_deref(),
        cursor.state.app().scheduler_affinity_epoch(),
        cursor.page_cursor.resolved_page_cache_preselection_mode(),
        cursor
            .page_cursor
            .resolved_page_cache_use_api_format_alias_match(),
        cursor.client_session_affinity.as_ref(),
        cursor
            .page_cursor
            .resolved_page_cache_model_directive_policy_hash(),
        cursor.resolution_mode,
    );
    let page_candidates_for_fallback = page_candidates;
    let app = cursor.state.app();
    let cache = app.candidate_resolved_page_cache.clone();
    let ttl = candidate_page_cache_ttl_from_env();
    let stale_ttl = candidate_page_cache_max_stale_age(ttl);
    // Keep request-owned planner inputs borrowed until the cache tells us a
    // cold load or stale refresh is actually needed. Fresh hits must not pay
    // for deep copies of candidate pages and auth/routing snapshots.
    let client_api_format = cursor.client_api_format.as_str();
    let requested_model = cursor.requested_model.as_str();
    let auth_snapshot = &cursor.auth_snapshot;
    let client_session_affinity = cursor.client_session_affinity.as_ref();
    let required_capabilities = cursor.required_capabilities.as_ref();
    let routing_policy = cursor.routing_policy.as_ref();
    let request_auth_channel = cursor.request_auth_channel.as_deref();
    let resolution_mode = cursor.resolution_mode;
    let cached = cache
        .get_or_load_revalidating(
            key,
            ttl,
            stale_ttl,
            || {
                resolve_candidate_page_snapshot(
                    (*app).clone(),
                    page_candidates_for_fallback.clone(),
                    client_api_format.to_owned(),
                    requested_model.to_owned(),
                    auth_snapshot.clone(),
                    client_session_affinity.cloned(),
                    required_capabilities.cloned(),
                    routing_policy.cloned(),
                    request_auth_channel.map(ToOwned::to_owned),
                    resolution_mode,
                )
            },
            || {
                resolve_candidate_page_snapshot(
                    (*app).clone(),
                    page_candidates_for_fallback.clone(),
                    client_api_format.to_owned(),
                    requested_model.to_owned(),
                    auth_snapshot.clone(),
                    client_session_affinity.cloned(),
                    required_capabilities.cloned(),
                    routing_policy.cloned(),
                    request_auth_channel.map(ToOwned::to_owned),
                    resolution_mode,
                )
            },
        )
        .await
        .unwrap_or(None);

    match cached {
        Some(snapshot) => (
            snapshot.candidates.clone(),
            snapshot.resolved_skipped.clone(),
        ),
        None => {
            if page_candidates_for_fallback.is_empty() {
                return (Vec::new(), Vec::new());
            }
            resolve_and_rank_logical_local_execution_candidates(
                cursor.state,
                page_candidates_for_fallback,
                &cursor.client_api_format,
                Some(&cursor.requested_model),
                Some(&cursor.auth_snapshot),
                cursor.client_session_affinity.as_ref(),
                cursor.required_capabilities.as_ref(),
                cursor.routing_policy.as_ref(),
                cursor.sticky_session_token.as_deref(),
                cursor.request_auth_channel.as_deref(),
                cursor.resolution_mode,
            )
            .await
        }
    }
}

async fn resolve_candidate_page_snapshot(
    app: AppState,
    page_candidates: Vec<SchedulerMinimalCandidateSelectionCandidate>,
    client_api_format: String,
    requested_model: String,
    auth_snapshot: GatewayAuthApiKeySnapshot,
    client_session_affinity: Option<ClientSessionAffinity>,
    required_capabilities: Option<Value>,
    routing_policy: Option<ResolvedRoutingPolicy>,
    request_auth_channel: Option<String>,
    resolution_mode: LocalCandidateResolutionMode,
) -> Result<Option<Arc<CandidateResolvedPageSnapshot>>, GatewayError> {
    let state = PlannerAppState::new(&app);
    let (candidates, resolved_skipped) = resolve_and_rank_logical_local_execution_candidates(
        state,
        page_candidates,
        &client_api_format,
        Some(&requested_model),
        Some(&auth_snapshot),
        client_session_affinity.as_ref(),
        required_capabilities.as_ref(),
        routing_policy.as_ref(),
        None,
        request_auth_channel.as_deref(),
        resolution_mode,
    )
    .await;
    Ok(Some(Arc::new(CandidateResolvedPageSnapshot {
        candidates,
        resolved_skipped,
    })))
}

fn should_cache_resolved_candidate_page(cursor: &RequestedModelAttemptPageCursor<'_>) -> bool {
    cursor.sticky_session_token.is_none()
        && cursor
            .page_cursor
            .should_cache_current_priority_resolved_page()
}

fn should_persist_available_local_candidate(_eligible: &EligibleLocalExecutionCandidate) -> bool {
    true
}

fn should_persist_skipped_local_candidate(_candidate: &SkippedLocalExecutionCandidate) -> bool {
    true
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) async fn persist_available_local_execution_candidates<F>(
    state: PlannerAppState<'_>,
    trace_id: &str,
    user_id: &str,
    api_key_id: &str,
    required_capabilities: Option<&Value>,
    candidates: Vec<EligibleLocalExecutionCandidate>,
    error_context: &'static str,
    build_extra_data: F,
) -> Vec<LocalExecutionCandidateAttempt>
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync,
{
    let port = GatewayAvailableCandidatePersistencePort {
        state,
        trace_id,
        user_id,
        api_key_id,
        required_capabilities,
        error_context,
        created_at: current_unix_ms(),
        build_extra_data,
    };
    match run_ai_available_candidate_persistence(&port, candidates).await {
        Ok(attempts) => attempts,
        Err(error) => match error {},
    }
}

#[allow(clippy::too_many_arguments)]
async fn materialize_logical_local_execution_candidate_attempts<F>(
    state: PlannerAppState<'_>,
    trace_id: &str,
    context: LocalAvailableCandidatePersistenceContext<'_>,
    _record_runtime_miss_diagnostic: bool,
    candidates: Vec<EligibleLocalExecutionCandidate>,
    routing_policy: Option<&ResolvedRoutingPolicy>,
    client_api_format: &str,
    _sticky_session_token: Option<&str>,
    _requested_model: Option<&str>,
    _request_auth_channel: Option<&str>,
    build_extra_data: &F,
) -> Vec<LocalExecutionCandidateAttempt>
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync,
{
    let mut attempts = Vec::new();
    for (candidate_index, candidate) in candidates.into_iter().enumerate() {
        let candidate_index = u32::try_from(candidate_index).unwrap_or(u32::MAX);
        attempts.extend(
            persist_available_local_execution_candidate_at_index(
                state,
                trace_id,
                context,
                candidate,
                candidate_index,
                routing_policy,
                client_api_format,
                build_extra_data,
            )
            .await,
        );
    }
    attempts
}

async fn persist_available_local_execution_candidate_at_index<F>(
    state: PlannerAppState<'_>,
    trace_id: &str,
    context: LocalAvailableCandidatePersistenceContext<'_>,
    candidate: EligibleLocalExecutionCandidate,
    candidate_index: u32,
    routing_policy: Option<&ResolvedRoutingPolicy>,
    client_api_format: &str,
    build_extra_data: &F,
) -> Vec<LocalExecutionCandidateAttempt>
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync,
{
    // Exactly one attempt is materialized per candidate; same-key retries are
    // derived lazily by the attempt loop after a failure.
    let extra_data = ai_candidate_extra_data_with_ranking(
        available_candidate_base_extra_data_with_dispatch_ref(&candidate, build_extra_data),
        candidate.ranking.as_ref(),
    );
    let extra_data = attach_routing_trace_to_extra_data(
        routing_policy,
        client_api_format,
        &candidate.candidate,
        candidate.ranking.as_ref(),
        None,
        Some(candidate_index),
        extra_data,
    );
    let retry_index = 0;
    let generated_candidate_id = Uuid::new_v4().to_string();
    let candidate_id = if should_persist_available_local_candidate(&candidate) {
        state
            .persist_available_local_candidate(
                LocalCandidatePersistenceInput {
                    trace_id,
                    user_id: context.user_id,
                    api_key_id: context.api_key_id,
                    candidate: &candidate.candidate,
                    candidate_index,
                    retry_index,
                    candidate_id: generated_candidate_id.as_str(),
                    required_capabilities: context.required_capabilities,
                    extra_data,
                    error_context: context.error_context,
                },
                current_unix_ms(),
            )
            .await
    } else {
        generated_candidate_id
    };

    vec![LocalExecutionCandidateAttempt {
        eligible: candidate,
        candidate_index,
        retry_index,
        candidate_id,
    }]
}

#[cfg(test)]
fn available_candidate_extra_data_with_dispatch_ref<F>(
    candidate: &EligibleLocalExecutionCandidate,
    build_extra_data: &F,
) -> Option<Value>
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync,
{
    ai_candidate_extra_data_with_ranking(
        available_candidate_base_extra_data_with_dispatch_ref(candidate, build_extra_data),
        candidate.ranking.as_ref(),
    )
}

fn available_candidate_base_extra_data_with_dispatch_ref<F>(
    candidate: &EligibleLocalExecutionCandidate,
    build_extra_data: &F,
) -> Option<Value>
where
    F: Fn(&EligibleLocalExecutionCandidate) -> Option<Value> + Send + Sync,
{
    let dispatch_ref = serde_json::to_value(dispatch_ref_for_local_candidate(candidate)).ok()?;
    let mut object = match build_extra_data(candidate) {
        Some(Value::Object(object)) => object,
        Some(value) => {
            let mut object = serde_json::Map::new();
            object.insert("extra".to_string(), value);
            object
        }
        None => serde_json::Map::new(),
    };
    object.insert("dispatch_ref".to_string(), dispatch_ref);
    Some(Value::Object(object))
}

fn attach_routing_trace_to_skipped_candidates(
    routing_policy: Option<&ResolvedRoutingPolicy>,
    client_api_format: &str,
    starting_candidate_index: u32,
    skipped_candidates: Vec<SkippedLocalExecutionCandidate>,
) -> Vec<SkippedLocalExecutionCandidate> {
    skipped_candidates
        .into_iter()
        .enumerate()
        .map(|(offset, skipped)| {
            let selected_order =
                starting_candidate_index.saturating_add(u32::try_from(offset).unwrap_or(u32::MAX));
            attach_routing_trace_to_skipped_candidate(
                routing_policy,
                client_api_format,
                selected_order,
                skipped,
            )
        })
        .collect()
}

fn attach_routing_trace_to_skipped_candidate(
    routing_policy: Option<&ResolvedRoutingPolicy>,
    client_api_format: &str,
    selected_order: u32,
    mut skipped_candidate: SkippedLocalExecutionCandidate,
) -> SkippedLocalExecutionCandidate {
    skipped_candidate.extra_data = attach_routing_trace_to_extra_data(
        routing_policy,
        client_api_format,
        &skipped_candidate.candidate,
        skipped_candidate.ranking.as_ref(),
        Some(skipped_candidate.skip_reason),
        Some(selected_order),
        skipped_candidate.extra_data,
    );
    skipped_candidate
}

#[allow(clippy::too_many_arguments)]
fn attach_routing_trace_to_extra_data(
    routing_policy: Option<&ResolvedRoutingPolicy>,
    client_api_format: &str,
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
    ranking: Option<&SchedulerRankingOutcome>,
    skip_reason: Option<&'static str>,
    selected_order: Option<u32>,
    extra_data: Option<Value>,
) -> Option<Value> {
    let Some(policy) = routing_policy else {
        return extra_data;
    };
    let routing_trace = routing_trace_for_candidate(
        policy,
        client_api_format,
        candidate,
        ranking,
        skip_reason,
        selected_order,
    );
    Some(merge_routing_trace_into_extra_data(
        extra_data,
        routing_trace,
    ))
}

fn merge_routing_trace_into_extra_data(
    extra_data: Option<Value>,
    routing_trace: RoutingDecisionTrace,
) -> Value {
    let mut object = match extra_data {
        Some(Value::Object(object)) => object,
        Some(value) => {
            let mut object = serde_json::Map::new();
            object.insert("extra".to_string(), value);
            object
        }
        None => serde_json::Map::new(),
    };
    object.insert(
        "routing_trace".to_string(),
        serde_json::json!(routing_trace),
    );
    Value::Object(object)
}

fn routing_trace_for_candidate(
    policy: &ResolvedRoutingPolicy,
    client_api_format: &str,
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
    ranking: Option<&SchedulerRankingOutcome>,
    skip_reason: Option<&'static str>,
    selected_order: Option<u32>,
) -> RoutingDecisionTrace {
    let candidate_kind = CandidateKind::Provider;
    let mut trace = crate::routing::build_routing_trace_seed(policy, client_api_format);
    trace.global_candidates.push(RoutingCandidateTrace {
        candidate_kind,
        provider_id: candidate.provider_id.clone(),
        endpoint_id: candidate.endpoint_id.clone(),
        model_id: candidate.model_id.clone(),
        key_id: Some(candidate.key_id.clone()),
        ranking_vector: rank_vector_for_candidate(
            &policy.ranking_overlay,
            &RoutingCandidateFacts {
                candidate_kind,
                provider_id: candidate.provider_id.clone(),
                endpoint_id: candidate.endpoint_id.clone(),
                model_id: candidate.model_id.clone(),
                key_id: Some(candidate.key_id.clone()),
                api_format: Some(candidate.endpoint_api_format.clone()),
                provider_priority: candidate.provider_priority,
                key_priority: candidate
                    .key_global_priority_for_format
                    .unwrap_or(candidate.key_internal_priority),
            },
        ),
        skip_reason: skip_reason.map(str::to_string),
        selected_order,
    });
    if let Some(ranking) = ranking {
        trace.runtime_facts.cache_affinity_hit = ranking.promoted_by == Some("cached_affinity");
    }
    trace
}

fn dispatch_sequence_from_attempts(
    attempts: Vec<LocalExecutionCandidateAttempt>,
) -> DispatchSequence<LocalExecutionCandidateAttempt> {
    DispatchSequence::new(
        attempts
            .into_iter()
            .map(|attempt| DispatchSequenceItem {
                candidate_index: attempt.candidate_index,
                retry_index: attempt.retry_index,
                candidate: attempt,
                mark: aether_dispatch_core::DispatchSequenceMark::Pending,
            })
            .collect(),
    )
}

fn next_attempt_from_dispatch_sequence(
    sequence: &mut DispatchSequence<LocalExecutionCandidateAttempt>,
) -> Option<LocalExecutionCandidateAttempt> {
    let attempt = sequence.next()?.candidate.clone();
    let _ = sequence.mark_succeeded();
    Some(attempt)
}

fn dispatch_sequence_candidate_is_skipped(
    sequence: &DispatchSequence<LocalExecutionCandidateAttempt>,
    skipped_provider_ids: &BTreeSet<String>,
    skipped_endpoint_ids: &BTreeSet<String>,
    skipped_credential_ids: &BTreeSet<String>,
) -> bool {
    sequence.peek_current().is_some_and(|item| {
        candidate_is_skipped(
            &item.candidate.eligible,
            skipped_provider_ids,
            skipped_endpoint_ids,
            skipped_credential_ids,
        )
    })
}

fn candidate_is_skipped(
    candidate: &EligibleLocalExecutionCandidate,
    skipped_provider_ids: &BTreeSet<String>,
    skipped_endpoint_ids: &BTreeSet<String>,
    skipped_credential_ids: &BTreeSet<String>,
) -> bool {
    skipped_provider_ids.contains(&candidate.candidate.provider_id)
        || skipped_endpoint_ids.contains(&candidate.candidate.endpoint_id)
        || skipped_credential_ids.contains(&candidate.candidate.key_id)
}

fn dispatch_sequence_exhausted(
    sequence: &mut DispatchSequence<LocalExecutionCandidateAttempt>,
) -> bool {
    sequence.next().is_none()
}

fn build_unpersisted_local_execution_candidate_attempts(
    candidate: EligibleLocalExecutionCandidate,
    candidate_index: u32,
) -> VecDeque<LocalExecutionCandidateAttempt> {
    // One attempt per candidate; same-key retries are derived lazily by the
    // attempt loop after a failure.
    let retry_index = 0;
    VecDeque::from([LocalExecutionCandidateAttempt {
        eligible: candidate,
        candidate_index,
        retry_index,
        candidate_id: Uuid::new_v4().to_string(),
    }])
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn persist_skipped_local_execution_candidate(
    state: &AppState,
    trace_id: &str,
    user_id: &str,
    api_key_id: &str,
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
    candidate_index: u32,
    candidate_id: &str,
    required_capabilities: Option<&Value>,
    skip_reason: &'static str,
    extra_data: Option<Value>,
    error_context: &'static str,
    record_runtime_miss_diagnostic: bool,
) {
    if record_runtime_miss_diagnostic {
        record_local_runtime_candidate_skip_reason(state, trace_id, skip_reason);
    }

    PlannerAppState::new(state)
        .persist_skipped_local_candidate(
            LocalCandidatePersistenceInput {
                trace_id,
                user_id,
                api_key_id,
                candidate,
                candidate_index,
                retry_index: 0,
                candidate_id,
                required_capabilities,
                extra_data,
                error_context,
            },
            skip_reason,
            current_unix_ms(),
        )
        .await;
}

pub(crate) async fn mark_skipped_local_execution_candidate(
    state: &AppState,
    trace_id: &str,
    context: LocalSkippedCandidatePersistenceContext<'_>,
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
    candidate_index: u32,
    candidate_id: &str,
    skip_reason: &'static str,
) {
    persist_skipped_local_execution_candidate(
        state,
        trace_id,
        context.user_id,
        context.api_key_id,
        candidate,
        candidate_index,
        candidate_id,
        context.required_capabilities,
        skip_reason,
        None,
        context.error_context,
        context.record_runtime_miss_diagnostic,
    )
    .await;
}

pub(crate) async fn mark_skipped_local_execution_candidate_with_extra_data(
    state: &AppState,
    trace_id: &str,
    context: LocalSkippedCandidatePersistenceContext<'_>,
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
    candidate_index: u32,
    candidate_id: &str,
    skip_reason: &'static str,
    extra_data: Option<Value>,
) {
    persist_skipped_local_execution_candidate(
        state,
        trace_id,
        context.user_id,
        context.api_key_id,
        candidate,
        candidate_index,
        candidate_id,
        context.required_capabilities,
        skip_reason,
        extra_data,
        context.error_context,
        context.record_runtime_miss_diagnostic,
    )
    .await;
}

pub(crate) async fn mark_skipped_local_execution_candidate_with_failure_diagnostic(
    state: &AppState,
    trace_id: &str,
    context: LocalSkippedCandidatePersistenceContext<'_>,
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
    candidate_index: u32,
    candidate_id: &str,
    skip_reason: &'static str,
    diagnostic: CandidateFailureDiagnostic,
) {
    mark_skipped_local_execution_candidate_with_extra_data(
        state,
        trace_id,
        context,
        candidate,
        candidate_index,
        candidate_id,
        skip_reason,
        Some(diagnostic.to_extra_data()),
    )
    .await;
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn persist_skipped_local_execution_candidates(
    state: &AppState,
    trace_id: &str,
    user_id: &str,
    api_key_id: &str,
    required_capabilities: Option<&Value>,
    starting_candidate_index: u32,
    skipped_candidates: Vec<SkippedLocalExecutionCandidate>,
    error_context: &'static str,
    record_runtime_miss_diagnostic: bool,
) {
    let port = GatewaySkippedCandidatePersistencePort {
        state,
        trace_id,
        user_id,
        api_key_id,
        required_capabilities,
        error_context,
        record_runtime_miss_diagnostic,
    };

    match run_ai_skipped_candidate_persistence(&port, starting_candidate_index, skipped_candidates)
        .await
    {
        Ok(()) => {}
        Err(error) => match error {},
    }
}

pub(crate) async fn persist_skipped_local_execution_candidates_with_context(
    state: &AppState,
    trace_id: &str,
    context: LocalSkippedCandidatePersistenceContext<'_>,
    starting_candidate_index: u32,
    skipped_candidates: Vec<SkippedLocalExecutionCandidate>,
) {
    persist_skipped_local_execution_candidates(
        state,
        trace_id,
        context.user_id,
        context.api_key_id,
        context.required_capabilities,
        starting_candidate_index,
        skipped_candidates,
        context.error_context,
        context.record_runtime_miss_diagnostic,
    )
    .await;
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;

    use aether_contracts::rfc3339_utc;
    use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
    use aether_data_contracts::repository::candidates::RequestCandidateStatus;
    use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
    use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
    use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use aether_provider_transport::snapshot::{
        GatewayProviderTransportEndpoint, GatewayProviderTransportKey,
        GatewayProviderTransportProvider,
    };
    use aether_scheduler_core::{
        build_scheduler_affinity_cache_key_for_api_key_id, request_candidate_instant,
        SchedulerMinimalCandidateSelectionCandidate, SchedulerPriorityMode, SchedulerRankingMode,
        SchedulerRankingOutcome,
    };
    use serde_json::json;

    use super::*;
    use aether_gateway_data::GatewayDataState;

    use crate::orchestration::LocalExecutionCandidateMetadata;
    use aether_scheduler_core::SCHEDULER_AFFINITY_TTL;

    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0).expect("valid test instant")
    }

    fn sample_candidate(key_id: &str) -> SchedulerMinimalCandidateSelectionCandidate {
        SchedulerMinimalCandidateSelectionCandidate {
            provider_id: "provider-1".to_string(),
            provider_name: "provider-1".to_string(),
            provider_type: "codex".to_string(),
            provider_priority: 10,
            endpoint_id: "endpoint-1".to_string(),
            endpoint_api_format: "openai:chat".to_string(),
            key_id: key_id.to_string(),
            key_name: key_id.to_string(),
            key_auth_type: "api_key".to_string(),
            key_internal_priority: 10,
            key_global_priority_for_format: Some(10),
            key_capabilities: None,
            model_id: "model-1".to_string(),
            global_model_id: "global-model-1".to_string(),
            global_model_name: "gpt-5".to_string(),
            selected_provider_model_name: "gpt-5".to_string(),
            supports_streaming: true,
            mapping_matched_model: None,
        }
    }

    fn sample_transport(key_id: &str) -> Arc<crate::ai_serving::GatewayProviderTransportSnapshot> {
        Arc::new(crate::ai_serving::GatewayProviderTransportSnapshot {
            provider: GatewayProviderTransportProvider {
                id: "provider-1".to_string(),
                name: "provider-1".to_string(),
                provider_type: "codex".to_string(),
                website: None,
                is_active: true,
                keep_priority_on_conversion: false,
                enable_format_conversion: false,
                concurrent_limit: None,
                max_retries: None,
                proxy: None,
                request_timeout_secs: None,
                stream_first_byte_timeout_secs: None,
                config: None,
            },
            endpoint: GatewayProviderTransportEndpoint {
                id: "endpoint-1".to_string(),
                provider_id: "provider-1".to_string(),
                api_format: "openai:chat".to_string(),
                api_family: Some("openai".to_string()),
                endpoint_kind: Some("chat".to_string()),
                is_active: true,
                base_url: "https://example.com".to_string(),
                header_rules: None,
                body_rules: None,
                max_retries: None,
                custom_path: None,
                config: None,
                format_acceptance_config: None,
                proxy: None,
            },
            key: GatewayProviderTransportKey {
                id: key_id.to_string(),
                provider_id: "provider-1".to_string(),
                name: key_id.to_string(),
                auth_type: "api_key".to_string(),
                is_active: true,
                api_formats: Some(vec!["openai:chat".to_string()]),
                auth_type_by_format: None,
                allow_auth_channel_mismatch_formats: None,

                allowed_models: None,
                capabilities: None,
                rate_multipliers: None,
                global_priority_by_format: None,
                expires_at_unix_secs: None,
                proxy: None,
                fingerprint: None,
                upstream_metadata: None,
                decrypted_api_key: "secret".to_string(),
                decrypted_auth_config: None,
            },
        })
    }

    fn sample_eligible(key_id: &str) -> EligibleLocalExecutionCandidate {
        EligibleLocalExecutionCandidate {
            candidate: sample_candidate(key_id),
            transport: sample_transport(key_id),
            provider_api_format: "openai:chat".to_string(),
            orchestration: LocalExecutionCandidateMetadata {
                candidate_group_id: None,
                scheduler_affinity_epoch: None,
                // These tests cover persistence shape, not same-key retries.
                sticky_key_attempts: Some(1),
            },
            ranking: None,
        }
    }

    fn sample_auth_snapshot() -> GatewayAuthApiKeySnapshot {
        GatewayAuthApiKeySnapshot::from_stored(
            StoredAuthApiKeySnapshot::new(
                "user-1".to_string(),
                "alice".to_string(),
                Some("alice@example.com".to_string()),
                "user".to_string(),
                "local".to_string(),
                true,
                false,
                None,
                None,
                None,
                "api-key-1".to_string(),
                Some("default".to_string()),
                true,
                false,
                false,
                Some(60),
                Some(5),
                Some(ts(4_102_444_800)),
                None,
                None,
                None,
            )
            .expect("stored auth snapshot should build"),
            0,
        )
    }

    fn no_extra_data(_: &EligibleLocalExecutionCandidate) -> Option<Value> {
        None
    }

    fn identity_skipped_candidate(
        candidate: SkippedLocalExecutionCandidate,
    ) -> SkippedLocalExecutionCandidate {
        candidate
    }

    #[tokio::test]
    async fn auth_concurrency_wait_paged_scan_retries_once_at_original_deadline() {
        let now = current_unix_ms();
        let active = serde_json::from_value(json!({
            "id": "active-candidate",
            "request_id": "active-request",
            "api_key_id": "api-key-1",
            "candidate_index": 0,
            "retry_index": 0,
            "status": "pending",
            "is_cached": false,
            "created_at": rfc3339_utc(request_candidate_instant(now)),
            "started_at": rfc3339_utc(request_candidate_instant(now))
        }))
        .expect("active candidate should build");
        let repository = Arc::new(InMemoryRequestCandidateRepository::seed([active]));
        let app = AppState::new()
            .expect("state should build")
            .with_data_state_for_tests(
                GatewayDataState::with_request_candidate_repository_for_tests(repository),
            );
        let mut auth_snapshot = sample_auth_snapshot();
        auth_snapshot.api_key_concurrent_limit = Some(1);
        let page_cursor = LocalCandidatePreselectionPageCursor::new(
            PlannerAppState::new(&app),
            &crate::system_features::ModelDirectivePolicySnapshot::default(),
            "openai:chat",
            "gpt-5",
            None,
            true,
            None,
            &auth_snapshot,
            None,
            None,
            None,
            false,
            LocalCandidatePreselectionKeyMode::ProviderEndpointKeyModel,
            true,
            Some("trace-auth-wait"),
        )
        .await;
        let mut cursor = RequestedModelAttemptPageCursor {
            state: PlannerAppState::new(&app),
            trace_id: "trace-auth-wait".to_string(),
            client_api_format: "openai:chat".to_string(),
            requested_model: "gpt-5".to_string(),
            auth_snapshot,
            client_session_affinity: None,
            required_capabilities: None,
            routing_policy: None,
            sticky_session_token: None,
            request_auth_channel: None,
            skipped_user_id: "user-1".to_string(),
            skipped_api_key_id: "api-key-1".to_string(),
            skipped_required_capabilities: None,
            skipped_error_context: "test auth wait",
            record_runtime_miss_diagnostic: false,
            resolution_mode: LocalCandidateResolutionMode::Standard,
            decorate_skipped_candidate: Arc::new(identity_skipped_candidate),
            page_cursor,
            pending_items: VecDeque::new(),
            skipped_provider_ids: BTreeSet::new(),
            skipped_endpoint_ids: BTreeSet::new(),
            skipped_credential_ids: BTreeSet::new(),
            candidate_count: 0,
            next_candidate_index: 0,
            remembered_affinity: false,
            scheduler_cache_affinity_enabled: false,
            auth_api_key_concurrency_wait_deadline: None,
            deferred_error: None,
        };

        let started = Instant::now();
        let mut scan_restarts = 0;
        while cursor
            .wait_for_auth_api_key_concurrency_retry()
            .await
            .expect("auth wait should succeed")
        {
            scan_restarts += 1;
        }
        assert_eq!(
            scan_restarts, 1,
            "blocked polls must not restart page scans"
        );
        assert!(started.elapsed() >= AUTH_API_KEY_CONCURRENCY_WAIT_BUDGET);
        let original_deadline = cursor.auth_api_key_concurrency_wait_deadline;
        assert!(!cursor
            .wait_for_auth_api_key_concurrency_retry()
            .await
            .expect("expired auth wait should succeed"));
        assert_eq!(
            cursor.auth_api_key_concurrency_wait_deadline,
            original_deadline
        );
    }

    #[test]
    fn materialization_port_ignores_scheduler_affinity_when_cache_affinity_disabled() {
        let app = AppState::new().expect("state should build");
        let auth_snapshot = sample_auth_snapshot();
        let port = GatewayLocalCandidateMaterializationPort {
            state: PlannerAppState::new(&app),
            trace_id: "trace-affinity-disabled",
            client_api_format: "openai:chat",
            requested_model: Some("gpt-5"),
            auth_snapshot: Some(&auth_snapshot),
            client_session_affinity: None,
            required_capabilities: None,
            routing_policy: None,
            sticky_session_token: None,
            request_auth_channel: None,
            persistence_policy: LocalCandidatePersistencePolicy {
                available: LocalAvailableCandidatePersistenceContext {
                    user_id: "user-1",
                    api_key_id: "api-key-1",
                    required_capabilities: None,
                    error_context: "test available",
                },
                skipped: LocalSkippedCandidatePersistenceContext {
                    user_id: "user-1",
                    api_key_id: "api-key-1",
                    required_capabilities: None,
                    error_context: "test skipped",
                    record_runtime_miss_diagnostic: false,
                },
            },
            resolution_mode: LocalCandidateResolutionMode::Standard,
            scheduler_cache_affinity_enabled: false,
            build_available_extra_data: no_extra_data,
            decorate_skipped_candidate: identity_skipped_candidate,
        };
        let candidate = sample_eligible("key-a");
        let cache_key =
            build_scheduler_affinity_cache_key_for_api_key_id("api-key-1", "openai:chat", "gpt-5")
                .expect("scheduler affinity cache key should build");

        aether_ai_serving::AiCandidateMaterializationPort::remember_first_candidate_affinity(
            &port,
            &[candidate],
        );

        assert!(app
            .read_scheduler_affinity_target(cache_key.as_str(), SCHEDULER_AFFINITY_TTL)
            .is_none());
    }

    #[tokio::test]
    async fn resolved_candidate_page_cache_requires_fixed_order_or_explicit_affinity() {
        let app = AppState::new().expect("state should build");
        let auth_snapshot = sample_auth_snapshot();
        let model_directive_policy =
            crate::system_features::ModelDirectivePolicySnapshot::default();
        let mut page_cursor = LocalCandidatePreselectionPageCursor::new(
            PlannerAppState::new(&app),
            &model_directive_policy,
            "openai:chat",
            "gpt-5",
            None,
            true,
            None,
            &auth_snapshot,
            None,
            None,
            None,
            false,
            LocalCandidatePreselectionKeyMode::ProviderEndpointKeyModel,
            true,
            Some("trace-no-session-affinity"),
        )
        .await;
        page_cursor.mark_priority_page_emitted_for_tests();
        let cursor = RequestedModelAttemptPageCursor {
            state: PlannerAppState::new(&app),
            trace_id: "trace-no-session-affinity".to_string(),
            client_api_format: "openai:chat".to_string(),
            requested_model: "gpt-5".to_string(),
            auth_snapshot: auth_snapshot.clone(),
            client_session_affinity: None,
            required_capabilities: None,
            routing_policy: None,
            sticky_session_token: None,
            request_auth_channel: None,
            skipped_user_id: "user-1".to_string(),
            skipped_api_key_id: "api-key-1".to_string(),
            skipped_required_capabilities: None,
            skipped_error_context: "test skipped",
            record_runtime_miss_diagnostic: false,
            resolution_mode: LocalCandidateResolutionMode::Standard,
            decorate_skipped_candidate: Arc::new(identity_skipped_candidate),
            page_cursor,
            pending_items: VecDeque::new(),
            skipped_provider_ids: BTreeSet::new(),
            skipped_endpoint_ids: BTreeSet::new(),
            skipped_credential_ids: BTreeSet::new(),
            candidate_count: 0,
            next_candidate_index: 0,
            remembered_affinity: false,
            scheduler_cache_affinity_enabled: false,
            auth_api_key_concurrency_wait_deadline: None,
            deferred_error: None,
        };

        assert!(!should_cache_resolved_candidate_page(&cursor));

        let sticky_cursor = RequestedModelAttemptPageCursor {
            sticky_session_token: Some("sticky-token".to_string()),
            ..cursor
        };

        assert!(!should_cache_resolved_candidate_page(&sticky_cursor));

        let mut page_cursor = LocalCandidatePreselectionPageCursor::new(
            PlannerAppState::new(&app),
            &model_directive_policy,
            "openai:chat",
            "gpt-5",
            None,
            true,
            None,
            &auth_snapshot,
            None,
            Some(&ClientSessionAffinity::from_session_key("chat-session-1")),
            None,
            false,
            LocalCandidatePreselectionKeyMode::ProviderEndpointKeyModel,
            true,
            Some("trace-session-affinity"),
        )
        .await;
        page_cursor.mark_priority_page_emitted_for_tests();
        let cursor = RequestedModelAttemptPageCursor {
            client_session_affinity: Some(ClientSessionAffinity::from_session_key(
                "chat-session-1",
            )),
            page_cursor,
            sticky_session_token: None,
            ..sticky_cursor
        };

        assert!(should_cache_resolved_candidate_page(&cursor));

        let fixed_order_app = AppState::new().expect("state should build");
        let fixed_order_policy = ResolvedRoutingPolicy {
            billing_multiplier: 1.0,
            group_name: None,
            group_id: Some("routing-group-fixed-order".to_string()),
            group_version: Some(1),
            selection_source: "test".to_string(),
            requested_model: "gpt-5".to_string(),
            resolved_model: "gpt-5".to_string(),
            priority_mode: aether_routing_core::RoutingSetPriorityMode::Provider,
            scheduling_mode: aether_routing_core::RoutingSchedulingMode::FixedOrder,
            keep_priority_on_conversion: false,
            sticky_key_attempts: aether_routing_core::DEFAULT_STICKY_KEY_ATTEMPTS,
            execution_policy: Default::default(),
            ranking_overlay: Default::default(),
            mutation_plan: Default::default(),
            matched_rules: Vec::new(),
        };
        let mut page_cursor = LocalCandidatePreselectionPageCursor::new(
            PlannerAppState::new(&fixed_order_app),
            &model_directive_policy,
            "openai:chat",
            "gpt-5",
            None,
            true,
            None,
            &auth_snapshot,
            Some(&fixed_order_policy),
            None,
            None,
            false,
            LocalCandidatePreselectionKeyMode::ProviderEndpointKeyModel,
            true,
            Some("trace-fixed-order"),
        )
        .await;
        page_cursor.mark_priority_page_emitted_for_tests();
        let cursor = RequestedModelAttemptPageCursor {
            state: PlannerAppState::new(&fixed_order_app),
            trace_id: "trace-fixed-order".to_string(),
            client_api_format: "openai:chat".to_string(),
            requested_model: "gpt-5".to_string(),
            auth_snapshot,
            client_session_affinity: None,
            required_capabilities: None,
            routing_policy: Some(fixed_order_policy),
            sticky_session_token: None,
            request_auth_channel: None,
            skipped_user_id: "user-1".to_string(),
            skipped_api_key_id: "api-key-1".to_string(),
            skipped_required_capabilities: None,
            skipped_error_context: "test skipped",
            record_runtime_miss_diagnostic: false,
            resolution_mode: LocalCandidateResolutionMode::Standard,
            decorate_skipped_candidate: Arc::new(identity_skipped_candidate),
            page_cursor,
            pending_items: VecDeque::new(),
            skipped_provider_ids: BTreeSet::new(),
            skipped_endpoint_ids: BTreeSet::new(),
            skipped_credential_ids: BTreeSet::new(),
            candidate_count: 0,
            next_candidate_index: 0,
            remembered_affinity: false,
            scheduler_cache_affinity_enabled: false,
            auth_api_key_concurrency_wait_deadline: None,
            deferred_error: None,
        };

        assert!(should_cache_resolved_candidate_page(&cursor));
    }

    #[tokio::test]
    async fn available_candidates_persist_ranking_metadata_in_extra_data() {
        let repository = Arc::new(InMemoryRequestCandidateRepository::default());
        let app = AppState::new()
            .expect("state should build")
            .with_data_state_for_tests(
                GatewayDataState::with_request_candidate_repository_for_tests(Arc::clone(
                    &repository,
                )),
            )
            .without_request_candidate_queue_for_tests();
        let mut eligible = sample_eligible("ranked-key");
        eligible.ranking = Some(SchedulerRankingOutcome {
            original_index: 1,
            ranking_index: 0,
            priority_mode: SchedulerPriorityMode::Provider,
            ranking_mode: SchedulerRankingMode::CacheAffinity,
            priority_slot: 7,
            promoted_by: Some("cached_affinity"),
            demoted_by: Some("cross_format"),
        });

        persist_available_local_execution_candidates(
            PlannerAppState::new(&app),
            "trace-ranking-extra-data",
            "user-1",
            "api-key-1",
            None,
            vec![eligible],
            "persist should not fail",
            |_| Some(json!({ "existing": "value" })),
        )
        .await;

        let stored = app
            .read_request_candidates_by_request_id("trace-ranking-extra-data")
            .await
            .expect("request candidates should read");
        assert_eq!(stored.len(), 1);
        let extra_data = stored[0]
            .extra_data
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .expect("ranking metadata should persist as object extra data");
        assert!(extra_data.get("existing").is_none());
        assert_eq!(
            extra_data.get("ranking_mode"),
            Some(&json!("CacheAffinity"))
        );
        assert_eq!(extra_data.get("priority_mode"), Some(&json!("Provider")));
        assert_eq!(extra_data.get("ranking_index"), Some(&json!(0)));
        assert_eq!(extra_data.get("priority_slot"), Some(&json!(7)));
        assert_eq!(
            extra_data.get("promoted_by"),
            Some(&json!("cached_affinity"))
        );
        assert_eq!(extra_data.get("demoted_by"), Some(&json!("cross_format")));
        assert!(extra_data.get("dispatch_ref").is_none());
    }

    #[tokio::test]
    async fn dynamic_attempt_source_does_not_drain_unexecuted_single_keys() {
        let mut source = LocalExecutionCandidateAttemptSource {
            items: VecDeque::from([LocalExecutionCandidateAttemptSourceItem::Static {
                attempts: dispatch_sequence_from_attempts(
                    build_unpersisted_local_execution_candidate_attempts(
                        sample_eligible("normal-key"),
                        0,
                    )
                    .into(),
                ),
            }]),
            skipped_provider_ids: BTreeSet::new(),
            skipped_endpoint_ids: BTreeSet::new(),
            skipped_credential_ids: BTreeSet::new(),
        };

        let first = source
            .next_attempt()
            .await
            .expect("first attempt read should succeed")
            .expect("first attempt should be available");
        assert_eq!(first.eligible.candidate.key_id, "normal-key");

        let remaining = source.drain_static_attempts();
        assert!(remaining.is_empty());
        assert!(source
            .next_attempt()
            .await
            .expect("remaining attempt read should succeed")
            .is_none());
    }

    #[tokio::test]
    async fn dynamic_attempt_source_skips_credentials_and_endpoints_across_static_candidates() {
        let key_a = sample_eligible("key-a");
        let key_b = sample_eligible("key-b");
        let mut key_c = sample_eligible("key-c");
        key_c.candidate.endpoint_id = "endpoint-2".to_string();
        Arc::make_mut(&mut key_c.transport).endpoint.id = "endpoint-2".to_string();

        let static_item =
            |candidate, candidate_index| LocalExecutionCandidateAttemptSourceItem::Static {
                attempts: dispatch_sequence_from_attempts(
                    build_unpersisted_local_execution_candidate_attempts(
                        candidate,
                        candidate_index,
                    )
                    .into(),
                ),
            };
        let mut source = LocalExecutionCandidateAttemptSource {
            items: VecDeque::from([
                static_item(key_a, 0),
                static_item(key_b, 1),
                static_item(key_c, 2),
            ]),
            skipped_provider_ids: BTreeSet::new(),
            skipped_endpoint_ids: BTreeSet::new(),
            skipped_credential_ids: BTreeSet::new(),
        };

        source.skip_credential("key-a");
        let key_b_attempt = source
            .next_attempt()
            .await
            .expect("candidate source should succeed")
            .expect("a different credential should remain");
        assert_eq!(key_b_attempt.eligible.candidate.key_id, "key-b");

        source.skip_endpoint("endpoint-1");
        let endpoint_2_attempt = source
            .next_attempt()
            .await
            .expect("candidate source should succeed")
            .expect("a different endpoint should remain");
        assert_eq!(endpoint_2_attempt.eligible.candidate.key_id, "key-c");
        assert_eq!(
            endpoint_2_attempt.eligible.candidate.endpoint_id,
            "endpoint-2"
        );
    }
}
