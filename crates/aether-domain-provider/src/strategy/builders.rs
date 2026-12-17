//! The remaining strategy route body: the monthly-quota reset.
//!
//! It returns a rendered `Response` rather than a payload: the existing `400`
//! carries a `{"detail": …}` body, so re-shaping it into a value the caller
//! re-wraps would only move the JSON one function to the right.

use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// `DELETE .../quota` — the operator override for a monthly-quota provider.
pub async fn build_provider_strategy_reset_quota_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: String,
) -> Result<Response<Body>, ContractError> {
    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(admin_provider_strategy_provider_not_found_response());
    };

    if provider.billing_type.as_deref() != Some("monthly_quota") {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "Only monthly quota providers can be reset" })),
        )
            .into_response());
    }

    let previous_used = provider.monthly_used_usd.unwrap_or(0.0);
    let mut updated = provider.clone();
    updated.monthly_used_usd = Some(0.0);
    let Some(updated) = state.update_provider_catalog_provider(&updated).await? else {
        return Ok(admin_provider_strategy_provider_not_found_response());
    };

    Ok(Json(json!({
        "message": "Provider quota reset successfully",
        "provider_name": updated.name,
        "previous_used": previous_used,
        "current_used": 0.0,
    }))
    .into_response())
}

fn admin_provider_strategy_provider_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "Provider not found" })),
    )
        .into_response()
}
