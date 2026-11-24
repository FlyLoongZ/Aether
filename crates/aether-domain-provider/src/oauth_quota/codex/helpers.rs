use super::*;

pub(crate) fn codex_reset_refresh_succeeded(payload: Option<&Value>, key_id: &str) -> bool {
    payload
        .and_then(|payload| payload.get("results"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .find(|item| item.get("key_id").and_then(Value::as_str) == Some(key_id))
        .and_then(|item| item.get("status"))
        .and_then(Value::as_str)
        .is_some_and(|status| status.eq_ignore_ascii_case("success"))
}

pub(crate) async fn codex_reset_fence_is_still_pending<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    expected_credential: &ProviderOAuthCredentialFence,
    reset_fence: &crate::oauth_quota::shared::CodexAccountResetFence,
) -> Result<bool, ContractError> {
    let Some(key) = state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await?
        .into_iter()
        .next()
    else {
        return Ok(false);
    };
    if key.encrypted_auth_config.as_deref()
        != Some(expected_credential.encrypted_auth_config.as_str())
        || key.encrypted_api_key != expected_credential.credential.encrypted_api_key
        || key.auth_type != expected_credential.credential.auth_type
        || key.provider_id != expected_credential.credential.provider_id
    {
        return Ok(false);
    }
    let provider_type_matches = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&key.provider_id))
        .await?
        .into_iter()
        .next()
        .is_some_and(|provider| {
            provider.provider_type == expected_credential.credential.provider_type
        });
    if !provider_type_matches {
        return Ok(false);
    }

    let codex = key
        .upstream_metadata
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|metadata| metadata.get("codex"))
        .and_then(Value::as_object);
    Ok(codex.is_some_and(|codex| {
        codex
            .get(aether_domain_values::provider::quota::CODEX_QUOTA_ACCOUNT_RESET_FENCE_ID_KEY)
            .and_then(Value::as_str)
            == Some(reset_fence.id.as_str())
            && codex
                .get(aether_domain_values::provider::quota::CODEX_QUOTA_ACCOUNT_RESET_GENERATION_KEY)
                .and_then(aether_domain_values::provider::quota::coerce_json_u64)
                == Some(reset_fence.generation)
            && codex
                .get(
                    aether_domain_values::provider::quota::CODEX_QUOTA_ACCOUNT_RESET_PENDING_GENERATION_KEY,
                )
                .and_then(aether_domain_values::provider::quota::coerce_json_u64)
                == Some(reset_fence.generation)
            && codex
                .get(aether_domain_values::provider::quota::CODEX_QUOTA_ACCOUNT_RESET_PENDING_KEY)
                .and_then(Value::as_bool)
                == Some(true)
    }))
}

pub(crate) async fn refresh_codex_quota_after_reset_until_settled<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    endpoint: &StoredProviderCatalogEndpoint,
    key: &StoredProviderCatalogKey,
    reset_fence: &crate::oauth_quota::shared::CodexAccountResetFence,
    expected_credential: &ProviderOAuthCredentialFence,
) -> Result<Option<Value>, ContractError> {
    let mut latest_payload = None;
    for attempt in 0..=CODEX_RESET_QUOTA_RECONCILIATION_DELAYS_MS.len() {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(
                CODEX_RESET_QUOTA_RECONCILIATION_DELAYS_MS[attempt - 1],
            ))
            .await;
        }
        if !codex_reset_fence_is_still_pending(state, &key.id, expected_credential, reset_fence)
            .await?
        {
            break;
        }

        let payload = refresh_codex_provider_quota_locally_with_reset_fence(
            state,
            provider,
            endpoint,
            vec![key.clone()],
            None,
            Some(reset_fence.id.as_str()),
            Some(reset_fence.generation),
            Some(expected_credential),
        )
        .await?;
        let refresh_succeeded = codex_reset_refresh_succeeded(payload.as_ref(), &key.id);
        latest_payload = payload;
        if !refresh_succeeded
            || !codex_reset_fence_is_still_pending(state, &key.id, expected_credential, reset_fence)
                .await?
        {
            break;
        }
    }
    Ok(latest_payload)
}

pub(crate) fn merge_codex_quota_metadata(
    header_metadata: Option<&serde_json::Value>,
    body_metadata: &serde_json::Value,
) -> serde_json::Value {
    let mut merged = header_metadata
        .and_then(serde_json::Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(body_object) = body_metadata.as_object() {
        for (key, value) in body_object {
            merged.insert(key.clone(), value.clone());
        }
    }
    serde_json::Value::Object(merged)
}

pub(crate) fn codex_quota_window_coverage(
    body_json: Option<&Value>,
) -> aether_domain_values::provider::quota::CodexQuotaWindowCoverage {
    let body = body_json.and_then(Value::as_object);
    let has_account_snapshot = body
        .and_then(|body| body.get("rate_limit"))
        .and_then(Value::as_object)
        .is_some();
    let has_spark_snapshot = body
        .and_then(|body| body.get("additional_rate_limits"))
        .and_then(Value::as_array)
        .is_some();

    match (has_account_snapshot, has_spark_snapshot) {
        (true, true) => {
            aether_domain_values::provider::quota::CodexQuotaWindowCoverage::FullSnapshot
        }
        (true, false) => {
            aether_domain_values::provider::quota::CodexQuotaWindowCoverage::AccountSnapshot
        }
        _ => aether_domain_values::provider::quota::CodexQuotaWindowCoverage::Patch,
    }
}

pub(crate) fn truncate_codex_reset_credit_detail_error(message: impl Into<String>) -> String {
    let message = message.into();
    let mut sanitized = message.replace('\n', " ");
    if sanitized.len() > 240 {
        let mut truncate_at = 240;
        while !sanitized.is_char_boundary(truncate_at) {
            truncate_at -= 1;
        }
        sanitized.truncate(truncate_at);
        sanitized.push('…');
    }
    sanitized
}

/// The one sentence a reset-credit caller may see about a failed re-refresh. The upstream text may
/// quote a URL with a password in it, so nothing but one of these three fixed sentences leaves this
/// function. A `ContractError` carries only the message, so the keyword classifier decides.
pub(crate) fn safe_codex_quota_refresh_error(error: &ContractError) -> &'static str {
    let message = match error {
        ContractError::Client { message, .. } | ContractError::Internal(message) => {
            message.as_str()
        }
    };
    let lower = message.to_ascii_lowercase();
    if lower.contains("timeout") || lower.contains("timed out") {
        "Quota refresh timed out"
    } else if [
        "connection",
        "connect",
        "dns",
        "network",
        "proxy",
        "socket",
        "tls",
        "certificate",
        "transport",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
    {
        "Quota refresh connection failed"
    } else {
        "Quota refresh failed"
    }
}

pub(crate) fn merge_codex_reset_credit_detail_metadata(
    codex_metadata: &mut Map<String, Value>,
    detail_metadata: &Value,
) {
    let Some(detail_reset_credits) = detail_metadata
        .get("reset_credits")
        .and_then(Value::as_object)
    else {
        return;
    };
    let mut reset_credits = codex_metadata
        .get("reset_credits")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    for (key, value) in detail_reset_credits {
        reset_credits.insert(key.clone(), value.clone());
    }
    codex_metadata.insert("reset_credits".to_string(), Value::Object(reset_credits));
}

pub(crate) fn mark_codex_reset_credit_detail_failed(
    codex_metadata: &mut Map<String, Value>,
    updated_at: u64,
    detail_error: impl Into<String>,
) {
    let mut reset_credits = codex_metadata
        .get("reset_credits")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    reset_credits.insert("updated_at".to_string(), json!(updated_at));
    reset_credits.insert("detail_source".to_string(), json!("wham_readonly"));
    reset_credits.insert("detail_status".to_string(), json!("failed"));
    reset_credits.insert(
        "detail_error".to_string(),
        json!(truncate_codex_reset_credit_detail_error(detail_error)),
    );
    reset_credits
        .entry("credits".to_string())
        .or_insert_with(|| json!([]));
    codex_metadata.insert("reset_credits".to_string(), Value::Object(reset_credits));
}

pub(crate) async fn enrich_codex_reset_credit_details<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    transport: &AdminGatewayProviderTransportSnapshot,
    resolved_oauth_auth: Option<(String, String)>,
    proxy_override: Option<&ProxySnapshot>,
    codex_metadata: &mut Map<String, Value>,
    now_unix_secs: u64,
) -> Result<(), ContractError> {
    let request_spec = match build_codex_reset_credits_request_spec(transport, resolved_oauth_auth)
    {
        Ok(request_spec) => request_spec,
        Err(message) => {
            mark_codex_reset_credit_detail_failed(codex_metadata, now_unix_secs, message);
            return Ok(());
        }
    };

    let result =
        match execute_codex_reset_credit_plan(state, transport, request_spec, proxy_override)
            .await?
        {
            ProviderQuotaExecutionOutcome::Response(result) => *result,
            ProviderQuotaExecutionOutcome::Failure(_) => {
                mark_codex_reset_credit_detail_failed(
                    codex_metadata,
                    now_unix_secs,
                    "reset credit detail 请求执行失败".to_string(),
                );
                return Ok(());
            }
        };

    if result.status_code != 200 {
        mark_codex_reset_credit_detail_failed(
            codex_metadata,
            now_unix_secs,
            format!("reset credit detail 返回状态码 {}", result.status_code),
        );
        return Ok(());
    }

    let Some(body_json) = result
        .body
        .as_ref()
        .and_then(|body| body.json_body.as_ref())
    else {
        mark_codex_reset_credit_detail_failed(
            codex_metadata,
            now_unix_secs,
            "无法解析 reset credit detail 响应",
        );
        return Ok(());
    };
    if let Some(detail_metadata) =
        parse_codex_wham_reset_credits_detail_response(body_json, now_unix_secs)
    {
        merge_codex_reset_credit_detail_metadata(codex_metadata, &detail_metadata);
    } else {
        mark_codex_reset_credit_detail_failed(
            codex_metadata,
            now_unix_secs,
            "reset credit detail 响应为空",
        );
    }

    Ok(())
}

pub(crate) fn codex_oauth_refresh_issue_reason(reason: Option<&str>) -> bool {
    reason.is_some_and(|reason| {
        reason
            .lines()
            .map(str::trim)
            .any(|line| line.starts_with("[OAUTH_EXPIRED]") || line.starts_with("[REFRESH_FAILED]"))
    })
}

pub(crate) fn codex_consume_success_status(outcome: &str) -> &'static str {
    match outcome {
        "reset" | "already_redeemed" => "success",
        "nothing_to_reset" | "no_credit" => "noop",
        _ => "unknown",
    }
}

pub(crate) fn codex_reset_credit_outcome_allows_usage_drop(outcome: &str) -> bool {
    matches!(outcome, "reset" | "already_redeemed")
}

pub(crate) fn codex_extract_refresh_result_fields(
    refresh_payload: Option<&Value>,
    key_id: &str,
) -> (String, Option<String>, Option<Value>, Option<Value>) {
    let Some(result) = refresh_payload
        .and_then(|payload| payload.get("results"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .find(|item| item.get("key_id").and_then(Value::as_str) == Some(key_id))
    else {
        return (
            "failed".to_string(),
            Some("刷新结果中缺少当前 key".to_string()),
            None,
            None,
        );
    };

    let status = result
        .get("status")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let refresh_status = if status.eq_ignore_ascii_case("success") {
        "success"
    } else {
        "failed"
    }
    .to_string();
    let refresh_error = if refresh_status == "success" {
        None
    } else {
        result
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
    };
    (
        refresh_status,
        refresh_error,
        result.get("metadata").cloned(),
        result.get("quota_snapshot").cloned(),
    )
}

pub(crate) async fn finish_codex_reset_replay<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    endpoint: &StoredProviderCatalogEndpoint,
    key: &StoredProviderCatalogKey,
    credential: &ProviderOAuthCredentialFence,
    terminal: CodexAccountResetTerminal,
) -> Result<(StatusCode, Value), ContractError> {
    let mut refresh_status = "skipped".to_string();
    let mut refresh_error = None;
    let mut metadata = None;
    let mut quota_snapshot = None;
    if codex_reset_credit_outcome_allows_usage_drop(&terminal.outcome) {
        let fence = crate::oauth_quota::shared::CodexAccountResetFence {
            unix_ms: aether_contracts::unix_time::current_unix_ms(),
            id: format!("reset:{}", terminal.idempotency_key),
            generation: terminal.generation,
        };
        if codex_reset_fence_is_still_pending(state, &key.id, credential, &fence).await? {
            match refresh_codex_quota_after_reset_until_settled(
                state, provider, endpoint, key, &fence, credential,
            )
            .await
            {
                Ok(payload) => {
                    (refresh_status, refresh_error, metadata, quota_snapshot) =
                        codex_extract_refresh_result_fields(payload.as_ref(), &key.id);
                }
                Err(err) => {
                    refresh_status = "failed".to_string();
                    refresh_error = Some(safe_codex_quota_refresh_error(&err).to_string());
                }
            }
        }
    }
    let mut payload = Map::new();
    payload.insert("key_id".to_string(), json!(key.id));
    payload.insert(
        "status".to_string(),
        json!(codex_consume_success_status(&terminal.outcome)),
    );
    payload.insert("outcome".to_string(), json!(terminal.outcome));
    payload.insert(
        "idempotency_key".to_string(),
        json!(terminal.idempotency_key),
    );
    payload.insert("replay".to_string(), json!(true));
    payload.insert("refresh_status".to_string(), json!(refresh_status));
    if let Some(refresh_error) = refresh_error {
        payload.insert("refresh_error".to_string(), json!(refresh_error));
    }
    if let Some(metadata) = metadata {
        payload.insert(
            "metadata".to_string(),
            admin_provider_metadata_bucket_safe_json("codex", Some(&metadata)),
        );
    }
    if let Some(quota_snapshot) = quota_snapshot {
        payload.insert("quota_snapshot".to_string(), quota_snapshot);
    }
    Ok((StatusCode::OK, Value::Object(payload)))
}

