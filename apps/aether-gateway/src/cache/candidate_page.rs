//! Candidate-page cache: the keys and metrics live in `aether-gateway-cache`.
//!
//! What stays here is the snapshot shape. It names
//! `EligibleLocalExecutionCandidate` / `SkippedLocalExecutionCandidate`, which are
//! the gateway's own planner types, so the cache cannot own them without owning
//! the planner too.

pub(crate) use aether_gateway_cache::candidate_page::*;

use std::sync::Arc;

use aether_ai_serving::AiCandidatePreselectionOutcome;
use aether_scheduler_core::SchedulerMinimalCandidateSelectionCandidate;

use crate::ai_serving::{EligibleLocalExecutionCandidate, SkippedLocalExecutionCandidate};

impl aether_cache::CacheWeight for CandidateResolvedPageSnapshot {
    fn cache_weight(&self) -> usize {
        // Each record owns its strings and its orchestration metadata; the
        // transport snapshot behind its Arc belongs to another cache.
        aether_cache::vec_weight(&self.candidates, aether_cache::CacheWeight::cache_weight)
            + aether_cache::vec_weight(
                &self.resolved_skipped,
                aether_cache::CacheWeight::cache_weight,
            )
    }
}

pub(crate) type CandidatePageSnapshot = AiCandidatePreselectionOutcome<
    SchedulerMinimalCandidateSelectionCandidate,
    SkippedLocalExecutionCandidate,
>;

pub(crate) type CandidatePageCache =
    super::ValueCache<CandidatePageCacheKey, Arc<CandidatePageSnapshot>>;

#[derive(Debug, Clone)]
pub(crate) struct CandidateResolvedPageSnapshot {
    pub(crate) candidates: Vec<EligibleLocalExecutionCandidate>,
    pub(crate) resolved_skipped: Vec<SkippedLocalExecutionCandidate>,
}

pub(crate) type CandidateResolvedPageCache =
    super::ValueCache<CandidateResolvedPageCacheKey, Arc<CandidateResolvedPageSnapshot>>;
