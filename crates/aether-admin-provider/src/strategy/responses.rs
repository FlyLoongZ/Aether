//! The `503 data unavailable` envelopes for the strategy routes.
//!
//! Two details, because the two route groups need different sentences: a billing
//! write says the *catalogue* is unavailable, a stats read says the *usage* side
//! is. Both are rendered through the shared admin proxy error envelope so the
//! console parses one shape.

use aether_gateway_handler_support::admin_proxy::build_proxy_error_response;
use axum::{body::Body, http, response::Response};
use serde_json::json;

pub const ADMIN_PROVIDER_STRATEGY_DATA_UNAVAILABLE_DETAIL: &str =
    "Admin provider strategy data unavailable";
pub const ADMIN_PROVIDER_STRATEGY_STATS_DATA_UNAVAILABLE_DETAIL: &str =
    "Admin provider strategy stats data unavailable";

pub fn admin_provider_strategy_data_unavailable_response(detail: &str) -> Response<Body> {
    build_proxy_error_response(
        http::StatusCode::SERVICE_UNAVAILABLE,
        "data_unavailable",
        detail,
        Some(json!({ "error": detail })),
    )
}
