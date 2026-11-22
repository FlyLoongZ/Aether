//! `/api/admin/tasks/**` — the background-task console.
//!
//! The run and event reads are plain data-layer forwards (`state.find_background_task_run`,
//! `state.list_background_task_runs`, `state.list_background_task_events`), the registry (`task_definitions`,
//! `now_unix_secs`, the two task keys) is `aether_task_runtime`, and the cancel
//! signal is `state.runtime().kv_set(..)` with the runtime's own key helper. The
//! one history append goes through [`FeaturesHost`]'s `BackgroundTaskJournal`
//! supertrait.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::body::{Body, Bytes};
use axum::response::Response;

use crate::host::FeaturesHost;

mod routes;

pub async fn maybe_build_local_admin_background_tasks_response<H: FeaturesHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    routes::maybe_build_local_admin_background_tasks_response(state, request_context, request_body)
        .await
}
