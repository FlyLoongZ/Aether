//! The four one-key payload builders: health, RPM, and the two recovery forms.
//!
//! All four read the key by id through the provider family's envelope-opening read.
//! The two recovery forms are the only writes, and they go through
//! [`EndpointHost::update_provider_catalog_key_health_state`] rather than `data()`,
//! because the write also reactivates the key (`is_active` feeds the transport
//! snapshot) and has to drop the routing caches when it lands.
//! The format set is not the row's `api_formats`: `provider_key_effective_api_formats(&key,
//! provider_type, endpoints)` is the projection the request path routes on, because the provider
//! family's fixed-type rules apply. The stored list would show a format the scheduler never
//! picks, or hide one it does.

use aether_admin_api::AdminAppState;
use aether_gateway_handler_support::provider_key_auth::provider_key_effective_api_formats;
use aether_scheduler_core::{
    count_recent_rpm_requests_for_provider_key_since,
    provider_key_circuit_payload_is_active_open_at,
};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::host::EndpointHost;

/// One key's health snapshot, for one api format or for every effective format. `None`
/// covers "the catalogue reader is not configured" and "the key does not exist": one answer
/// to the route, which renders both as `404` for the key it named.
pub async fn build_admin_key_health_payload<H: EndpointHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    api_format: Option<&str>,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() {
        return None;
    }

    let key = state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await
        .ok()
        .and_then(|mut keys| keys.drain(..).next())?;
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    let provider = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&key.provider_id))
        .await
        .ok()
        .and_then(|mut providers| providers.drain(..).next())?;
    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&key.provider_id))
        .await
        .ok()
        .unwrap_or_default();

    let request_count = key.request_count.unwrap_or(0);
    let success_count = key.success_count.unwrap_or(0);
    let error_count = key
        .error_count
        .unwrap_or(request_count.saturating_sub(success_count));
    let avg_response_time_ms = match (key.total_response_time_ms, success_count) {
        (Some(total), successes) if successes > 0 => total as f64 / successes as f64,
        _ => 0.0,
    };

    let mut payload = json!({
        "key_id": key.id,
        "key_is_active": key.is_active,
        "key_statistics": {
            "request_count": request_count,
            "success_count": success_count,
            "error_count": error_count,
            "success_rate": if request_count > 0 {
                success_count as f64 / request_count as f64
            } else {
                0.0
            },
            "avg_response_time_ms": avg_response_time_ms,
        },
    });

    let health_by_format: Option<&serde_json::Map<String, serde_json::Value>> = key
        .health_by_format
        .as_ref()
        .and_then(serde_json::Value::as_object);
    let circuit_by_format: Option<&serde_json::Map<String, serde_json::Value>> = key
        .circuit_breaker_by_format
        .as_ref()
        .and_then(serde_json::Value::as_object);

    if let Some(api_format) = api_format.map(str::trim).filter(|value| !value.is_empty()) {
        let health_data = health_by_format.and_then(|formats| formats.get(api_format));
        let circuit_data = circuit_by_format.and_then(|formats| formats.get(api_format));

        // The flat shape, for one named format: the console renders the circuit
        // fields as columns rather than as a nested object.
        payload["api_format"] = json!(api_format);
        payload["key_health_score"] = json!(health_data
            .and_then(|value| value.get("health_score"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(1.0));
        payload["key_consecutive_failures"] = json!(health_data
            .and_then(|value| value.get("consecutive_failures"))
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0));
        payload["key_last_failure_at"] = health_data
            .and_then(|value| value.get("last_failure_at"))
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        payload["circuit_breaker_open"] =
            json!(circuit_data.is_some_and(
                |value| provider_key_circuit_payload_is_active_open_at(value, now_unix_secs)
            ));
        payload["circuit_breaker_open_at"] = circuit_data
            .and_then(|value| value.get("open_at"))
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        payload["next_probe_at"] = circuit_data
            .and_then(|value| value.get("next_probe_at"))
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        payload["half_open_until"] = circuit_data
            .and_then(|value| value.get("half_open_until"))
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        payload["half_open_successes"] = json!(circuit_data
            .and_then(|value| value.get("half_open_successes"))
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0));
        payload["half_open_failures"] = json!(circuit_data
            .and_then(|value| value.get("half_open_failures"))
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0));
    } else {
        // The nested shape, for every effective format. `error_rate` and
        // `window_size` are hard zeros: the stored health payload does not carry
        // them, and the console's column is "not tracked" rather than "unknown".
        let mut formats_payload = serde_json::Map::new();
        let mut any_circuit_open = false;
        for format_name in
            provider_key_effective_api_formats(&key, &provider.provider_type, &endpoints)
        {
            let health_data = health_by_format.and_then(|formats| formats.get(&format_name));
            let circuit_data = circuit_by_format.and_then(|formats| formats.get(&format_name));
            let active_open = circuit_data.is_some_and(|value| {
                provider_key_circuit_payload_is_active_open_at(value, now_unix_secs)
            });
            any_circuit_open |= active_open;
            formats_payload.insert(
                format_name.clone(),
                json!({
                    "health_score": health_data
                        .and_then(|value| value.get("health_score"))
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(1.0),
                    "error_rate": 0.0,
                    "window_size": 0,
                    "consecutive_failures": health_data
                        .and_then(|value| value.get("consecutive_failures"))
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(0),
                    "last_failure_at": health_data
                        .and_then(|value| value.get("last_failure_at"))
                        .cloned()
                        .unwrap_or(serde_json::Value::Null),
                    "circuit_breaker": {
                        "state": if active_open { "open" } else { "closed" },
                        "open": active_open,
                        "open_at": circuit_data
                            .and_then(|value| value.get("open_at"))
                            .cloned()
                            .unwrap_or(serde_json::Value::Null),
                        "next_probe_at": circuit_data
                            .and_then(|value| value.get("next_probe_at"))
                            .cloned()
                            .unwrap_or(serde_json::Value::Null),
                        "half_open_until": circuit_data
                            .and_then(|value| value.get("half_open_until"))
                            .cloned()
                            .unwrap_or(serde_json::Value::Null),
                        "half_open_successes": circuit_data
                            .and_then(|value| value.get("half_open_successes"))
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or(0),
                        "half_open_failures": circuit_data
                            .and_then(|value| value.get("half_open_failures"))
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or(0),
                    }
                }),
            );
        }

        // The key is only as healthy as its worst format — the console grades the
        // key's own row by this number.
        let key_health_score = formats_payload
            .values()
            .filter_map(|value| value.get("health_score"))
            .filter_map(serde_json::Value::as_f64)
            .reduce(f64::min)
            .unwrap_or(1.0);

        payload["key_health_score"] = json!(key_health_score);
        payload["any_circuit_open"] = json!(any_circuit_open);
        payload["health_by_format"] = serde_json::Value::Object(formats_payload);
    }

    Some(payload)
}

/// One key's RPM reading: the rows counted inside the current window, against the row's
/// limit, honouring any manual reset. The count comes from the candidate queue, so it is
/// what the scheduler's own RPM accounting sees.
pub async fn build_admin_key_rpm_payload<H: EndpointHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() {
        return None;
    }

    let key = state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await
        .ok()
        .and_then(|mut keys| keys.drain(..).next())?;
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let recent_candidates = state
        .data()
        .list_recent_request_candidates(256)
        .await
        .ok()?;
    let reset_after_unix_secs = state.provider_key_rpm_reset_at(key.id.as_str(), now_unix_secs);
    let current_rpm = count_recent_rpm_requests_for_provider_key_since(
        &recent_candidates,
        key.id.as_str(),
        now_unix_secs,
        reset_after_unix_secs,
    );

    Some(json!({
        "key_id": key.id,
        "current_rpm": current_rpm,
        "rpm_limit": key.rpm_limit,
    }))
}

/// The health payload one format is reset to: a perfect score, no failures.
fn default_key_health_payload() -> serde_json::Value {
    json!({
        "health_score": 1.0,
        "consecutive_failures": 0,
        "last_failure_at": serde_json::Value::Null,
    })
}

/// The circuit payload one format is reset to: closed, no probe pending.
fn default_key_circuit_payload() -> serde_json::Value {
    json!({
        "open": false,
        "open_at": serde_json::Value::Null,
        "next_probe_at": serde_json::Value::Null,
        "half_open_until": serde_json::Value::Null,
        "half_open_successes": 0,
        "half_open_failures": 0,
    })
}

/// Reset one key's health, for one api format or for all of them. One format overwrites that
/// format's two entries and keeps the rest; no format writes `{}` over both maps, which the
/// scheduler reads as "every format healthy". `None` means the key does not exist or the
/// write did not land (`update_…` answers `false` for a vanished key); the route renders `404`.
pub async fn recover_admin_key_health<H: EndpointHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    api_format: Option<&str>,
) -> Option<serde_json::Value> {
    let key = state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await
        .ok()
        .and_then(|mut keys| keys.drain(..).next())?;

    let api_format = api_format.map(str::trim).filter(|value| !value.is_empty());
    let (health_by_format, circuit_breaker_by_format, message, details) =
        if let Some(api_format) = api_format {
            let mut health_by_format = key
                .health_by_format
                .as_ref()
                .and_then(serde_json::Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut circuit_breaker_by_format = key
                .circuit_breaker_by_format
                .as_ref()
                .and_then(serde_json::Value::as_object)
                .cloned()
                .unwrap_or_default();
            health_by_format.insert(api_format.to_string(), default_key_health_payload());
            circuit_breaker_by_format.insert(api_format.to_string(), default_key_circuit_payload());
            (
                serde_json::Value::Object(health_by_format),
                serde_json::Value::Object(circuit_breaker_by_format),
                format!("Key 的 {api_format} 格式已恢复"),
                json!({
                    "api_format": api_format,
                    "health_score": 1.0,
                    "circuit_breaker_open": false,
                    "is_active": true,
                }),
            )
        } else {
            (
                json!({}),
                json!({}),
                "Key 所有格式已恢复".to_string(),
                json!({
                    "health_score": 1.0,
                    "circuit_breaker_open": false,
                    "is_active": true,
                }),
            )
        };

    let updated = state
        .update_provider_catalog_key_health_state(
            key_id,
            true,
            Some(&health_by_format),
            Some(&circuit_breaker_by_format),
        )
        .await
        .ok()?;
    if !updated {
        return None;
    }

    Some(json!({
        "message": message,
        "details": details,
    }))
}

/// Reset every key whose circuit is open, and report which ones were reset. Catalogue-wide by
/// design: an already-closed key is skipped without a write, so the common case costs one
/// provider read, one key read and no writes. The `ok()?` inside the loop is the app's own:
/// a failed write aborts the sweep, so nobody sees "已恢复 3 个 Key" for a partial run.
pub async fn recover_all_admin_key_health<H: EndpointHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() {
        return None;
    }

    let providers = state
        .list_provider_catalog_providers(false)
        .await
        .ok()
        .unwrap_or_default();
    let provider_ids = providers
        .iter()
        .map(|provider| provider.id.clone())
        .collect::<Vec<_>>();
    let keys = if provider_ids.is_empty() {
        Vec::new()
    } else {
        state
            .data()
            .list_provider_catalog_key_summaries_by_provider_ids(&provider_ids)
            .await
            .ok()
            .unwrap_or_default()
    };

    let recovered_keys = keys
        .into_iter()
        .filter(|key| {
            key.circuit_breaker_by_format
                .as_ref()
                .and_then(serde_json::Value::as_object)
                .map(|formats| {
                    formats.values().any(|circuit| {
                        circuit
                            .get("open")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false)
        })
        .collect::<Vec<_>>();

    if recovered_keys.is_empty() {
        return Some(json!({
            "message": "没有需要恢复的 Key",
            "recovered_count": 0,
            "recovered_keys": [],
        }));
    }

    let empty_health = json!({});
    let empty_circuit = json!({});
    let mut payload_items = Vec::new();
    for key in recovered_keys {
        let updated = state
            .update_provider_catalog_key_health_state(
                &key.id,
                true,
                Some(&empty_health),
                Some(&empty_circuit),
            )
            .await
            .ok()?;
        if !updated {
            // Lost the race: another process deleted the key between the read and
            // the write. Not an error, and not a recovery.
            continue;
        }
        let provider = state
            .read_provider_catalog_providers_by_ids(std::slice::from_ref(&key.provider_id))
            .await
            .ok()
            .and_then(|mut providers| providers.drain(..).next());
        let endpoints = state
            .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&key.provider_id))
            .await
            .ok()
            .unwrap_or_default();
        let api_formats = provider
            .as_ref()
            .map(|provider| {
                provider_key_effective_api_formats(&key, &provider.provider_type, &endpoints)
            })
            .unwrap_or_default();
        payload_items.push(json!({
            "key_id": key.id,
            "key_name": key.name,
            "provider_id": key.provider_id,
            "api_formats": api_formats,
        }));
    }

    Some(json!({
        "message": format!("已恢复 {} 个 Key", payload_items.len()),
        "recovered_count": payload_items.len(),
        "recovered_keys": payload_items,
    }))
}
