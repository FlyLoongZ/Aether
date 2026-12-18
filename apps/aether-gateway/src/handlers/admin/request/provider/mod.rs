//! The last `AppState` methods of the provider family: bodies elsewhere, callers that
//! could not move.
//!
//! Every method is a call into a body that now lives in the crate. They exist because app
//! modules outside the provider family name them on a bare `&AppState`;
//! `impl From<ContractError> for GatewayError` is the one error conversion, except for the
//! two record-builder shapes that answer `Result<_, String>` and keep the user-facing
//! `400` detail.
//!
//! `transport.rs` is kept whole because a crate cannot hang an inherent method off
//! `AppState`.

mod transport;

use aether_admin_api::AdminAppState;

use crate::{AppState, GatewayError, LocalProviderDeleteTaskState};

impl AppState {
    /// The background delete task's entry point; the runner is
    /// `aether_domain_provider::delete_task`'s.
    pub(crate) async fn run_admin_provider_delete_task(
        &self,
        provider_id: &str,
        task_id: &str,
    ) -> Result<LocalProviderDeleteTaskState, GatewayError> {
        crate::handlers::admin::provider::delete_task::run_admin_provider_delete_task(
            &AdminAppState::new(self),
            provider_id,
            task_id,
        )
        .await
    }
}
