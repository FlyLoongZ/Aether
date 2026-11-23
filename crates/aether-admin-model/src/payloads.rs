//! The two normalizers the global-model write path validates with, plus the
//! timestamp projection every payload renders.
//!
//! The effective price / capability rules live in
//! `aether_domain_values::provider::models`, which both payload builders call.

use aether_contracts::rfc3339_utc;
use chrono::{DateTime, Utc};

pub(crate) fn timestamp_or_now(
    value: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> serde_json::Value {
    serde_json::Value::String(rfc3339_utc(value.unwrap_or(now)))
}

pub(crate) fn normalize_required_trimmed_string(
    value: &str,
    field_name: &str,
) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{field_name} 不能为空"));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn normalize_optional_price(
    value: Option<f64>,
    field_name: &str,
) -> Result<Option<f64>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if !value.is_finite() || value < 0.0 {
        return Err(format!("{field_name} 必须是非负数"));
    }
    Ok(Some(value))
}
