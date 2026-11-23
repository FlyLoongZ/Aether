//! Keeps fixed-provider templates and the stored catalogue in step.
//!
//! Generic over the host; the spawned task and its retry loop stay in the binary
//! because they hold an `AppState` for the life of the task.

use std::time::Duration;

use aether_admin_api::AdminAppState;
use aether_domain_provider::host::ProviderHost;
use aether_domain_provider::write::provider::reconcile_admin_fixed_provider_template_endpoints;
use aether_contracts::ContractError;
use aether_provider_transport::provider_types::fixed_provider_template;
use tracing::warn;

use crate::host::MaintenanceHost;

pub const FIXED_PROVIDER_RECONCILIATION_LOCK_KEY: &str =
    "task_runtime:lock:maintenance.provider.fixed_template.reconcile";
pub const FIXED_PROVIDER_RECONCILIATION_LOCK_TTL: Duration = Duration::from_secs(10 * 60);

pub async fn perform_fixed_provider_reconciliation_once<
    H: ProviderHost + MaintenanceHost + ?Sized,
>(
    state: &H,
) -> Result<bool, ContractError> {
    if !state.catalog_readable() || !state.catalog_writable() {
        return Ok(false);
    }

    let Some(lock) = state
        .runtime_state()
        .lock_try_acquire(
            FIXED_PROVIDER_RECONCILIATION_LOCK_KEY,
            state.local_instance_id(),
            FIXED_PROVIDER_RECONCILIATION_LOCK_TTL,
        )
        .await
        .map_err(|error| ContractError::Internal(error.to_string()))?
    else {
        return Ok(false);
    };

    let result = reconcile_fixed_provider_templates(state).await;
    if let Err(error) = state.runtime_state().lock_release(&lock).await {
        warn!(
            event_name = "fixed_provider_reconciliation_lock_release_failed",
            log_type = "ops",
            error = ?error,
            "gateway fixed provider reconciliation lock release failed"
        );
    }
    result.map(|()| true)
}

async fn reconcile_fixed_provider_templates<H: ProviderHost + MaintenanceHost + ?Sized>(
    state: &H,
) -> Result<(), ContractError> {
    let providers = state.catalog_providers(false).await?;
    let admin_state = AdminAppState::new(state);
    let mut failures = Vec::new();
    for provider in &providers {
        if fixed_provider_template(&provider.provider_type).is_none() {
            continue;
        }
        if let Err(error) =
            reconcile_admin_fixed_provider_template_endpoints(&admin_state, provider).await
        {
            failures.push(format!(
                "provider {} endpoint reconciliation failed: {error:?}",
                provider.id,
            ));
            continue;
        }
    }
    if !failures.is_empty() {
        return Err(ContractError::Internal(failures.join("; ")));
    }
    Ok(())
}
