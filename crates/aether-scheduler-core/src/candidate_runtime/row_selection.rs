//! The row-source port the scheduler reads candidate rows through, plus the
//! global-model-name and requested-model readers built on top of it.
//!
//! This lived in `aether-gateway-data` until the candidate scheduler moved into
//! this crate. The only thing it ever needed from the data layer was the port
//! itself — a read of a format's rows — so the port and its readers follow the
//! scheduler. The data layer keeps the implementation for
//! `GatewayDataState`; the error type is [`ContractError`], which both crates
//! already speak.

use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::ResolvedAuthApiKeySnapshot;
use aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow;
use async_trait::async_trait;
use std::collections::BTreeSet;
use std::sync::Arc;

use crate::{
    auth_constraints_allow_api_format, auth_constraints_allow_model,
    auth_constraints_allow_provider, collect_global_model_names_for_required_capability,
    enumerate_minimal_candidate_selection_with_model_directives, normalize_api_format,
    resolve_requested_global_model_name_with_reserved_global_model,
    row_supports_requested_model_with_model_directives_and_request_operation,
    EnumerateMinimalCandidateSelectionInput, SchedulerAuthConstraints,
    SchedulerMinimalCandidateSelectionCandidate,
};

#[async_trait]
pub trait MinimalCandidateSelectionRowSource {
    async fn read_minimal_candidate_selection_rows_for_api_format(
        &self,
        api_format: &str,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, ContractError>;

    /// One immutable version of a format's rows, for a caller that pages
    /// through it. See
    /// [`aether_data_contracts::repository::candidate_selection::MinimalCandidateSelectionReadRepository::pin_api_format_rows`]
    /// for why paging needs it; the sources without a snapshot answer by
    /// reading the format once.
    async fn pin_minimal_candidate_selection_rows_for_api_format(
        &self,
        api_format: &str,
    ) -> Result<Arc<Vec<StoredMinimalCandidateSelectionRow>>, ContractError> {
        Ok(Arc::new(
            self.read_minimal_candidate_selection_rows_for_api_format(api_format)
                .await?,
        ))
    }

    /// Returns the canonical global model name when `model_name` is one, so the
    /// caller can keep provider-side aliases out of a request that names a
    /// global model. Sources without a global model reader answer `None`, which
    /// leaves matching unrestricted.
    async fn read_reserved_global_model_name(
        &self,
        _model_name: &str,
    ) -> Result<Option<String>, ContractError> {
        Ok(None)
    }
}

/// Resolves the reserved global model name for `routing_model`.
///
/// Rows already in hand answer the question whenever one of them is bound to a
/// global model of that exact name; otherwise the source is asked for a lookup.
pub async fn resolve_reserved_global_model_name(
    source: &(impl MinimalCandidateSelectionRowSource + Sync),
    rows: &[StoredMinimalCandidateSelectionRow],
    routing_model: &str,
) -> Result<Option<String>, ContractError> {
    if rows
        .iter()
        .any(|row| row.global_model_name == routing_model)
    {
        return Ok(Some(routing_model.to_string()));
    }
    source.read_reserved_global_model_name(routing_model).await
}

/// How many rows one api format may collect before the search for a requested
/// name gives up.
///
/// The unit is deliberately the rows the plan collected — matching the query
/// shape's own predicate, after the alias is known — and not the rows the
/// storage scanned. A storage-side "rows examined" counter cannot be
/// compared across backends (the in-memory repository examines every row, the
/// SQL one examines whatever the index chose), so a budget denominated in it
/// would mean something different depending on which backend answered.

pub const REQUESTED_MODEL_MAX_COLLECTED_ROWS: u32 = 2048;

pub async fn read_requested_model_rows(
    state: &(impl MinimalCandidateSelectionRowSource + Sync),
    api_format: &str,
    requested_model_name: &str,
    enable_model_directives: bool,
    request_operation: Option<&str>,
) -> Result<Option<(String, Vec<StoredMinimalCandidateSelectionRow>)>, ContractError> {
    // Resolve against the complete pinned version before collection: broad
    // global-model mappings must not fill the budget ahead of a higher-rank
    // exact match or rows belonging to the reserved global-model namespace.
    let all_rows = state
        .pin_minimal_candidate_selection_rows_for_api_format(api_format)
        .await?;
    let reserved_global_model_name =
        resolve_reserved_global_model_name(state, &all_rows, requested_model_name).await?;
    let Some(resolved_global_model_name) =
        resolve_requested_global_model_name_with_reserved_global_model(
            &all_rows,
            requested_model_name,
            api_format,
            enable_model_directives,
            request_operation,
            reserved_global_model_name.as_deref(),
        )
    else {
        return Ok(None);
    };

    let mut seen = BTreeSet::new();
    let rows = all_rows
        .iter()
        .filter(|row| row.global_model_name == resolved_global_model_name)
        .filter(|row| {
            row_supports_requested_model_with_model_directives_and_request_operation(
                row,
                requested_model_name,
                api_format,
                enable_model_directives,
                request_operation,
            )
        })
        .take(REQUESTED_MODEL_MAX_COLLECTED_ROWS as usize)
        .filter(|row| {
            seen.insert((
                row.endpoint_id.clone(),
                row.key_id.clone(),
                row.model_id.clone(),
            ))
        })
        .cloned()
        .collect();

    Ok(Some((resolved_global_model_name, rows)))
}

pub async fn enumerate_minimal_candidate_selection_with_required_capabilities(
    state: &(impl MinimalCandidateSelectionRowSource + Sync),
    api_format: &str,
    requested_model_name: &str,
    require_streaming: bool,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    required_capabilities: Option<&serde_json::Value>,
    enable_model_directives: bool,
) -> Result<Vec<SchedulerMinimalCandidateSelectionCandidate>, ContractError> {
    enumerate_minimal_candidate_selection_with_required_capabilities_for_request_operation(
        state,
        api_format,
        requested_model_name,
        require_streaming,
        auth_snapshot,
        required_capabilities,
        enable_model_directives,
        None,
    )
    .await
}

pub async fn enumerate_minimal_candidate_selection_with_required_capabilities_for_request_operation(
    state: &(impl MinimalCandidateSelectionRowSource + Sync),
    api_format: &str,
    requested_model_name: &str,
    require_streaming: bool,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    required_capabilities: Option<&serde_json::Value>,
    enable_model_directives: bool,
    request_operation: Option<&str>,
) -> Result<Vec<SchedulerMinimalCandidateSelectionCandidate>, ContractError> {
    let normalized_api_format = normalize_api_format(api_format);
    if normalized_api_format.is_empty() {
        return Ok(Vec::new());
    }

    if !auth_constraints_allow_api_format(
        auth_snapshot.map(auth_snapshot_constraints).as_ref(),
        &normalized_api_format,
    ) {
        return Ok(Vec::new());
    }

    let Some((resolved_global_model_name, rows)) = read_requested_model_rows(
        state,
        &normalized_api_format,
        requested_model_name,
        enable_model_directives,
        request_operation,
    )
    .await?
    else {
        return Ok(Vec::new());
    };
    let auth_constraints = auth_snapshot.map(auth_snapshot_constraints);
    enumerate_minimal_candidate_selection_with_model_directives(
        EnumerateMinimalCandidateSelectionInput {
            rows,
            normalized_api_format: &normalized_api_format,
            request_operation,
            requested_model_name,
            resolved_global_model_name: resolved_global_model_name.as_str(),
            require_streaming,
            required_capabilities,
            auth_constraints: auth_constraints.as_ref(),
        },
        enable_model_directives,
    )
    // The pure enumeration core still speaks the data-contracts error type; this
    // module exposes the cross-crate contract, so convert once here.
    .map_err(|error| ContractError::Internal(error.to_string()))
}

pub async fn read_global_model_names_for_required_capability(
    state: &(impl MinimalCandidateSelectionRowSource + Sync),
    api_format: &str,
    required_capability: &str,
    require_streaming: bool,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
) -> Result<Vec<String>, ContractError> {
    let normalized_api_format = normalize_api_format(api_format);
    let required_capability = required_capability.trim();
    if normalized_api_format.is_empty() || required_capability.is_empty() {
        return Ok(Vec::new());
    }

    if !auth_constraints_allow_api_format(
        auth_snapshot.map(auth_snapshot_constraints).as_ref(),
        &normalized_api_format,
    ) {
        return Ok(Vec::new());
    }

    let rows = state
        .read_minimal_candidate_selection_rows_for_api_format(&normalized_api_format)
        .await?;
    let auth_constraints = auth_snapshot.map(auth_snapshot_constraints);
    Ok(collect_global_model_names_for_required_capability(
        rows,
        &normalized_api_format,
        required_capability,
        require_streaming,
        auth_constraints.as_ref(),
    ))
}

pub async fn read_global_model_names_for_api_format(
    state: &(impl MinimalCandidateSelectionRowSource + Sync),
    api_format: &str,
    require_streaming: bool,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
) -> Result<Vec<String>, ContractError> {
    let normalized_api_format = normalize_api_format(api_format);
    if normalized_api_format.is_empty() {
        return Ok(Vec::new());
    }

    if !auth_constraints_allow_api_format(
        auth_snapshot.map(auth_snapshot_constraints).as_ref(),
        &normalized_api_format,
    ) {
        return Ok(Vec::new());
    }

    let rows = state
        .read_minimal_candidate_selection_rows_for_api_format(&normalized_api_format)
        .await?;
    let auth_constraints = auth_snapshot.map(auth_snapshot_constraints);
    let mut model_names = BTreeSet::new();

    for row in rows {
        if require_streaming && !row.supports_streaming() {
            continue;
        }
        if !auth_constraints_allow_provider(
            auth_constraints.as_ref(),
            &row.provider_id,
            &row.provider_name,
            &row.provider_type,
        ) {
            continue;
        }
        if !auth_constraints_allow_model(
            auth_constraints.as_ref(),
            &row.global_model_name,
            &row.global_model_name,
        ) {
            continue;
        }
        model_names.insert(row.global_model_name);
    }

    Ok(model_names.into_iter().collect())
}

pub fn auth_snapshot_constraints(
    snapshot: &ResolvedAuthApiKeySnapshot,
) -> SchedulerAuthConstraints {
    SchedulerAuthConstraints {
        allowed_providers: snapshot
            .effective_allowed_providers()
            .map(|items| items.to_vec()),
        allowed_api_formats: snapshot
            .effective_allowed_api_formats()
            .map(|items| items.to_vec()),
        allowed_models: snapshot
            .effective_allowed_models()
            .map(|items| items.to_vec()),
    }
}
