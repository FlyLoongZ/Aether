use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::ResolvedAuthApiKeySnapshot;

use crate::candidate_runtime::row_selection::{
    enumerate_minimal_candidate_selection_with_required_capabilities_for_request_operation,
    MinimalCandidateSelectionRowSource,
};
use crate::SchedulerMinimalCandidateSelectionCandidate;

pub async fn enumerate_scheduler_candidates(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    api_format: &str,
    global_model_name: &str,
    require_streaming: bool,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    enable_model_directives: bool,
    request_operation: Option<&str>,
) -> Result<Vec<SchedulerMinimalCandidateSelectionCandidate>, ContractError> {
    enumerate_minimal_candidate_selection_with_required_capabilities_for_request_operation(
        selection_row_source,
        api_format,
        global_model_name,
        require_streaming,
        auth_snapshot,
        required_capabilities,
        enable_model_directives,
        request_operation,
    )
    .await
}
