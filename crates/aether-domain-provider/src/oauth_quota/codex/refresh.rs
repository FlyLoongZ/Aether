use super::*;

pub async fn refresh_codex_provider_quota_locally<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    endpoint: &StoredProviderCatalogEndpoint,
    keys: Vec<StoredProviderCatalogKey>,
    proxy_override: Option<ProxySnapshot>,
) -> Result<Option<serde_json::Value>, ContractError> {
    refresh_codex_provider_quota_locally_with_reset_fence(
        state,
        provider,
        endpoint,
        keys,
        proxy_override,
        None,
        None,
        None,
    )
    .await
}

pub(super) async fn refresh_codex_provider_quota_locally_with_reset_fence<
    H: ProviderHost + ?Sized,
>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    endpoint: &StoredProviderCatalogEndpoint,
    keys: Vec<StoredProviderCatalogKey>,
    proxy_override: Option<ProxySnapshot>,
    account_reset_fence_id: Option<&str>,
    authoritative_reset_generation: Option<u64>,
    expected_reset_credential: Option<&ProviderOAuthCredentialFence>,
) -> Result<Option<serde_json::Value>, ContractError> {
    let mut results = Vec::new();
    let mut success_count = 0usize;
    let mut failed_count = 0usize;
    let mut auto_removed_count = 0usize;
    let mut refresh_fixed_count = 0usize;
    let mut refresh_failed_retained_count = 0usize;
    let mut auto_removed_hard_banned_count = 0usize;

    for key in keys {
        let had_oauth_refresh_issue =
            codex_oauth_refresh_issue_reason(key.oauth_invalid_reason.as_deref());
        let initial_transport = match state
            .read_provider_transport_snapshot(&provider.id, &endpoint.id, &key.id)
            .await?
        {
            Some(transport) => transport,
            None => {
                failed_count += 1;
                results.push(json!({
                    "key_id": key.id,
                    "key_name": key.name,
                    "status": "error",
                    "message": "Provider transport snapshot unavailable",
                }));
                continue;
            }
        };
        let is_oauth_managed = provider_key_is_oauth_managed(&key, provider.provider_type.as_str());
        let (transport, resolved_oauth_auth, quota_credential_fence) = if is_oauth_managed {
            match prepare_codex_oauth_request(state, &initial_transport).await? {
                CodexOAuthRequestPreparation::Ready {
                    transport,
                    auth,
                    credential_fence,
                } => (*transport, Some(auth), Some(credential_fence)),
                CodexOAuthRequestPreparation::MissingAuth => {
                    failed_count += 1;
                    results.push(json!({
                        "key_id": key.id,
                        "key_name": key.name,
                        "status": "error",
                        "message": "缺少 Codex OAuth 认证信息，请先重新授权/刷新 Token",
                    }));
                    continue;
                }
                CodexOAuthRequestPreparation::Conflict => {
                    if quota_key_auto_removed(state, &key.id).await? {
                        auto_removed_count += 1;
                        results.push(oauth_refresh_auto_removed_result(&key));
                    } else {
                        failed_count += 1;
                        results.push(json!({
                            "key_id": key.id,
                            "key_name": key.name,
                            "status": "error",
                            "message": "OAuth credential changed before quota refresh",
                        }));
                    }
                    continue;
                }
            }
        } else {
            (initial_transport, None, None)
        };
        if let Some(expected_reset_credential) = expected_reset_credential {
            if quota_credential_fence.as_ref() != Some(expected_reset_credential) {
                failed_count += 1;
                results.push(json!({
                    "key_id": key.id,
                    "key_name": key.name,
                    "status": "error",
                    "message": "Codex credential changed after reset credit was consumed",
                }));
                continue;
            }
        }
        let transport_codex_metadata = transport
            .key
            .upstream_metadata
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|metadata| metadata.get("codex"));
        let observed_reset_generation = authoritative_reset_generation.or_else(|| {
            Some(
                aether_domain_values::provider::quota::codex_quota_account_reset_generation(
                    transport_codex_metadata,
                ),
            )
        });
        let observed_credential_generation =
            aether_domain_values::provider::quota::codex_credential_generation(
                transport_codex_metadata,
            )
            .map(ToOwned::to_owned);

        let request_spec =
            match build_codex_quota_request_spec(&transport, resolved_oauth_auth.clone()) {
                Ok(request_spec) => request_spec,
                Err(message) => {
                    failed_count += 1;
                    results.push(json!({
                        "key_id": key.id,
                        "key_name": key.name,
                        "status": "error",
                        "message": message,
                    }));
                    continue;
                }
            };

        let quota_request_fallback_started_at_unix_ms =
            aether_contracts::unix_time::current_unix_ms();
        let quota_request_fallback_order_id = uuid::Uuid::now_v7().to_string();
        let result = match execute_codex_quota_plan(
            state,
            &transport,
            request_spec,
            proxy_override.as_ref(),
        )
        .await?
        {
            ProviderQuotaExecutionOutcome::Response(result) => *result,
            ProviderQuotaExecutionOutcome::Failure(_) => {
                failed_count += 1;
                results.push(json!({
                    "key_id": key.id,
                    "key_name": key.name,
                    "status": "error",
                    "message": "wham/usage 请求执行失败",
                    "status_code": 502,
                }));
                continue;
            }
        };
        let quota_response_fallback_observed_at_unix_ms =
            aether_contracts::unix_time::current_unix_ms();
        let quota_response_observation = result.response_observation.as_ref();
        let quota_request_started_at_unix_ms = quota_response_observation
            .map(|observation| observation.request_started_at_unix_ms)
            .unwrap_or(quota_request_fallback_started_at_unix_ms);
        let quota_response_observed_at_unix_ms = quota_response_observation
            .map(|observation| observation.response_headers_observed_at_unix_ms)
            .unwrap_or(quota_response_fallback_observed_at_unix_ms);
        let quota_request_order_id = quota_response_observation
            .map(|observation| observation.request_order_id.as_str())
            .unwrap_or(quota_request_fallback_order_id.as_str());
        let now_unix_secs = quota_response_observed_at_unix_ms / 1_000;

        let header_metadata = parse_codex_usage_headers(&result.headers, now_unix_secs);
        let mut metadata_update = header_metadata
            .as_ref()
            .map(|metadata| json!({ "codex": metadata }));
        let mut quota_window_coverage =
            aether_domain_values::provider::quota::CodexQuotaWindowCoverage::Patch;
        let (mut oauth_invalid_at, mut oauth_invalid_reason) = (None, None);
        let mut status = "error".to_string();
        let mut message = None::<String>;
        let mut status_code = Some(result.status_code);

        if result.status_code == 200 {
            if let Some(body_json) = result
                .body
                .as_ref()
                .and_then(|body| body.json_body.as_ref())
            {
                if let Some(parsed) = parse_codex_wham_usage_response(body_json, now_unix_secs) {
                    let mut codex_metadata =
                        match merge_codex_quota_metadata(header_metadata.as_ref(), &parsed) {
                            Value::Object(object) => object,
                            _ => Map::new(),
                        };
                    enrich_codex_reset_credit_details(
                        state,
                        &transport,
                        resolved_oauth_auth.clone(),
                        proxy_override.as_ref(),
                        &mut codex_metadata,
                        now_unix_secs,
                    )
                    .await?;
                    quota_window_coverage = codex_quota_window_coverage(Some(body_json));
                    metadata_update = Some(json!({
                        "codex": codex_metadata
                    }));
                    (oauth_invalid_at, oauth_invalid_reason) =
                        quota_refresh_success_invalid_state(&key);
                    status = "success".to_string();
                } else if metadata_update.is_some() {
                    (oauth_invalid_at, oauth_invalid_reason) =
                        quota_refresh_success_invalid_state(&key);
                    status = "success".to_string();
                } else {
                    status = "no_metadata".to_string();
                    message = Some("响应中未包含限额信息".to_string());
                }
            } else {
                message = Some("无法解析 wham/usage API 响应".to_string());
            }
        } else {
            let err_msg = extract_execution_error_message(&result);
            message = Some(format!("wham/usage API 返回状态码 {}", result.status_code));

            match result.status_code {
                401 => {
                    let (at, reason) = codex_build_invalid_state(
                        &key,
                        codex_structured_invalid_reason(401, err_msg.as_deref()),
                        now_unix_secs,
                    );
                    oauth_invalid_at = at;
                    oauth_invalid_reason = reason;
                    status = "auth_invalid".to_string();
                }
                402 => {
                    if codex_looks_like_workspace_deactivated(err_msg.as_deref()) {
                        quota_window_coverage =
                            aether_domain_values::provider::quota::CodexQuotaWindowCoverage::Patch;
                        let mut codex_meta = metadata_update
                            .as_ref()
                            .and_then(|value| value.get("codex"))
                            .and_then(serde_json::Value::as_object)
                            .cloned()
                            .unwrap_or_default();
                        codex_meta.insert("updated_at".to_string(), json!(now_unix_secs));
                        codex_meta.insert("account_disabled".to_string(), json!(true));
                        codex_meta.insert("reason".to_string(), json!("deactivated_workspace"));
                        codex_meta.insert("message".to_string(), json!("deactivated_workspace"));
                        let plan_type = transport
                            .key
                            .decrypted_auth_config
                            .as_deref()
                            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                            .and_then(|value| {
                                value
                                    .get("plan_type")
                                    .and_then(serde_json::Value::as_str)
                                    .map(ToOwned::to_owned)
                            });
                        if let Some(plan_type) = plan_type {
                            codex_meta
                                .entry("plan_type".to_string())
                                .or_insert_with(|| json!(plan_type.to_ascii_lowercase()));
                        }
                        metadata_update = Some(json!({ "codex": codex_meta }));
                        let (at, reason) = codex_build_invalid_state(
                            &key,
                            codex_structured_invalid_reason(402, err_msg.as_deref()),
                            now_unix_secs,
                        );
                        oauth_invalid_at = at;
                        oauth_invalid_reason = reason;
                        status = "workspace_deactivated".to_string();
                    } else {
                        quota_window_coverage =
                            aether_domain_values::provider::quota::CodexQuotaWindowCoverage::Patch;
                        let plan_type = transport
                            .key
                            .decrypted_auth_config
                            .as_deref()
                            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                            .and_then(|value| {
                                value
                                    .get("plan_type")
                                    .and_then(serde_json::Value::as_str)
                                    .map(ToOwned::to_owned)
                            });
                        metadata_update = Some(json!({
                            "codex": build_codex_quota_exhausted_fallback_metadata(
                                plan_type.as_deref(),
                                now_unix_secs,
                            )
                        }));
                        (oauth_invalid_at, oauth_invalid_reason) =
                            quota_refresh_success_invalid_state(&key);
                        status = "quota_exhausted".to_string();
                    }
                }
                403 => {
                    let candidate_reason = if codex_looks_like_token_invalidated(err_msg.as_deref())
                        || codex_looks_like_token_expired(err_msg.as_deref())
                    {
                        codex_structured_invalid_reason(403, err_msg.as_deref())
                    } else {
                        codex_soft_request_failure_reason(403, err_msg.as_deref())
                    };
                    let (at, reason) =
                        codex_build_invalid_state(&key, candidate_reason, now_unix_secs);
                    oauth_invalid_at = at;
                    oauth_invalid_reason = reason;
                    status = "forbidden".to_string();
                }
                _ => {}
            }
        }

        let persisted = if let Some(expected_credential) = quota_credential_fence.as_ref() {
            persist_fenced_provider_quota_refresh_state(
                state,
                &key.id,
                expected_credential.encrypted_auth_config.as_str(),
                metadata_update.as_ref(),
                oauth_invalid_at,
                oauth_invalid_reason.clone(),
                aether_domain_values::provider::quota::CodexQuotaMergeContext {
                    observed_at_unix_secs: now_unix_secs,
                    request_started_at_unix_ms: Some(quota_request_started_at_unix_ms),
                    request_order_id: Some(quota_request_order_id),
                    observed_reset_generation,
                    authoritative_reset_generation,
                    observed_credential_generation: observed_credential_generation.as_deref(),
                    account_reset_fence_id,
                    coverage: quota_window_coverage,
                },
                &expected_credential.credential,
            )
            .await?
        } else {
            persist_codex_provider_quota_refresh_state(
                state,
                &key.id,
                metadata_update.as_ref(),
                aether_domain_values::provider::quota::CodexQuotaMergeContext {
                    observed_at_unix_secs: now_unix_secs,
                    request_started_at_unix_ms: Some(quota_request_started_at_unix_ms),
                    request_order_id: Some(quota_request_order_id),
                    observed_reset_generation,
                    authoritative_reset_generation,
                    observed_credential_generation: observed_credential_generation.as_deref(),
                    account_reset_fence_id,
                    coverage: quota_window_coverage,
                },
            )
            .await?
        };
        if !persisted {
            failed_count += 1;
            results.push(json!({
                "key_id": key.id,
                "key_name": key.name,
                "status": "error",
                "message": "Key 状态写入失败",
            }));
            continue;
        }
        let persisted_key = state
            .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key.id))
            .await?
            .into_iter()
            .next();
        let persisted_codex_metadata = persisted_key
            .as_ref()
            .and_then(|key| key.upstream_metadata.as_ref())
            .and_then(serde_json::Value::as_object)
            .and_then(|metadata| metadata.get("codex"))
            .cloned();
        if let Some(codex_metadata) = persisted_codex_metadata.as_ref() {
            metadata_update = Some(json!({"codex": codex_metadata}));
        }
        let persisted_codex_object = persisted_codex_metadata
            .as_ref()
            .and_then(serde_json::Value::as_object);
        let request_owns_persisted_oauth_state = quota_credential_fence.is_none()
            || (persisted_codex_object
                .and_then(|codex| codex.get("oauth_state_request_started_at_unix_ms"))
                .and_then(aether_domain_values::provider::quota::coerce_json_u64)
                == Some(quota_request_started_at_unix_ms)
                && persisted_codex_object
                    .and_then(|codex| codex.get("oauth_state_request_id"))
                    .and_then(serde_json::Value::as_str)
                    == Some(quota_request_order_id));
        let credential_cas_delete = quota_credential_fence.as_ref().map(|credential_fence| {
            ProviderCatalogKeyOAuthCredentialCasDelete {
                key_id: key.id.clone(),
                expected_encrypted_auth_config: Some(
                    credential_fence.encrypted_auth_config.clone(),
                ),
                expected_credential: credential_fence.credential.clone(),
                expected_upstream_metadata_namespace: Some(
                    ProviderCatalogUpstreamMetadataNamespaceExpectation {
                        namespace: "codex".to_string(),
                        expected_value: persisted_codex_metadata.clone(),
                    },
                ),
            }
        });
        let should_auto_remove_hard_banned = request_owns_persisted_oauth_state
            && provider_auto_remove_banned_keys(provider.config.as_ref())
            && should_auto_remove_oauth_invalid_key(
                persisted_key.as_ref().unwrap_or(&key),
                persisted_key
                    .as_ref()
                    .and_then(|key| key.oauth_invalid_reason.as_deref()),
                matches!(status_code, Some(401 | 403)),
                now_unix_secs,
            );
        let auto_removed_hard_banned = if should_auto_remove_hard_banned {
            match credential_cas_delete.as_ref() {
                Some(delete) => {
                    state
                        .compare_and_delete_provider_catalog_key_oauth_credential(delete)
                        .await?
                }
                None => false,
            }
        } else {
            false
        };
        if auto_removed_hard_banned {
            auto_removed_count += 1;
            auto_removed_hard_banned_count += 1;
        }
        let auto_removed_quota_exhausted = if !auto_removed_hard_banned
            && request_owns_persisted_oauth_state
            && status == "quota_exhausted"
            && provider_auto_remove_quota_exhausted_keys(provider.config.as_ref())
        {
            match credential_cas_delete.as_ref() {
                Some(delete) => {
                    state
                        .compare_and_delete_provider_catalog_key_oauth_credential(delete)
                        .await?
                }
                None => false,
            }
        } else {
            false
        };
        if auto_removed_quota_exhausted {
            auto_removed_count += 1;
            status = "quota_exhausted".to_string();
        }
        let auto_removed = auto_removed_hard_banned || auto_removed_quota_exhausted;
        if auto_removed {
            let deleted_key_ids = [key.id.clone()];
            state
                .cleanup_deleted_provider_catalog_refs(&provider.id, false, &[], &deleted_key_ids)
                .await?;
        }
        let refresh_fixed =
            status == "success" && had_oauth_refresh_issue && oauth_invalid_reason.is_none();
        if refresh_fixed {
            refresh_fixed_count += 1;
        }
        let refresh_failed_retained =
            status != "success" && oauth_invalid_reason.is_some() && !auto_removed;
        if refresh_failed_retained {
            refresh_failed_retained_count += 1;
        }

        if status == "success" {
            success_count += 1;
        } else {
            failed_count += 1;
        }

        let mut payload = serde_json::Map::new();
        payload.insert("key_id".to_string(), json!(key.id));
        payload.insert("key_name".to_string(), json!(key.name));
        payload.insert("status".to_string(), json!(status));
        if let Some(message) = message {
            payload.insert("message".to_string(), json!(message));
        }
        if let Some(status_code) = status_code.take() {
            if status_code != 200 {
                payload.insert("status_code".to_string(), json!(status_code));
            }
        }
        if let Some(metadata_update) = metadata_update
            .as_ref()
            .and_then(|value| value.get("codex"))
        {
            payload.insert(
                "metadata".to_string(),
                admin_provider_metadata_bucket_safe_json("codex", Some(metadata_update)),
            );
        }
        if let Some(quota_snapshot) = build_quota_snapshot_payload(
            "codex",
            persisted_key
                .as_ref()
                .and_then(|key| key.status_snapshot.as_ref()),
            metadata_update.as_ref(),
        ) {
            payload.insert("quota_snapshot".to_string(), quota_snapshot);
        }
        if auto_removed {
            payload.insert("auto_removed".to_string(), json!(true));
        }
        if auto_removed_hard_banned {
            payload.insert("auto_removed_hard_banned".to_string(), json!(true));
        }
        if auto_removed_quota_exhausted {
            payload.insert("auto_removed_quota_exhausted".to_string(), json!(true));
        }
        if refresh_fixed {
            payload.insert("refresh_fixed".to_string(), json!(true));
        }
        if refresh_failed_retained {
            payload.insert("refresh_failed_retained".to_string(), json!(true));
        }
        results.push(serde_json::Value::Object(payload));
    }

    Ok(Some(json!({
        "success": success_count,
        "failed": failed_count,
        "total": results.len(),
        "results": results,
        "auto_removed": auto_removed_count,
        "refresh_fixed": refresh_fixed_count,
        "refresh_failed_retained": refresh_failed_retained_count,
        "auto_removed_hard_banned": auto_removed_hard_banned_count,
    })))
}
