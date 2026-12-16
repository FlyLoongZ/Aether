//! Constants and pure helpers shared by every provider admin route.
//!
//! Everything here is either a `const` or a function over `&str` / `serde_json::Value`;
//! nothing reads the host. `build_admin_provider_delete_task_payload`
//! is the one function over a struct, and it takes
//! [`ProviderDeleteTaskState`](aether_task_runtime::ProviderDeleteTaskState), the type the
//! background runtime writes.
//! `build_admin_provider_bad_request_response` and
//! `build_admin_provider_not_found_response` are the functions that shape a response, and they
//! are here because every route family renders the `400` and `404` bodies identically.
//!
//! `put_admin_provider_delete_task` deliberately stayed behind: it writes the
//! app's task map and is called from `provider/delete_task.rs`, which is not part
//! of this move.

use aether_task_runtime::ProviderDeleteTaskState;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub const ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_KEYS: usize = 200;
pub const ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_MODELS: usize = 500;
pub const ADMIN_PROVIDER_MAPPING_PREVIEW_FETCH_LIMIT: usize = 10_000;
pub const ADMIN_PROVIDER_POOL_QUOTA_PROBE_ACTIVE_SET_PREFIX: &str = "ap:quota_probe:active_members";
pub const ADMIN_PROVIDER_OAUTH_DATA_UNAVAILABLE_DETAIL: &str =
    "Admin provider OAuth data unavailable";
pub const PROVIDER_MAX_TRANSFER_COUNT_CONFIG_KEY: &str = "max_transfer_count";
pub const PROVIDER_MAX_TRANSFER_TIMEOUT_SECONDS_CONFIG_KEY: &str = "max_transfer_timeout_seconds";

/// The `{"detail": …}` `400` every provider admin route refuses a body with.
///
/// The console renders `detail` verbatim, so one builder keeps the routes byte-identical; the
/// Provider Ops routes short-circuit with `Err(Response<Body>)` and the CRUD routes with
/// `Ok(Some(..))`, and both take the response from here.
pub(crate) fn build_admin_provider_bad_request_response(
    detail: impl Into<String>,
) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

/// The `{"detail": …}` `404` every provider admin route answers a missing resource with.
///
/// Same reasoning as the `400` builder above: the console renders `detail` verbatim, so the
/// reads, pool, writes and delete-task families all take the response from here instead of
/// each keeping a byte-identical copy.
pub(crate) fn build_admin_provider_not_found_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

/// Turn a signed transfer limit into the stored non-negative form.
///
/// The message is user-facing: the create/update handlers render it as the
/// `400` detail.
pub fn normalize_provider_transfer_limit(value: i64, field_name: &str) -> Result<u64, String> {
    u64::try_from(value).map_err(|_| format!("{field_name} 必须是非负整数"))
}

/// As above, for a value that came out of an already-parsed JSON object.
pub fn normalize_provider_transfer_limit_json(
    value: &serde_json::Value,
    field_name: &str,
) -> Result<u64, String> {
    value
        .as_u64()
        .ok_or_else(|| format!("{field_name} 必须是非负整数"))
}

/// Read one transfer limit out of a provider `config` object; `0` when unset.
pub fn provider_transfer_limit_from_config(
    config: Option<&serde_json::Map<String, serde_json::Value>>,
    field_name: &str,
) -> u64 {
    config
        .and_then(|config| config.get(field_name))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0)
}

/// The runtime set key tracking a provider's in-flight quota probes.
pub fn admin_provider_pool_quota_probe_active_members_key(provider_id: &str) -> String {
    format!("{ADMIN_PROVIDER_POOL_QUOTA_PROBE_ACTIVE_SET_PREFIX}:{provider_id}")
}

/// The pool configuration vocabulary, re-exported rather than redefined.
///
/// `aether-provider-pool` owns these four types; the app reaches them through
/// this path (`handlers/admin/provider/pool/…` and `pool_admin/…`), so moving
/// `shared/` must not move the definition.
pub use aether_provider_pool::config::{
    AdminProviderPoolConfig, AdminProviderPoolRuntimeState, AdminProviderPoolSchedulingPreset,
    AdminProviderPoolUnschedulableRule,
};

/// The wire shape of one provider-delete task.
///
/// Field set and order are what the console reads; the task's `status` drives
/// the terminal-state audit decision in `crud::delete_task`, and both are
/// rendered here so the two cannot disagree about what "completed" looks like.
pub fn build_admin_provider_delete_task_payload(
    task: &ProviderDeleteTaskState,
) -> serde_json::Value {
    json!({
        "task_id": task.task_id,
        "provider_id": task.provider_id,
        "status": task.status,
        "stage": task.stage,
        "total_keys": task.total_keys,
        "deleted_keys": task.deleted_keys,
        "total_endpoints": task.total_endpoints,
        "deleted_endpoints": task.deleted_endpoints,
        "message": task.message,
    })
}

/// The three billing types the provider routes accept.
pub fn normalize_provider_billing_type(value: &str) -> Result<String, String> {
    let normalized = value.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "monthly_quota" | "pay_as_you_go" | "free_tier" => Ok(normalized),
        _ => Err("billing_type 仅支持 monthly_quota / pay_as_you_go / free_tier".to_string()),
    }
}

/// Parses an RFC 3339 timestamp into the stored instant form.
pub fn parse_optional_rfc3339_instant(
    value: &str,
    field_name: &str,
) -> Result<chrono::DateTime<chrono::Utc>, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{field_name} 不能为空"));
    }
    chrono::DateTime::parse_from_rfc3339(trimmed)
        .map(|parsed| parsed.with_timezone(&chrono::Utc))
        .map_err(|_| format!("{field_name} 必须是合法的 RFC3339 时间"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_limits_reject_negative_values_with_the_field_name_in_the_detail() {
        assert_eq!(
            normalize_provider_transfer_limit(3, "max_transfer_count"),
            Ok(3)
        );
        assert_eq!(
            normalize_provider_transfer_limit(-1, "max_transfer_count"),
            Err("max_transfer_count 必须是非负整数".to_string())
        );
        assert_eq!(
            normalize_provider_transfer_limit_json(&json!("3"), "max_transfer_count"),
            Err("max_transfer_count 必须是非负整数".to_string())
        );
        assert_eq!(
            normalize_provider_transfer_limit_json(&json!(3), "max_transfer_count"),
            Ok(3)
        );
    }

    #[test]
    fn transfer_limit_config_reads_default_to_zero() {
        let config = json!({"max_transfer_count": 5})
            .as_object()
            .cloned()
            .expect("object");
        assert_eq!(
            provider_transfer_limit_from_config(Some(&config), "max_transfer_count"),
            5
        );
        assert_eq!(
            provider_transfer_limit_from_config(Some(&config), "max_transfer_timeout_seconds"),
            0
        );
        assert_eq!(
            provider_transfer_limit_from_config(None, "max_transfer_count"),
            0
        );
    }

    #[test]
    fn delete_task_payload_carries_every_counter() {
        let task = ProviderDeleteTaskState {
            task_id: "task-1".to_string(),
            provider_id: "provider-1".to_string(),
            status: "running".to_string(),
            stage: "deleting_keys".to_string(),
            total_keys: 4,
            deleted_keys: 2,
            total_endpoints: 1,
            deleted_endpoints: 1,
            message: "deleted 2 / 4 keys".to_string(),
        };

        assert_eq!(
            build_admin_provider_delete_task_payload(&task),
            json!({
                "task_id": "task-1",
                "provider_id": "provider-1",
                "status": "running",
                "stage": "deleting_keys",
                "total_keys": 4,
                "deleted_keys": 2,
                "total_endpoints": 1,
                "deleted_endpoints": 1,
                "message": "deleted 2 / 4 keys",
            })
        );
    }

    #[test]
    fn billing_type_accepts_only_the_three_stored_forms() {
        assert_eq!(
            normalize_provider_billing_type(" Monthly_Quota "),
            Ok("monthly_quota".to_string())
        );
        assert!(normalize_provider_billing_type("subscription").is_err());
    }

    #[test]
    fn rfc3339_parsing_trims_and_rejects_empty_input() {
        assert_eq!(
            parse_optional_rfc3339_instant("2024-01-02T03:04:05Z", "quota_expires_at")
                .expect("valid timestamp"),
            chrono::DateTime::parse_from_rfc3339("2024-01-02T03:04:05Z")
                .expect("valid timestamp")
                .with_timezone(&chrono::Utc)
        );
        assert_eq!(
            parse_optional_rfc3339_instant("   ", "quota_expires_at"),
            Err("quota_expires_at 不能为空".to_string())
        );
    }
}
