use std::cmp::Ordering;

use crate::SchedulerPriorityMode;

use super::types::SchedulerRankableCandidate;

pub(super) fn candidate_priority_slot(
    candidate: &SchedulerRankableCandidate,
    _priority_mode: SchedulerPriorityMode,
) -> i32 {
    candidate.provider_priority
}

pub(super) fn compare_candidate_priority_slot(
    left: &SchedulerRankableCandidate,
    right: &SchedulerRankableCandidate,
    _priority_mode: SchedulerPriorityMode,
) -> Ordering {
    left.provider_priority
        .cmp(&right.provider_priority)
        .then(left.key_internal_priority.cmp(&right.key_internal_priority))
}
