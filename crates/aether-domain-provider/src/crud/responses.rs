//! The `503` every provider CRUD route answers when the catalog is unreadable.
//!
//! Kept as a shared builder rather than inlined: six call sites across
//! [`reads`](super::reads) and [`writes`](super::writes) must produce
//! byte-identical bodies, because the console matches on the detail text.

use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(super) const ADMIN_PROVIDERS_DATA_UNAVAILABLE_DETAIL: &str =
    "Admin provider catalog data unavailable";

pub(super) fn build_admin_providers_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_PROVIDERS_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}
