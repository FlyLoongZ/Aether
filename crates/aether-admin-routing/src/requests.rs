//! The family's request shapes, patch builders and body validation.
//!
//! Every function here is pure: no host, no I/O. The one clock read is
//! `current_unix_secs`, which is `aether-contracts`' reader (the app's
//! `crate::clock` re-exports the same function), so the epoch-second fallback
//! for `version` is unchanged.

use aether_admin_api::AdminRequestContext;
use aether_contracts::handler_values::query_param_value;
use aether_contracts::unix_time::current_unix_secs;
use aether_contracts::ContractError;
use aether_data_contracts::repository::routing_profiles::{
    RoutingGroupBindingQuery, RoutingGroupBindingSubject, UpdateRoutingGroupBindingRecord,
    UpdateRoutingGroupRecord,
};
use aether_routing_core::{validate_routing_group_config, RoutingGroupConfig, RoutingRulePhase};
use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use serde::Deserialize;
use serde_json::Value;

use crate::shared::bad_request_error;

// ---------------------------------------------------------------------------
// Wire bodies
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub(crate) struct AdminRoutingGroupCreateRequest {
    #[serde(default)]
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default = "default_true")]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) is_system_default: bool,
    #[serde(default)]
    pub(crate) sort_order: i64,
    #[serde(default)]
    pub(crate) config_json: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AdminRoutingGroupBindingCreateRequest {
    #[serde(default)]
    pub(crate) id: Option<String>,
    pub(crate) group_id: String,
    pub(crate) subject_type: RoutingGroupBindingSubject,
    pub(crate) subject_id: String,
    #[serde(default)]
    pub(crate) is_default: bool,
    #[serde(default)]
    pub(crate) allow_explicit_select: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AdminRoutingDryRunRequest {
    pub(crate) model: String,
    #[serde(default)]
    pub(crate) resolved_model: Option<String>,
    #[serde(default = "default_api_format")]
    pub(crate) api_format: String,
    #[serde(default)]
    pub(crate) user_id: Option<String>,
    #[serde(default)]
    pub(crate) api_key_id: Option<String>,
    #[serde(default)]
    pub(crate) headers: Option<Value>,
    #[serde(default)]
    pub(crate) body: Option<Value>,
    #[serde(default)]
    pub(crate) phase: Option<RoutingRulePhase>,
}

// ---------------------------------------------------------------------------
// Patch builders
// ---------------------------------------------------------------------------

pub(crate) fn build_routing_group_update_patch(
    request_body: Option<&Bytes>,
) -> Result<UpdateRoutingGroupRecord, ContractError> {
    let raw = parse_json_value_body(request_body)?;
    let Some(object) = raw.as_object() else {
        return Err(bad_request_error("request body must be a JSON object"));
    };
    let mut patch = UpdateRoutingGroupRecord {
        updated_at: chrono::Utc::now(),
        ..UpdateRoutingGroupRecord::default()
    };
    if let Some(value) = object.get("expected_version") {
        patch.expected_version = Some(required_i64(value, "expected_version")?);
    }
    if let Some(value) = object.get("name") {
        patch.name = Some(required_string(value, "name")?);
    }
    if let Some(value) = object.get("description") {
        patch.description = Some(optional_string(value, "description")?);
    }
    if let Some(value) = object.get("enabled") {
        patch.enabled = Some(required_bool(value, "enabled")?);
    }
    if let Some(value) = object.get("is_system_default") {
        patch.is_system_default = Some(required_bool(value, "is_system_default")?);
    }
    if let Some(value) = object.get("sort_order") {
        patch.sort_order = Some(required_i64(value, "sort_order")?.max(0));
    }
    if let Some(value) = object.get("config_json") {
        validate_config_json(value)?;
        patch.config_json = Some(value.clone());
        patch.version = object
            .get("version")
            .and_then(Value::as_i64)
            // `version` 是修订号，不是时间列：这里用 epoch 秒当单调回退值是既有协议，
            // 不要跟着时间列一起类型化。
            .or(Some(current_unix_secs() as i64));
    } else if let Some(value) = object.get("version") {
        patch.version = Some(required_i64(value, "version")?.max(1));
    }
    Ok(patch)
}

pub(crate) fn build_routing_binding_update_patch(
    request_body: Option<&Bytes>,
) -> Result<UpdateRoutingGroupBindingRecord, ContractError> {
    let raw = parse_json_value_body(request_body)?;
    let Some(object) = raw.as_object() else {
        return Err(bad_request_error("request body must be a JSON object"));
    };
    let mut patch = UpdateRoutingGroupBindingRecord {
        updated_at: chrono::Utc::now(),
        ..UpdateRoutingGroupBindingRecord::default()
    };
    if let Some(value) = object.get("group_id") {
        patch.group_id = Some(required_string(value, "group_id")?);
    }
    if let Some(value) = object.get("subject_type") {
        patch.subject_type = Some(routing_subject_from_value(value)?);
    }
    if let Some(value) = object.get("subject_id") {
        patch.subject_id = Some(required_string(value, "subject_id")?);
    }
    if let Some(value) = object.get("is_default") {
        patch.is_default = Some(required_bool(value, "is_default")?);
    }
    if let Some(value) = object.get("allow_explicit_select") {
        patch.allow_explicit_select = Some(required_bool(value, "allow_explicit_select")?);
    }
    Ok(patch)
}

// ---------------------------------------------------------------------------
// Query string
// ---------------------------------------------------------------------------

pub(crate) fn routing_binding_query_from_request(
    request_context: &AdminRequestContext<'_>,
) -> Result<RoutingGroupBindingQuery, ContractError> {
    let subject_type = query_param_value(request_context.query_string(), "subject_type")
        .map(|value| routing_subject_from_str(&value))
        .transpose()?;
    Ok(RoutingGroupBindingQuery {
        group_id: query_param_value(request_context.query_string(), "group_id"),
        subject_type,
        subject_id: query_param_value(request_context.query_string(), "subject_id"),
    })
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

pub(crate) fn validate_config_json(value: &Value) -> Result<(), ContractError> {
    if !value.is_object() {
        return Err(bad_request_error("config_json must be a JSON object"));
    }
    let config = serde_json::from_value::<RoutingGroupConfig>(value.clone())
        .map_err(|err| bad_request_error(format!("config_json is invalid: {err}")))?;
    validate_routing_group_config(&config)
        .map_err(|err| bad_request_error(format!("config_json is invalid: {err}")))
}

pub(crate) fn parse_json_body<T>(request_body: Option<&Bytes>) -> Result<T, ContractError>
where
    T: for<'de> Deserialize<'de>,
{
    let raw = request_body.ok_or_else(|| bad_request_error("request body is required"))?;
    serde_json::from_slice(raw)
        .map_err(|err| bad_request_error(format!("request body must be valid JSON: {err}")))
}

fn parse_json_value_body(request_body: Option<&Bytes>) -> Result<Value, ContractError> {
    parse_json_body::<Value>(request_body)
}

pub(crate) fn header_map_from_value(value: &Value) -> Result<HeaderMap, ContractError> {
    let Some(object) = value.as_object() else {
        return Err(bad_request_error("headers must be a JSON object"));
    };
    let mut headers = HeaderMap::new();
    for (name, value) in object {
        let Some(value) = value.as_str() else {
            return Err(bad_request_error(format!(
                "header {name} must have a string value"
            )));
        };
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| bad_request_error(format!("header {name} has invalid name")))?;
        let header_value = HeaderValue::from_str(value)
            .map_err(|_| bad_request_error(format!("header {name} has invalid value")))?;
        headers.insert(header_name, header_value);
    }
    Ok(headers)
}

// ---------------------------------------------------------------------------
// Scalars
// ---------------------------------------------------------------------------

fn routing_subject_from_value(value: &Value) -> Result<RoutingGroupBindingSubject, ContractError> {
    let Some(value) = value.as_str() else {
        return Err(bad_request_error("subject_type must be a string"));
    };
    routing_subject_from_str(value)
}

fn routing_subject_from_str(value: &str) -> Result<RoutingGroupBindingSubject, ContractError> {
    match value.trim() {
        "user" => Ok(RoutingGroupBindingSubject::User),
        "api_key" => Ok(RoutingGroupBindingSubject::ApiKey),
        "user_group" => Ok(RoutingGroupBindingSubject::UserGroup),
        other => Err(bad_request_error(format!(
            "unsupported subject_type: {other}"
        ))),
    }
}

fn required_string(value: &Value, field: &str) -> Result<String, ContractError> {
    value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| bad_request_error(format!("{field} must be a non-empty string")))
}

fn optional_string(value: &Value, field: &str) -> Result<Option<String>, ContractError> {
    if value.is_null() {
        return Ok(None);
    }
    required_string(value, field).map(Some)
}

fn required_bool(value: &Value, field: &str) -> Result<bool, ContractError> {
    value
        .as_bool()
        .ok_or_else(|| bad_request_error(format!("{field} must be a boolean")))
}

fn required_i64(value: &Value, field: &str) -> Result<i64, ContractError> {
    value
        .as_i64()
        .ok_or_else(|| bad_request_error(format!("{field} must be an integer")))
}

fn default_true() -> bool {
    true
}

fn default_api_format() -> String {
    "openai:chat".to_string()
}
