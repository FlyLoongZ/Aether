//! `/api/admin/provider-ops` — the Provider Ops control surface.
//!
//! Two route groups, tried in order: the architecture catalogue ([`architectures`], pure) and
//! the per-provider operations ([`providers`]: status, config, verify, connect, balance,
//! check-in, action, batch balance read).
//!
//! The credential envelope is the app's key ring, reached through
//! [`ProviderHost::provider_ops_secret_key_ring`], and the envelope arithmetic is
//! `aether_system_config::provider_ops_credential`, called directly. The request path a balance
//! query or a verify needs is `execute_execution_runtime_sync_plan`, so those routes build an
//! `ExecutionPlan` and hand it over. `connect` and `disconnect` answer fixed responses: both
//! are stateless and kept because the console calls them.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::body::{Body, Bytes};
use axum::http::Response;

use crate::host::ProviderHost;

mod architectures;
pub mod providers;

/// `H` is owned and `'static` because the balance routes can spawn a background
/// refresh, and that task outlives the request. It is the only bound in the
/// family that is not `?Sized`.
pub async fn maybe_build_local_admin_provider_ops_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError>
where
    H: ProviderHost + Sized + Clone + 'static,
{
    if let Some(response) =
        architectures::maybe_build_local_admin_provider_ops_architectures_response(request_context)
            .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = providers::maybe_build_local_admin_provider_ops_providers_response(
        state,
        request_context,
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}
