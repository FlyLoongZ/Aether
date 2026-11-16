//! The three `4xx` envelopes the endpoint-key routes answer with.
//!
//! One builder each rather than the six inline copies the app's files carried:
//! the console matches on `detail`, so `{"detail": …}` has to be byte-identical
//! everywhere it is produced — including the two routes that answer the same
//! sentence from different branches (`Key {id} 不存在` is both "no such key" and
//! "the delete CAS missed").

use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(super) fn bad_request_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(super) fn not_found_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(super) fn conflict_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::CONFLICT,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}
