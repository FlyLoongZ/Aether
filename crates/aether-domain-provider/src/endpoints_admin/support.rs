//! The `503` the four write routes answer when the catalogue is not writable.
//!
//! The detail string is its own (`Admin endpoint data unavailable`), not the provider
//! CRUD one: the console tells "this deployment cannot edit endpoints" apart from
//! "this deployment has no provider catalogue at all".
//!
//! A `503` rather than a `404` because every route here exists on a read-only
//! deployment (list and detail render fine), so a write refusal has to name its reason.

use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(super) const ADMIN_ENDPOINTS_DATA_UNAVAILABLE_DETAIL: &str = "Admin endpoint data unavailable";

pub(super) fn build_admin_endpoints_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_ENDPOINTS_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}
