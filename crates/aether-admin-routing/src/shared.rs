//! The four response builders every route in this family reuses.
//!
//! They were free functions in `handlers/admin/routing/mod.rs`. Keeping them in
//! one place is what makes the `400`/`404`/`503` bodies identical across the
//! ten routes.

use aether_contracts::ContractError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// The detail text of the `503` every data-less route answers with.
pub(crate) const DATA_UNAVAILABLE_DETAIL: &str = "routing profile data backend is unavailable";

/// A user-visible `400`, in the contract's vocabulary.
///
/// `ContractError::bad_request` is byte-for-byte the app's
/// `GatewayError::Client { status: BAD_REQUEST, message }`, which
/// `GatewayError::into_contract_error` turns back into the same thing at the
/// boundary.
pub(crate) fn bad_request_error(detail: impl Into<String>) -> ContractError {
    ContractError::bad_request(detail)
}

pub(crate) fn bad_request_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(crate) fn not_found_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(crate) fn data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}
