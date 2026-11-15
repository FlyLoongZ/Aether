//! Thin gateway wrapper over `aether_provider_pool::demand`.
//!
//! Provider in-flight demand tracking only needs a `RuntimeState` handle, so the
//! implementation lives in `aether-provider-pool`. Only the two admission entry
//! points stay here: they resolve the per-key concurrency limit through
//! `AppState`'s provider-catalog read, which is gateway data-layer state and
//! must not leak into the pool crate.

use aether_contracts::ExecutionPlan;

pub(crate) use aether_provider_pool::{
    provider_pool_burst_pending, provider_pool_burst_pending_key,
    read_provider_pool_demand_snapshot, sample_provider_pool_demand, ProviderPoolDemandSnapshot,
    ProviderPoolInFlightAdmission, ProviderPoolInFlightGuard,
};

use crate::{AppState, GatewayError};

pub(crate) async fn acquire_provider_pool_execution_guard(
    state: &AppState,
    plan: &ExecutionPlan,
    report_context: Option<&serde_json::Value>,
) -> Result<ProviderPoolInFlightAdmission, GatewayError> {
    let concurrent_limit = provider_key_concurrent_limit(state, &plan.key_id).await?;
    aether_provider_pool::acquire_provider_pool_execution_guard(
        state.runtime_state.clone(),
        state.execution_activity.clone(),
        plan,
        concurrent_limit,
        report_context,
    )
    .await
    .map_err(|error| GatewayError::Internal(error.to_string()))
}

pub(crate) async fn acquire_provider_pool_execution_guard_unobserved(
    state: &AppState,
    plan: &ExecutionPlan,
) -> Result<ProviderPoolInFlightAdmission, GatewayError> {
    let concurrent_limit = provider_key_concurrent_limit(state, &plan.key_id).await?;
    aether_provider_pool::acquire_provider_pool_execution_guard_unobserved(
        state.runtime_state.clone(),
        plan,
        concurrent_limit,
    )
    .await
    .map_err(|error| GatewayError::Internal(error.to_string()))
}

/// Per-key concurrency limit from the provider catalog row; `None` when the key
/// is unknown or has no positive limit configured.
async fn provider_key_concurrent_limit(
    state: &AppState,
    key_id: &str,
) -> Result<Option<usize>, GatewayError> {
    let key_ids = [key_id.to_string()];
    Ok(state
        .read_provider_catalog_keys_by_ids(&key_ids)
        .await?
        .into_iter()
        .find(|key| key.id == key_id)
        .and_then(|key| key.concurrent_limit)
        .filter(|limit| *limit > 0)
        .and_then(|limit| usize::try_from(limit).ok()))
}
