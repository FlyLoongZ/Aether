use std::collections::BTreeMap;
use std::time::Duration;

use aether_admin_values::provider::quota as admin_provider_quota_pure;
use aether_contracts::request_id::short_request_id;
use aether_contracts::unix_time::current_unix_secs;
use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::ProviderCatalogKeyRuntimeMetadataUpdate;
use aether_dispatch_core::pure::{
    claude_code_quota_headers_reportable, codex_websocket_quota_from_report_context,
    merge_metadata_object, quota_status_snapshot_patch, report_context_key_id,
    report_context_provider_response_headers, report_context_string,
    upstream_metadata_namespace_value,
};
use aether_gateway_handler_support::catalog::sync_provider_key_quota_status_snapshot;
use aether_usage_runtime::{
    decode_internal_report_body_base64, extract_gemini_file_mapping_entries,
    gemini_file_mapping_cache_key, normalize_gemini_file_name, report_request_id,
    GatewayStreamReportRequest, GatewaySyncReportRequest, GEMINI_FILE_MAPPING_TTL_SECONDS,
};
use chrono::{DateTime, Utc};
use serde_json::Value;
use tracing::warn;
use uuid::Uuid;

use crate::codex_quota_breaker::{
    install_codex_quota_exhaustion_breaker, log_codex_quota_breaker_install_failure,
};
use crate::host::{
    cache_delete_key, cache_set_string_with_ttl, data_layer_error, OrchestrationHost,
};

/// The instant form of the caller's injected `now`.
fn now_instant(now_unix_secs: u64) -> DateTime<Utc> {
    i64::try_from(now_unix_secs)
        .ok()
        .and_then(|secs| DateTime::<Utc>::from_timestamp(secs, 0))
        .unwrap_or_else(Utc::now)
}

const RUNTIME_METADATA_CAS_MAX_ATTEMPTS: usize = 16;

/// The two effects an app-side report path can be asked to apply.
///
/// Not a second enum: `aether_usage_runtime::report_ports` defines the same two
/// variants for the sink it owns, and a conversion between two identical shapes
/// is ceremony that would let one side gain a variant the other cannot apply.
pub use aether_usage_runtime::report_ports::LocalReportEffect;

pub async fn apply_local_report_effect<H: OrchestrationHost>(
    state: &H,
    effect: LocalReportEffect<'_>,
) {
    match effect {
        LocalReportEffect::Sync { payload } => {
            apply_local_sync_report_effect(state, payload).await;
        }
        LocalReportEffect::Stream { payload } => {
            apply_local_stream_report_effect(state, payload).await;
        }
    }
}

fn report_context_u64(report_context: Option<&Value>, key: &str) -> Option<u64> {
    report_context
        .and_then(|context| context.get(key))
        .and_then(admin_provider_quota_pure::coerce_json_u64)
}

fn codex_websocket_quota_from_stream_payload(
    payload: &GatewayStreamReportRequest,
    now_unix_secs: u64,
) -> Option<Value> {
    let body_base64 = payload.provider_body_base64.as_deref()?;
    let body = decode_internal_report_body_base64(body_base64).ok()?;
    let text = std::str::from_utf8(&body).ok()?;
    let mut latest = None::<Value>;
    for raw_line in text.lines() {
        let line = raw_line.trim_matches('\r').trim();
        let data = line.strip_prefix("data:").map(str::trim).unwrap_or(line);
        if data.is_empty() || data == "[DONE]" || data.starts_with(':') {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(quota) = admin_provider_quota_pure::parse_codex_websocket_rate_limits_response(
            &value,
            now_unix_secs,
        ) {
            latest = Some(quota);
        }
    }
    latest
}

async fn apply_local_sync_report_effect<H: OrchestrationHost>(
    state: &H,
    payload: &GatewaySyncReportRequest,
) {
    apply_local_gemini_file_mapping_report_effect(state, payload).await;
    if claude_code_quota_headers_reportable(payload.status_code) {
        if let Err(err) = sync_claude_code_quota_from_response_headers(
            state,
            payload.report_context.as_ref(),
            &payload.provider_headers,
        )
        .await
        {
            warn!(
                event_name = "claude_code_realtime_quota_sync_failed",
                log_type = "ops",
                report_kind = %payload.report_kind,
                report_request_id = %short_request_id(report_request_id(payload.report_context.as_ref())),
                error = ?err,
                "gateway failed to persist claude_code realtime quota from sync response headers"
            );
        }
    }
    if (200..300).contains(&payload.status_code) {
        if let Err(err) = sync_codex_quota_from_response_headers(
            state,
            payload.report_context.as_ref(),
            &payload.provider_headers,
        )
        .await
        {
            warn!(
                event_name = "codex_realtime_quota_sync_failed",
                log_type = "ops",
                report_kind = %payload.report_kind,
                report_request_id = %short_request_id(report_request_id(payload.report_context.as_ref())),
                error = ?err,
                "gateway failed to persist codex realtime quota from sync response headers"
            );
        }
    }
}

async fn apply_local_stream_report_effect<H: OrchestrationHost>(
    state: &H,
    payload: &GatewayStreamReportRequest,
) {
    let websocket_quota_seen = match sync_codex_websocket_quota_from_stream_payload(state, payload)
        .await
    {
        Ok(Some(_)) => true,
        Ok(None) => false,
        Err(err) => {
            warn!(
                event_name = "codex_realtime_quota_sync_failed",
                log_type = "ops",
                report_kind = %payload.report_kind,
                report_request_id = %short_request_id(report_request_id(payload.report_context.as_ref())),
                error = ?err,
                "gateway failed to persist Codex realtime quota from WebSocket response body"
            );
            false
        }
    };
    if !websocket_quota_seen && (200..300).contains(&payload.status_code) {
        if let Err(err) = sync_codex_quota_from_response_headers(
            state,
            payload.report_context.as_ref(),
            &payload.provider_headers,
        )
        .await
        {
            warn!(
                event_name = "codex_realtime_quota_sync_failed",
                log_type = "ops",
                report_kind = %payload.report_kind,
                report_request_id = %short_request_id(report_request_id(payload.report_context.as_ref())),
                error = ?err,
                "gateway failed to persist codex realtime quota from stream response headers"
            );
        }
    }
    if claude_code_quota_headers_reportable(payload.status_code) {
        if let Err(err) = sync_claude_code_quota_from_response_headers(
            state,
            payload.report_context.as_ref(),
            &payload.provider_headers,
        )
        .await
        {
            warn!(
                event_name = "claude_code_realtime_quota_sync_failed",
                log_type = "ops",
                report_kind = %payload.report_kind,
                report_request_id = %short_request_id(report_request_id(payload.report_context.as_ref())),
                error = ?err,
                "gateway failed to persist claude_code realtime quota from stream response headers"
            );
        }
    }
}

async fn apply_local_gemini_file_mapping_report_effect<H: OrchestrationHost>(
    state: &H,
    payload: &GatewaySyncReportRequest,
) {
    match payload.report_kind.as_str() {
        "gemini_files_store_mapping" => {
            if payload.status_code >= 300 {
                return;
            }

            let key_id = payload
                .report_context
                .as_ref()
                .and_then(|context| context.get("file_key_id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty());
            let user_id = payload
                .report_context
                .as_ref()
                .and_then(|context| context.get("user_id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty());
            let Some(key_id) = key_id else {
                return;
            };

            for entry in extract_gemini_file_mapping_entries(payload) {
                if let Err(err) = store_local_gemini_file_mapping(
                    state,
                    entry.file_name.as_str(),
                    key_id,
                    user_id,
                    entry.display_name.as_deref(),
                    entry.mime_type.as_deref(),
                )
                .await
                {
                    warn!(
                        event_name = "gemini_file_mapping_store_failed",
                        log_type = "ops",
                        report_kind = %payload.report_kind,
                        report_request_id = %short_request_id(report_request_id(payload.report_context.as_ref())),
                        file_name = %entry.file_name,
                        error = ?err,
                        "gateway failed to persist gemini file mapping locally"
                    );
                }
            }
        }
        "gemini_files_delete_mapping" if payload.status_code < 300 => {
            let file_name = payload
                .report_context
                .as_ref()
                .and_then(|context| context.get("file_name"))
                .and_then(Value::as_str)
                .and_then(normalize_gemini_file_name);
            let Some(file_name) = file_name else {
                return;
            };
            let user_id = payload
                .report_context
                .as_ref()
                .and_then(|context| context.get("user_id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty());
            let key_id = payload
                .report_context
                .as_ref()
                .and_then(|context| context.get("key_id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty());
            let Some(user_id) = user_id else {
                return;
            };
            let Some(key_id) = key_id else {
                return;
            };

            if let Err(err) =
                delete_local_gemini_file_mapping(state, file_name.as_str(), key_id, user_id).await
            {
                warn!(
                    event_name = "gemini_file_mapping_delete_failed",
                    log_type = "ops",
                    report_kind = %payload.report_kind,
                    report_request_id = %short_request_id(report_request_id(payload.report_context.as_ref())),
                    file_name = %file_name,
                    error = ?err,
                    "gateway failed to delete gemini file mapping locally"
                );
            }
        }
        _ => {}
    }
}

pub async fn store_local_gemini_file_mapping<H: OrchestrationHost>(
    state: &H,
    file_name: &str,
    key_id: &str,
    user_id: Option<&str>,
    display_name: Option<&str>,
    mime_type: Option<&str>,
) -> Result<(), ContractError> {
    let Some(file_name) = normalize_gemini_file_name(file_name) else {
        return Ok(());
    };
    // The stored expiry is an instant, so the TTL is added with chrono instead of
    // by scaling a raw epoch count.
    let ttl = chrono::Duration::seconds(
        i64::try_from(GEMINI_FILE_MAPPING_TTL_SECONDS).unwrap_or(i64::MAX),
    );
    let expires_at = chrono::Utc::now() + ttl;

    let stored = state
        .data()
        .upsert_gemini_file_mapping_if_owner_matches(
            aether_data_contracts::repository::gemini_file_mappings::UpsertGeminiFileMappingRecord {
                id: Uuid::new_v4().to_string(),
                file_name: file_name.clone(),
                key_id: key_id.to_string(),
                user_id: user_id.map(ToOwned::to_owned),
                display_name: display_name.map(ToOwned::to_owned),
                mime_type: mime_type.map(ToOwned::to_owned),
                source_hash: None,
                expires_at,
            },
        )
        .await
        .map_err(data_layer_error)?;
    if stored.is_none() {
        warn!(
            event_name = "gemini_file_mapping_atomic_owner_mismatch",
            log_type = "security",
            file_name = %file_name,
            requested_key_id = %key_id,
            requested_user_id = user_id.unwrap_or_default(),
            "gateway refused to reassign a Gemini file mapping during the atomic write"
        );
        return Ok(());
    }
    cache_set_string_with_ttl(
        state,
        gemini_file_mapping_cache_key(file_name.as_str()).as_str(),
        key_id,
        GEMINI_FILE_MAPPING_TTL_SECONDS,
    )
    .await?;
    Ok(())
}

async fn delete_local_gemini_file_mapping<H: OrchestrationHost>(
    state: &H,
    file_name: &str,
    key_id: &str,
    user_id: &str,
) -> Result<(), ContractError> {
    let Some(file_name) = normalize_gemini_file_name(file_name) else {
        return Ok(());
    };
    let deleted = state
        .data()
        .delete_gemini_file_mapping_by_file_name_for_owner(file_name.as_str(), key_id, user_id)
        .await
        .map_err(data_layer_error)?;
    if !deleted {
        warn!(
            event_name = "gemini_file_mapping_atomic_delete_owner_mismatch",
            log_type = "security",
            file_name = %file_name,
            requested_key_id = %key_id,
            requested_user_id = %user_id,
            "gateway refused to delete a Gemini file mapping after its owner changed"
        );
        return Ok(());
    }
    cache_delete_key(
        state,
        gemini_file_mapping_cache_key(file_name.as_str()).as_str(),
    )
    .await?;
    Ok(())
}

pub async fn sync_codex_quota_from_response_headers<H: OrchestrationHost>(
    state: &H,
    report_context: Option<&Value>,
    headers: &BTreeMap<String, String>,
) -> Result<bool, ContractError> {
    let now_unix_secs = current_unix_secs();
    let observed_at_unix_secs = report_context_u64(
        report_context,
        "provider_response_headers_observed_at_unix_ms",
    )
    .map(|value| value / 1_000)
    .filter(|value| *value > 0)
    .unwrap_or(now_unix_secs);
    let request_started_at_unix_ms =
        report_context_u64(report_context, "provider_request_started_at_unix_ms");
    let request_order_id = report_context_string(report_context, "provider_request_order_id");
    let observed_reset_generation =
        report_context_u64(report_context, "codex_quota_reset_generation");
    let observed_credential_generation =
        report_context_string(report_context, "codex_credential_generation");
    let provider_headers = report_context_provider_response_headers(report_context);
    let parsed_from_provider_headers = provider_headers.as_ref().and_then(|headers| {
        admin_provider_quota_pure::parse_codex_usage_headers(headers, observed_at_unix_secs)
    });
    let Some(parsed) = parsed_from_provider_headers.or_else(|| {
        admin_provider_quota_pure::parse_codex_usage_headers(headers, observed_at_unix_secs)
    }) else {
        return Ok(false);
    };
    sync_codex_quota_metadata_with_observation(
        state,
        report_context,
        parsed,
        "response_headers",
        observed_at_unix_secs,
        request_started_at_unix_ms,
        request_order_id,
        observed_reset_generation,
        observed_credential_generation,
    )
    .await
}

/// Passive sampling of Anthropic's `anthropic-ratelimit-unified-*` response headers into the
/// `claude_code` quota metadata, so the 5H / weekly windows stay fresh between active refreshes.
async fn sync_claude_code_quota_from_response_headers<H: OrchestrationHost>(
    state: &H,
    report_context: Option<&Value>,
    headers: &BTreeMap<String, String>,
) -> Result<bool, ContractError> {
    let observed_at_unix_secs = report_context_u64(
        report_context,
        "provider_response_headers_observed_at_unix_ms",
    )
    .map(|value| value / 1_000)
    .filter(|value| *value > 0)
    .unwrap_or_else(current_unix_secs);
    let parsed = report_context_provider_response_headers(report_context)
        .and_then(|headers| {
            admin_provider_quota_pure::parse_claude_code_usage_headers(
                &headers,
                observed_at_unix_secs,
            )
        })
        .or_else(|| {
            admin_provider_quota_pure::parse_claude_code_usage_headers(
                headers,
                observed_at_unix_secs,
            )
        });
    let Some(parsed) = parsed else {
        return Ok(false);
    };
    let Some(key_id) = report_context_key_id(report_context) else {
        return Ok(false);
    };

    for attempt in 0..RUNTIME_METADATA_CAS_MAX_ATTEMPTS {
        let Some(key) = state
            .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
            .await?
            .into_iter()
            .next()
        else {
            return Ok(false);
        };
        let Some(provider) = state
            .read_provider_catalog_providers_by_ids(std::slice::from_ref(&key.provider_id))
            .await?
            .into_iter()
            .next()
        else {
            return Ok(false);
        };
        if !provider
            .provider_type
            .trim()
            .eq_ignore_ascii_case("claude_code")
        {
            return Ok(false);
        }

        let expected_namespace_value =
            upstream_metadata_namespace_value(key.upstream_metadata.as_ref(), "claude_code");
        let mut bucket = expected_namespace_value
            .as_ref()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        // Never let an older observation overwrite a newer active refresh.
        if bucket
            .get("updated_at")
            .and_then(admin_provider_quota_pure::coerce_json_u64)
            .is_some_and(|stored| stored > observed_at_unix_secs)
        {
            return Ok(false);
        }
        let Some(patch) = parsed.as_object() else {
            return Ok(false);
        };
        // Headers can describe only some windows; absent windows keep their stored value.
        for (field, value) in patch {
            bucket.insert(field.clone(), value.clone());
        }
        let next_bucket = Value::Object(bucket);
        if expected_namespace_value.as_ref() == Some(&next_bucket) {
            return Ok(false);
        }

        let updated_upstream_metadata = merge_metadata_object(
            key.upstream_metadata.as_ref(),
            "claude_code",
            next_bucket.clone(),
        );
        let updated_status_snapshot = sync_provider_key_quota_status_snapshot(
            key.status_snapshot.as_ref(),
            provider.provider_type.as_str(),
            updated_upstream_metadata.as_ref(),
            "response_headers",
        );
        let updated = state
            .update_provider_catalog_key_runtime_metadata(
                &ProviderCatalogKeyRuntimeMetadataUpdate {
                    key_id: key_id.clone(),
                    namespace: "claude_code".to_string(),
                    expected_upstream_metadata_value: expected_namespace_value,
                    upstream_metadata_value: next_bucket,
                    status_snapshot_patch: quota_status_snapshot_patch(
                        updated_status_snapshot.as_ref(),
                    ),
                    updated_at: Some(now_instant(observed_at_unix_secs)),
                },
            )
            .await?;
        if updated {
            return Ok(true);
        }
        if attempt + 1 < RUNTIME_METADATA_CAS_MAX_ATTEMPTS {
            let backoff_us = 50_u64.saturating_mul((attempt + 1) as u64).min(1_000);
            tokio::time::sleep(Duration::from_micros(backoff_us)).await;
        }
    }
    Ok(false)
}

async fn sync_codex_websocket_quota_from_stream_payload<H: OrchestrationHost>(
    state: &H,
    payload: &GatewayStreamReportRequest,
) -> Result<Option<bool>, ContractError> {
    let now_unix_secs = current_unix_secs();
    let parsed = codex_websocket_quota_from_report_context(payload.report_context.as_ref())
        .or_else(|| codex_websocket_quota_from_stream_payload(payload, now_unix_secs));
    let Some(parsed) = parsed else {
        return Ok(None);
    };
    Ok(Some(
        sync_codex_quota_metadata(
            state,
            payload.report_context.as_ref(),
            parsed,
            "websocket_response_body",
        )
        .await?,
    ))
}

async fn sync_codex_quota_metadata<H: OrchestrationHost>(
    state: &H,
    report_context: Option<&Value>,
    parsed: Value,
    source: &'static str,
) -> Result<bool, ContractError> {
    let observed_at_unix_secs = parsed
        .get("updated_at")
        .and_then(admin_provider_quota_pure::coerce_json_u64)
        .filter(|value| *value > 0)
        .unwrap_or_else(current_unix_secs);
    let request_started_at_unix_ms =
        report_context_u64(report_context, "provider_request_started_at_unix_ms");
    let request_order_id = report_context_string(report_context, "provider_request_order_id");
    let observed_reset_generation =
        report_context_u64(report_context, "codex_quota_reset_generation");
    let observed_credential_generation =
        report_context_string(report_context, "codex_credential_generation");
    sync_codex_quota_metadata_with_observation(
        state,
        report_context,
        parsed,
        source,
        observed_at_unix_secs,
        request_started_at_unix_ms,
        request_order_id,
        observed_reset_generation,
        observed_credential_generation,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn sync_codex_quota_metadata_with_observation<H: OrchestrationHost>(
    state: &H,
    report_context: Option<&Value>,
    parsed: Value,
    source: &'static str,
    observed_at_unix_secs: u64,
    request_started_at_unix_ms: Option<u64>,
    request_order_id: Option<&str>,
    observed_reset_generation: Option<u64>,
    observed_credential_generation: Option<&str>,
) -> Result<bool, ContractError> {
    if admin_provider_quota_pure::codex_rate_limit_metadata_exhausted(&parsed) {
        if let Err(error) =
            install_codex_quota_exhaustion_breaker(state, report_context, &parsed, source).await
        {
            log_codex_quota_breaker_install_failure(&error);
        }
    }

    let key_id = match report_context_key_id(report_context) {
        Some(value) => value,
        None => return Ok(false),
    };
    // Runtime headers can be partial (for example only the primary window),
    // so absence never authoritatively removes another stored window.
    let coverage = admin_provider_quota_pure::CodexQuotaWindowCoverage::Patch;

    for attempt in 0..RUNTIME_METADATA_CAS_MAX_ATTEMPTS {
        let Some(key) = state
            .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
            .await?
            .into_iter()
            .next()
        else {
            return Ok(false);
        };

        let Some(provider) = state
            .read_provider_catalog_providers_by_ids(std::slice::from_ref(&key.provider_id))
            .await?
            .into_iter()
            .next()
        else {
            return Ok(false);
        };
        if !provider.provider_type.trim().eq_ignore_ascii_case("codex") {
            return Ok(false);
        }

        let expected_namespace_value =
            upstream_metadata_namespace_value(key.upstream_metadata.as_ref(), "codex");
        let Some(outcome) = admin_provider_quota_pure::merge_codex_quota_metadata_snapshot(
            expected_namespace_value.as_ref(),
            &parsed,
            admin_provider_quota_pure::CodexQuotaMergeContext {
                observed_at_unix_secs,
                request_started_at_unix_ms,
                request_order_id,
                observed_reset_generation,
                authoritative_reset_generation: None,
                observed_credential_generation,
                account_reset_fence_id: None,
                coverage,
            },
        ) else {
            return Ok(false);
        };
        if !outcome.changed {
            return Ok(false);
        }
        let next_codex = outcome.metadata;
        let updated_upstream_metadata =
            merge_metadata_object(key.upstream_metadata.as_ref(), "codex", next_codex.clone());
        let updated_status_snapshot = sync_provider_key_quota_status_snapshot(
            key.status_snapshot.as_ref(),
            provider.provider_type.as_str(),
            updated_upstream_metadata.as_ref(),
            source,
        );
        let updated = state
            .update_provider_catalog_key_runtime_metadata(
                &ProviderCatalogKeyRuntimeMetadataUpdate {
                    key_id: key_id.clone(),
                    namespace: "codex".to_string(),
                    expected_upstream_metadata_value: expected_namespace_value,
                    upstream_metadata_value: next_codex,
                    status_snapshot_patch: quota_status_snapshot_patch(
                        updated_status_snapshot.as_ref(),
                    ),
                    updated_at: Some(now_instant(observed_at_unix_secs)),
                },
            )
            .await?;
        if updated {
            return Ok(true);
        }
        if attempt + 1 < RUNTIME_METADATA_CAS_MAX_ATTEMPTS {
            let backoff_us = 50_u64.saturating_mul((attempt + 1) as u64).min(1_000);
            tokio::time::sleep(Duration::from_micros(backoff_us)).await;
        }
    }
    Ok(false)
}

pub async fn sync_codex_websocket_quota_metadata<H: OrchestrationHost>(
    state: &H,
    report_context: Option<&Value>,
    parsed: Value,
) -> Result<bool, ContractError> {
    sync_codex_quota_metadata(state, report_context, parsed, "websocket_response_body").await
}

/// Hook for the app's suite: the report path used to keep per-namespace caches
/// here, and the tests still clear them between cases.
///
/// Deliberately *not* `#[cfg(test)]`: this crate's `test` cfg is not the app's,
/// so gating it here would remove the function from exactly the build that calls
/// it. There is nothing to clear today, so it stays a no-op.
pub fn clear_local_report_effect_caches_for_tests() {}
