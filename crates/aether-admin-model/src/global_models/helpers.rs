//! The `503` envelope every global-model route answers when the process has no
//! global-model data layer.
//!
//! The detail string is part of the console's contract (it renders it verbatim),
//! so it is a constant here and reused by the create route's "the writer refused"
//! branch.

use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(super) const ADMIN_GLOBAL_MODELS_DATA_UNAVAILABLE_DETAIL: &str =
    "Admin global model data unavailable";

pub(super) fn build_admin_global_models_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_GLOBAL_MODELS_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}
