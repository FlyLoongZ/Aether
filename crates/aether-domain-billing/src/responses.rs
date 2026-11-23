//! The response builders and value parsers every billing route shares.
//!
//! These were free functions in `handlers/admin/billing/mod.rs`. They kept their
//! names and their bodies; only the module moved, and `lib.rs` re-exports them so
//! `super::<name>` still resolves from every submodule that used to say
//! `super::super::<name>`.

use aether_contracts::handler_values::query_param_value;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use regex::Regex;
use serde_json::json;

/// Body text of the `503` this family answers when its data layer is absent.
pub(crate) const ADMIN_BILLING_DATA_UNAVAILABLE_DETAIL: &str = "Admin billing data unavailable";

pub(crate) fn default_admin_billing_true() -> bool {
    true
}

pub(crate) fn default_admin_billing_json_object() -> serde_json::Value {
    json!({})
}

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

pub(crate) fn build_admin_billing_read_only_response(detail: &'static str) -> Response<Body> {
    (
        http::StatusCode::CONFLICT,
        Json(json!({
            "detail": detail,
            "error_code": "read_only_mode",
        })),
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

pub(crate) fn admin_billing_parse_page(query: Option<&str>) -> Result<u32, String> {
    match query_param_value(query, "page") {
        None => Ok(1),
        Some(value) => {
            let parsed = value
                .parse::<u32>()
                .map_err(|_| "page must be between 1 and 100000".to_string())?;
            if !(1..=100_000).contains(&parsed) {
                return Err("page must be between 1 and 100000".to_string());
            }
            Ok(parsed)
        }
    }
}

pub(crate) fn admin_billing_parse_page_size(query: Option<&str>) -> Result<u32, String> {
    match query_param_value(query, "page_size") {
        None => Ok(50),
        Some(value) => {
            let parsed = value
                .parse::<u32>()
                .map_err(|_| "page_size must be between 1 and 200".to_string())?;
            if !(1..=200).contains(&parsed) {
                return Err("page_size must be between 1 and 200".to_string());
            }
            Ok(parsed)
        }
    }
}

pub(crate) fn admin_billing_optional_filter(query: Option<&str>, key: &str) -> Option<String> {
    query_param_value(query, key)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub(crate) fn admin_billing_optional_bool_filter(
    query: Option<&str>,
    key: &str,
) -> Result<Option<bool>, String> {
    match query_param_value(query, key) {
        None => Ok(None),
        Some(value) => match value.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Ok(Some(true)),
            "false" | "0" | "no" => Ok(Some(false)),
            _ => Err(format!("{key} must be a boolean")),
        },
    }
}

pub(crate) fn admin_billing_pages(total: u64, page_size: u32) -> u64 {
    if total == 0 {
        0
    } else {
        total.div_ceil(u64::from(page_size))
    }
}

pub(crate) fn normalize_admin_billing_required_text(
    value: &str,
    field: &str,
    max_len: usize,
) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("{field} must be a non-empty string"));
    }
    if value.len() > max_len {
        return Err(format!("{field} exceeds maximum length {max_len}"));
    }
    Ok(value.to_string())
}

pub(crate) fn normalize_admin_billing_optional_text(
    value: Option<String>,
    max_len: usize,
) -> Result<Option<String>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > max_len {
        return Err(format!("field exceeds maximum length {max_len}"));
    }
    Ok(Some(trimmed.to_string()))
}

pub(crate) fn admin_billing_validate_safe_expression(expression: &str) -> Result<(), String> {
    let expression = expression.trim();
    if expression.is_empty() {
        return Err("expression must not be empty".to_string());
    }
    if expression.contains("__") {
        return Err("Dunder names are not allowed".to_string());
    }

    let allowed_chars = Regex::new(r"^[A-Za-z0-9_+\-*/%().,\s]+$").expect("regex should compile");
    if !allowed_chars.is_match(expression) {
        return Err("Expression contains unsupported characters".to_string());
    }

    let identifier = Regex::new(r"[A-Za-z_][A-Za-z0-9_]*").expect("regex should compile");
    const ALLOWED_FUNCTIONS: &[&str] = &["min", "max", "abs", "round", "int", "float"];
    for matched in identifier.find_iter(expression) {
        let name = matched.as_str();
        let next_non_ws = expression[matched.end()..]
            .chars()
            .find(|value| !value.is_whitespace());
        if next_non_ws == Some('(') && !ALLOWED_FUNCTIONS.iter().any(|value| value == &name) {
            return Err(format!("Function not allowed: {name}"));
        }
    }
    Ok(())
}
