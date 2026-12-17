//! The response builders every billing route shares.
//!
//! These were free functions in `handlers/admin/billing/mod.rs`. They kept their
//! names and their bodies; only the module moved, and `lib.rs` re-exports them so
//! `super::<name>` still resolves from every submodule that used to say
//! `super::super::<name>`.

use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// Body text of the `503` this family answers when its data layer is absent.
pub(crate) const ADMIN_BILLING_DATA_UNAVAILABLE_DETAIL: &str = "Admin billing data unavailable";

pub(crate) fn build_admin_billing_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_BILLING_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}

pub(crate) fn build_admin_billing_bad_request_response(
    detail: impl Into<String>,
) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(crate) fn build_admin_billing_conflict_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::CONFLICT,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(crate) fn build_admin_billing_not_found_response(detail: &'static str) -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": detail })),
    )
        .into_response()
}
