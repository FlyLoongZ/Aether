use crate::host::BillingHost;
mod apply;
mod support;

use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};

pub(super) async fn maybe_build_local_admin_billing_presets_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    let path = request_context.path();

    match decision.route_kind.as_deref() {
        Some("list_presets")
            if request_context.method() == http::Method::GET
                && matches!(
                    path,
                    "/api/admin/billing/presets" | "/api/admin/billing/presets/"
                ) =>
        {
            Ok(Some(
                Json(support::build_admin_billing_presets_payload()).into_response(),
            ))
        }
        Some("apply_preset")
            if request_context.method() == http::Method::POST
                && matches!(
                    path,
                    "/api/admin/billing/presets/apply" | "/api/admin/billing/presets/apply/"
                ) =>
        {
            Ok(Some(
                apply::build_admin_apply_billing_preset_response(
                    state,
                    request_context,
                    request_body,
                )
                .await?,
            ))
        }
        _ => Ok(None),
    }
}
