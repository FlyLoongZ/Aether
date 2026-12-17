//! `provider_strategy_manage`: the monthly-quota reset.
//!
//! `reset_provider_quota` on a `DELETE` needs a catalogue reader and writer.
//!
//! The availability checks live here, not in the builders, because they decide between two
//! envelopes that belong to the dispatch: `503 data unavailable` when this process has no reader,
//! and `404 provider not found` when it can read and the row is not there.
//!
//! Anything else in this family answers `404 Provider strategy route not found`, not `405`: the
//! route table is not this process's to publish. The path parsers are `crate::shared::paths`'s.

use crate::host::ProviderHost;
use crate::shared::paths::admin_provider_id_for_provider_strategy_quota;
use crate::strategy::builders::build_provider_strategy_reset_quota_response;
use crate::strategy::responses::{
    admin_provider_strategy_data_unavailable_response,
    ADMIN_PROVIDER_STRATEGY_DATA_UNAVAILABLE_DETAIL,
};
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// The `provider_strategy_manage` half of the family dispatch.
///
/// It always answers: a request in this family but none of the four kinds gets the `404` at the
/// bottom rather than `None`, because the family is the control plane's decision.
pub async fn maybe_build_local_admin_provider_strategy_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    _request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("provider_strategy_manage") {
        return Ok(None);
    }

    if decision.route_kind.as_deref() == Some("reset_provider_quota")
        && request_context.method() == http::Method::DELETE
    {
        if !state.has_provider_catalog_reader() || !state.has_provider_catalog_writer() {
            return Ok(Some(admin_provider_strategy_data_unavailable_response(
                ADMIN_PROVIDER_STRATEGY_DATA_UNAVAILABLE_DETAIL,
            )));
        }

        let Some(provider_id) =
            admin_provider_id_for_provider_strategy_quota(request_context.path())
        else {
            return Ok(Some(admin_provider_strategy_provider_not_found_response()));
        };

        return Ok(Some(
            build_provider_strategy_reset_quota_response(state, provider_id).await?,
        ));
    }

    Ok(Some(admin_provider_strategy_dispatcher_not_found_response()))
}

fn admin_provider_strategy_provider_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "Provider not found" })),
    )
        .into_response()
}

fn admin_provider_strategy_dispatcher_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "Provider strategy route not found" })),
    )
        .into_response()
}
