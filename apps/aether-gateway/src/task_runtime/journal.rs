//! `AppState` as the task runtime's journal host.
//!
//! `aether-task-runtime` decides *when* a run row is written and what it says;
//! `AppState` decides *where* it lands. This impl is the whole seam between
//! them: three delegations to the gateway data layer, plus the read-after-write
//! that turns the repository's "did this apply?" into the row as it stands now.
//!
//! Every method narrows `GatewayError` to `ContractError` with
//! `GatewayError::into_contract_error`, which keeps the payload (status and
//! message) instead of flattening it through `to_string()`.

use aether_contracts::ContractError;
use aether_data_contracts::repository::background_tasks::{
    StoredBackgroundTaskEvent, StoredBackgroundTaskRun, UpdateBackgroundTaskRunProgress,
    UpsertBackgroundTaskEvent, UpsertBackgroundTaskRun,
};
use aether_task_runtime::BackgroundTaskJournal;
use async_trait::async_trait;
use tracing::warn;

use crate::{AppState, GatewayError};

#[async_trait]
impl BackgroundTaskJournal for AppState {
    async fn upsert_run(
        &self,
        run: UpsertBackgroundTaskRun,
    ) -> Result<Option<StoredBackgroundTaskRun>, ContractError> {
        AppState::upsert_background_task_run(self, run)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn update_run(
        &self,
        update: UpdateBackgroundTaskRunProgress,
    ) -> Result<Option<StoredBackgroundTaskRun>, ContractError> {
        let run_id = update.run_id.clone();
        let applied = AppState::update_background_task_run_progress(self, update)
            .await
            .map_err(GatewayError::into_contract_error)?;
        if !applied {
            // Either the run is gone or it is already terminal: re-reading is what
            // tells the caller the authoritative state.
            warn!(
                run_id = %run_id,
                "background task run status update did not apply (missing or terminal)"
            );
        }
        Ok(AppState::find_background_task_run(self, &run_id)
            .await
            .ok()
            .flatten())
    }

    async fn append_event(
        &self,
        event: UpsertBackgroundTaskEvent,
    ) -> Result<Option<StoredBackgroundTaskEvent>, ContractError> {
        AppState::upsert_background_task_event(self, event)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}
