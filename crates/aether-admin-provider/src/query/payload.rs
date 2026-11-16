//! Parsing helpers for the `provider_query_manage` request body.
//!
//! One parser and eleven extractors, all pure. The body is a JSON object whose
//! keys are named differently by different console builds, so the extractors
//! accept the aliases the front end has used over time (`api_key_ids` /
//! `provider_key_ids` / `key_ids`, `model` / `model_name`, `failover_models` /
//! `models`, …) and normalize them to one answer.
//!
//! The one non-`Option` shape is [`parse_admin_provider_query_body`], which
//! returns the ready-made `400` on malformed JSON: every caller renders exactly
//! that body, and returning an error type would only re-open the question of
//! what a parse failure means.

use axum::body::{Body, Bytes};
use axum::response::Response;
use serde_json::json;
use std::collections::BTreeSet;

pub fn parse_admin_provider_query_body(
    request_body: Option<&Bytes>,
) -> Result<serde_json::Value, Response<Body>> {
    let Some(raw_body) = request_body else {
        return Ok(json!({}));
    };
    if raw_body.is_empty() {
        return Ok(json!({}));
    }
    Ok(
        serde_json::from_slice::<serde_json::Value>(raw_body).map_err(|_| {
            super::response::build_admin_provider_query_bad_request_response(
                super::response::ADMIN_PROVIDER_QUERY_INVALID_JSON_DETAIL,
            )
        })?,
    )
}

pub fn provider_query_extract_provider_id(payload: &serde_json::Value) -> Option<String> {
    payload
        .get("provider_id")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

pub fn provider_query_extract_api_key_id(payload: &serde_json::Value) -> Option<String> {
    payload
        .get("api_key_id")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn provider_query_insert_api_key_id(ids: &mut BTreeSet<String>, value: &str) {
    let value = value.trim();
    if !value.is_empty() {
        ids.insert(value.to_string());
    }
}

pub fn provider_query_extract_api_key_ids(payload: &serde_json::Value) -> Option<BTreeSet<String>> {
    let mut ids = BTreeSet::new();

    if let Some(value) = payload
        .get("api_key_ids")
        .or_else(|| payload.get("provider_key_ids"))
        .or_else(|| payload.get("key_ids"))
    {
        match value {
            serde_json::Value::Array(items) => {
                for item in items {
                    if let Some(value) = item.as_str() {
                        provider_query_insert_api_key_id(&mut ids, value);
                    }
                }
            }
            serde_json::Value::String(value) => {
                for item in value.split(',') {
                    provider_query_insert_api_key_id(&mut ids, item);
                }
            }
            _ => {}
        }
    }

    if let Some(api_key_id) = provider_query_extract_api_key_id(payload) {
        ids.insert(api_key_id);
    }

    (!ids.is_empty()).then_some(ids)
}

pub fn provider_query_extract_force_refresh(payload: &serde_json::Value) -> bool {
    payload
        .get("force_refresh")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

pub fn provider_query_extract_model(payload: &serde_json::Value) -> Option<String> {
    payload
        .get("model")
        .or_else(|| payload.get("model_name"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

pub fn provider_query_extract_failover_models(payload: &serde_json::Value) -> Vec<String> {
    if let Some(items) = payload
        .get("failover_models")
        .or_else(|| payload.get("models"))
        .and_then(serde_json::Value::as_array)
    {
        return items
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();
    }

    provider_query_extract_model(payload)
        .into_iter()
        .collect::<Vec<_>>()
}

pub fn provider_query_extract_request_id(payload: &serde_json::Value) -> Option<String> {
    payload
        .get("request_id")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

pub fn provider_query_payload_keys(payload: &serde_json::Value) -> Vec<String> {
    let Some(object) = payload.as_object() else {
        return Vec::new();
    };
    let mut keys = object.keys().cloned().collect::<Vec<_>>();
    keys.sort();
    keys
}
