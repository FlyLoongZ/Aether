use super::*;

pub fn build_quota_snapshot_payload(
    provider_type: &str,
    current_status_snapshot: Option<&serde_json::Value>,
    metadata_update: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    let updated_snapshot = sync_provider_key_quota_status_snapshot(
        current_status_snapshot,
        provider_type,
        metadata_update,
        "refresh_api",
    )?;
    updated_snapshot.get("quota").cloned()
}

pub fn build_provider_quota_execution_plan(
    transport: &AdminGatewayProviderTransportSnapshot,
    spec: ProviderPoolQuotaRequestSpec,
    proxy: Option<ProxySnapshot>,
    transport_profile: Option<ResolvedTransportProfile>,
    timeouts: Option<ExecutionTimeouts>,
) -> ExecutionPlan {
    let ProviderPoolQuotaRequestSpec {
        request_id,
        provider_name,
        quota_kind: _,
        method,
        url,
        mut headers,
        content_type,
        json_body,
        client_api_format,
        provider_api_format,
        model_name,
    } = spec;
    force_provider_quota_redirects_disabled(&mut headers);
    let body = json_body
        .map(RequestBody::from_json)
        .unwrap_or(RequestBody {
            json_body: None,
            body_bytes_b64: None,
            body_ref: None,
        });
    ExecutionPlan {
        request_id,
        candidate_id: None,
        provider_name: Some(provider_name),
        provider_id: transport.provider.id.clone(),
        endpoint_id: transport.endpoint.id.clone(),
        key_id: transport.key.id.clone(),
        method,
        url,
        headers,
        content_type,
        content_encoding: None,
        body,
        stream: false,
        client_api_format,
        provider_api_format,
        model_name,
        proxy,
        transport_profile,
        timeouts,
    }
}

pub(crate) fn force_provider_quota_redirects_disabled(
    headers: &mut std::collections::BTreeMap<String, String>,
) {
    headers.retain(|name, _| !name.eq_ignore_ascii_case(EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER));
    headers.insert(
        EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER.to_string(),
        "false".to_string(),
    );
}

pub(crate) fn codex_reset_refresh_is_superseded(
    current: Option<&serde_json::Value>,
    context: admin_provider_quota_pure::CodexQuotaMergeContext<'_>,
) -> bool {
    let Some(incoming_fence_id) = context
        .account_reset_fence_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return false;
    };
    current
        .and_then(serde_json::Value::as_object)
        .and_then(|codex| {
            codex.get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_ID_KEY)
        })
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .is_some_and(|stored_fence_id| stored_fence_id != incoming_fence_id)
}

pub async fn persist_provider_quota_refresh_state<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    metadata_update: Option<&serde_json::Value>,
    oauth_invalid_at: Option<DateTime<Utc>>,
    oauth_invalid_reason: Option<String>,
    encrypted_auth_config: Option<String>,
) -> Result<bool, ContractError> {
    persist_provider_quota_refresh_state_after_read(
        state,
        key_id,
        metadata_update,
        oauth_invalid_at,
        oauth_invalid_reason,
        encrypted_auth_config,
        None,
        std::future::ready(()),
    )
    .await
}

pub async fn persist_credential_fenced_provider_quota_refresh_state<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    metadata_update: Option<&serde_json::Value>,
    oauth_invalid_at: Option<DateTime<Utc>>,
    oauth_invalid_reason: Option<String>,
    encrypted_auth_config: Option<String>,
    expected_credential_fence: &ProviderOAuthCredentialFence,
) -> Result<bool, ContractError> {
    persist_provider_quota_refresh_state_after_read(
        state,
        key_id,
        metadata_update,
        oauth_invalid_at,
        oauth_invalid_reason,
        encrypted_auth_config,
        Some(expected_credential_fence),
        std::future::ready(()),
    )
    .await
}

pub async fn persist_codex_provider_quota_refresh_state<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    metadata_update: Option<&serde_json::Value>,
    merge_context: admin_provider_quota_pure::CodexQuotaMergeContext<'_>,
) -> Result<bool, ContractError> {
    let Some(incoming_codex) = metadata_update.and_then(|value| value.get("codex")) else {
        return persist_provider_quota_refresh_state(
            state,
            key_id,
            metadata_update,
            None,
            None,
            None,
        )
        .await;
    };

    for attempt in 0..CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
        let Some(mut latest_key) = state
            .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
            .await?
            .into_iter()
            .next()
        else {
            return Ok(false);
        };
        let expected_codex = latest_key
            .upstream_metadata
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .and_then(|metadata| metadata.get("codex"))
            .cloned();
        if !admin_provider_quota_pure::codex_credential_generation_matches(
            expected_codex.as_ref(),
            merge_context.observed_credential_generation,
        ) {
            return Ok(true);
        }
        if codex_reset_refresh_is_superseded(expected_codex.as_ref(), merge_context) {
            return Ok(true);
        }
        let Some(outcome) = admin_provider_quota_pure::merge_codex_quota_metadata_snapshot(
            expected_codex.as_ref(),
            incoming_codex,
            merge_context,
        ) else {
            return Ok(false);
        };
        let merged_update = serde_json::json!({"codex": outcome.metadata.clone()});
        latest_key.upstream_metadata = Some(merge_upstream_metadata(
            latest_key.upstream_metadata.as_ref(),
            &merged_update,
        ));
        latest_key.status_snapshot = sync_provider_key_quota_status_snapshot(
            latest_key.status_snapshot.as_ref(),
            "codex",
            latest_key.upstream_metadata.as_ref(),
            "refresh_api",
        );
        latest_key.updated_at = Some(Utc::now());

        let persisted = state
            .update_provider_catalog_key_runtime_metadata(
                &ProviderCatalogKeyRuntimeMetadataUpdate {
                    key_id: key_id.to_string(),
                    namespace: "codex".to_string(),
                    expected_upstream_metadata_value: expected_codex,
                    upstream_metadata_value: outcome.metadata,
                    status_snapshot_patch: provider_quota_refresh_status_patch(
                        latest_key.status_snapshot.as_ref(),
                    ),
                    updated_at: latest_key.updated_at,
                },
            )
            .await?;
        if persisted {
            return Ok(true);
        }
        if attempt + 1 < CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
            let backoff_us = 50_u64.saturating_mul((attempt + 1) as u64).min(1_000);
            tokio::time::sleep(std::time::Duration::from_micros(backoff_us)).await;
        }
    }
    Ok(false)
}

/// Persist a Codex Agent Identity quota response only when the exact encrypted
/// auth_config used for the request is still installed. Metadata, OAuth state,
/// and their status projection share one repository CAS so a replacement cannot
/// receive any portion of an older response.
pub async fn persist_fenced_provider_quota_refresh_state<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    expected_encrypted_auth_config: &str,
    metadata_update: Option<&serde_json::Value>,
    oauth_invalid_at: Option<DateTime<Utc>>,
    oauth_invalid_reason: Option<String>,
    merge_context: admin_provider_quota_pure::CodexQuotaMergeContext<'_>,
    expected_credential: &ProviderCatalogKeyOAuthCredentialFence,
) -> Result<bool, ContractError> {
    let expected_encrypted_auth_config = expected_encrypted_auth_config.trim();
    if expected_encrypted_auth_config.is_empty() {
        return Ok(false);
    }
    if metadata_update.is_some_and(|value| !value.is_object()) {
        return Err(ContractError::Internal(
            "fenced quota metadata update must be an object".to_string(),
        ));
    }
    for attempt in 0..CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
        let Some(mut latest_key) = state
            .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
            .await?
            .into_iter()
            .next()
        else {
            return Ok(false);
        };
        if latest_key.encrypted_auth_config.as_deref() != Some(expected_encrypted_auth_config) {
            return Ok(false);
        }

        let expected_codex = latest_key
            .upstream_metadata
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .and_then(|metadata| metadata.get("codex"))
            .cloned();
        if !admin_provider_quota_pure::codex_credential_generation_matches(
            expected_codex.as_ref(),
            merge_context.observed_credential_generation,
        ) {
            return Ok(true);
        }
        if codex_reset_refresh_is_superseded(expected_codex.as_ref(), merge_context) {
            return Ok(true);
        }
        let merged_codex = match metadata_update.and_then(|value| value.get("codex")) {
            Some(incoming_codex) => {
                let Some(outcome) = admin_provider_quota_pure::merge_codex_quota_metadata_snapshot(
                    expected_codex.as_ref(),
                    incoming_codex,
                    merge_context,
                ) else {
                    return Ok(false);
                };
                outcome.metadata
            }
            None => expected_codex
                .clone()
                .unwrap_or_else(|| serde_json::json!({})),
        };
        let expected_codex_object = expected_codex
            .as_ref()
            .and_then(serde_json::Value::as_object);
        let stale_oauth_state = admin_provider_quota_pure::codex_oauth_state_request_order_is_stale(
            expected_codex_object,
            merge_context.request_started_at_unix_ms,
            merge_context.request_order_id,
        );
        let mut merged_codex = merged_codex.as_object().cloned().unwrap_or_default();
        if !stale_oauth_state {
            if let Some(request_started_at_unix_ms) = merge_context.request_started_at_unix_ms {
                merged_codex.insert(
                    CODEX_OAUTH_STATE_REQUEST_WATERMARK_KEY.to_string(),
                    serde_json::json!(request_started_at_unix_ms),
                );
                if let Some(request_order_id) = merge_context
                    .request_order_id
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    merged_codex.insert(
                        CODEX_OAUTH_STATE_REQUEST_WATERMARK_ID_KEY.to_string(),
                        serde_json::json!(request_order_id),
                    );
                } else {
                    merged_codex.remove(CODEX_OAUTH_STATE_REQUEST_WATERMARK_ID_KEY);
                }
            }
            (latest_key.oauth_invalid_at, latest_key.oauth_invalid_reason) =
                merge_codex_oauth_response_state(
                    &latest_key,
                    oauth_invalid_at,
                    oauth_invalid_reason.as_deref(),
                    merge_context.observed_at_unix_secs,
                );
        }
        let merged_metadata_update = serde_json::json!({
            "codex": serde_json::Value::Object(merged_codex)
        });
        latest_key.upstream_metadata = Some(merge_upstream_metadata(
            latest_key.upstream_metadata.as_ref(),
            &merged_metadata_update,
        ));
        if metadata_update
            .and_then(|value| value.get("codex"))
            .is_some()
        {
            latest_key.status_snapshot = sync_provider_key_quota_status_snapshot(
                latest_key.status_snapshot.as_ref(),
                "codex",
                latest_key.upstream_metadata.as_ref(),
                "refresh_api",
            );
        }
        latest_key.status_snapshot = sync_provider_key_oauth_status_snapshot(
            latest_key.status_snapshot.as_ref(),
            &latest_key,
        );
        latest_key.updated_at = Some(Utc::now());

        let updated = state
            .compare_and_update_provider_catalog_key_oauth_runtime_state(
                &ProviderCatalogKeyOAuthRuntimeStateCasUpdate {
                    key_id: key_id.to_string(),
                    expected_encrypted_auth_config: Some(
                        expected_encrypted_auth_config.to_string(),
                    ),
                    expected_credential: Some(expected_credential.clone()),
                    expected_upstream_metadata_namespace: Some(
                        ProviderCatalogUpstreamMetadataNamespaceExpectation {
                            namespace: "codex".to_string(),
                            expected_value: expected_codex,
                        },
                    ),
                    encrypted_auth_config: expected_encrypted_auth_config.to_string(),
                    encrypted_api_key_update: None,
                    expires_at_update: None,
                    oauth_invalid_at: latest_key.oauth_invalid_at,
                    oauth_invalid_reason: latest_key.oauth_invalid_reason.clone(),
                    upstream_metadata_patch: Some(merged_metadata_update),
                    upstream_metadata_namespace_to_remove: None,
                    status_snapshot_patch: provider_quota_refresh_status_patch(
                        latest_key.status_snapshot.as_ref(),
                    ),
                    reset_error_count: false,
                    updated_at: latest_key.updated_at,
                },
            )
            .await?;
        if updated {
            return Ok(true);
        }
        if attempt + 1 < CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
            let backoff_us = 50_u64.saturating_mul((attempt + 1) as u64).min(1_000);
            tokio::time::sleep(std::time::Duration::from_micros(backoff_us)).await;
        }
    }
    Ok(false)
}

/// The two public entry points above, with a hook that runs between the read and
/// the write.
///
/// `after_read` exists so a test can commit a competing write against the row the
/// refresh just read, which is the only way to prove the CAS expectation is the
/// *observed* namespace and not the row's current one: the caller is the app's
/// state-machine suite (it needs `AppState::new()`), hence `pub`.
pub async fn persist_provider_quota_refresh_state_after_read<H: ProviderHost + ?Sized, F>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    metadata_update: Option<&serde_json::Value>,
    oauth_invalid_at: Option<DateTime<Utc>>,
    oauth_invalid_reason: Option<String>,
    encrypted_auth_config: Option<String>,
    expected_credential_fence: Option<&ProviderOAuthCredentialFence>,
    after_read: F,
) -> Result<bool, ContractError>
where
    F: std::future::Future<Output = ()>,
{
    let safe_metadata_update =
        metadata_update.map(|value| admin_provider_upstream_metadata_safe_json(Some(value)));
    let metadata_update = safe_metadata_update.as_ref();
    let Some(mut latest_key) = state
        .list_provider_catalog_keys_by_ids_strong(&[key_id.to_string()])
        .await?
        .into_iter()
        .next()
    else {
        return Ok(false);
    };
    after_read.await;

    // Keep the namespace values observed before applying the refresh response;
    // each runtime metadata write uses them as its CAS expectation.
    let observed_encrypted_auth_config = latest_key.encrypted_auth_config.clone();
    let observed_upstream_metadata = latest_key.upstream_metadata.clone();
    let mut quota_snapshot_provider_type = None::<String>;
    if let Some(metadata_update) = metadata_update {
        latest_key.upstream_metadata = Some(merge_upstream_metadata(
            latest_key.upstream_metadata.as_ref(),
            metadata_update,
        ));
        quota_snapshot_provider_type =
            aether_provider_pool::provider_pool_quota_metadata_provider_type(metadata_update);
    }
    if let Some(encrypted_auth_config) = encrypted_auth_config.as_ref() {
        latest_key.encrypted_auth_config = Some(encrypted_auth_config.clone());
    }
    latest_key.oauth_invalid_at = oauth_invalid_at;
    latest_key.oauth_invalid_reason = oauth_invalid_reason;
    if let Some(provider_type) = quota_snapshot_provider_type.as_deref() {
        latest_key.status_snapshot = sync_provider_key_quota_status_snapshot(
            latest_key.status_snapshot.as_ref(),
            provider_type,
            latest_key.upstream_metadata.as_ref(),
            "refresh_api",
        );
    }
    latest_key.status_snapshot =
        sync_provider_key_oauth_status_snapshot(latest_key.status_snapshot.as_ref(), &latest_key);
    latest_key.updated_at = Some(Utc::now());
    let status_patch = provider_quota_refresh_status_patch(latest_key.status_snapshot.as_ref());
    let metadata_updates = metadata_update
        .and_then(serde_json::Value::as_object)
        .map(|updates| {
            let merged = latest_key
                .upstream_metadata
                .as_ref()
                .and_then(serde_json::Value::as_object);
            updates
                .keys()
                .filter_map(|namespace| {
                    merged
                        .and_then(|metadata| metadata.get(namespace))
                        .cloned()
                        .map(|value| (namespace.clone(), value))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if let Some(expected_credential_fence) = expected_credential_fence {
        if observed_encrypted_auth_config.as_deref()
            != Some(expected_credential_fence.encrypted_auth_config.as_str())
            || latest_key.encrypted_api_key
                != expected_credential_fence.credential.encrypted_api_key
            || latest_key.auth_type != expected_credential_fence.credential.auth_type
            || latest_key.provider_id != expected_credential_fence.credential.provider_id
        {
            return Ok(false);
        }
        if metadata_updates.len() > 1 {
            return Err(ContractError::Internal(
                "credential-fenced quota refresh may update at most one metadata namespace"
                    .to_string(),
            ));
        }
        let expected_upstream_metadata_namespace =
            metadata_updates.first().map(|(namespace, _)| {
                ProviderCatalogUpstreamMetadataNamespaceExpectation {
                    namespace: namespace.clone(),
                    expected_value: observed_upstream_metadata
                        .as_ref()
                        .and_then(serde_json::Value::as_object)
                        .and_then(|metadata| metadata.get(namespace))
                        .cloned(),
                }
            });
        return state
            .compare_and_update_provider_catalog_key_oauth_runtime_state(
                &ProviderCatalogKeyOAuthRuntimeStateCasUpdate {
                    key_id: key_id.to_string(),
                    expected_encrypted_auth_config: Some(
                        expected_credential_fence.encrypted_auth_config.clone(),
                    ),
                    expected_credential: Some(expected_credential_fence.credential.clone()),
                    expected_upstream_metadata_namespace,
                    encrypted_auth_config: encrypted_auth_config
                        .clone()
                        .unwrap_or_else(|| expected_credential_fence.encrypted_auth_config.clone()),
                    encrypted_api_key_update: None,
                    expires_at_update: None,
                    oauth_invalid_at: latest_key.oauth_invalid_at,
                    oauth_invalid_reason: latest_key.oauth_invalid_reason.clone(),
                    upstream_metadata_patch: metadata_update.cloned(),
                    upstream_metadata_namespace_to_remove: None,
                    status_snapshot_patch: status_patch,
                    reset_error_count: false,
                    updated_at: latest_key.updated_at,
                },
            )
            .await;
    }
    if encrypted_auth_config.is_some() {
        return Err(ContractError::Internal(
            "provider quota credential update requires a pre-request credential fence".to_string(),
        ));
    }
    if metadata_updates.is_empty() {
        if !state
            .update_provider_catalog_key_oauth_runtime_state(
                key_id,
                latest_key.oauth_invalid_at,
                latest_key.oauth_invalid_reason.as_deref(),
                latest_key.updated_at,
            )
            .await?
        {
            return Ok(false);
        }
        return state
            .update_provider_catalog_key_status_snapshot(&ProviderCatalogKeyStatusSnapshotUpdate {
                key_id: key_id.to_string(),
                status_snapshot_patch: status_patch,
                updated_at: latest_key.updated_at,
            })
            .await;
    }

    for (index, (namespace, value)) in metadata_updates.iter().enumerate() {
        let patch = if index + 1 == metadata_updates.len() {
            status_patch.clone()
        } else {
            serde_json::json!({})
        };
        let expected = observed_upstream_metadata
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .and_then(|metadata| metadata.get(namespace))
            .cloned();
        let persisted = state
            .update_provider_catalog_key_runtime_metadata(
                &ProviderCatalogKeyRuntimeMetadataUpdate {
                    key_id: key_id.to_string(),
                    namespace: namespace.clone(),
                    expected_upstream_metadata_value: expected.clone(),
                    upstream_metadata_value: value.clone(),
                    status_snapshot_patch: patch.clone(),
                    updated_at: latest_key.updated_at,
                },
            )
            .await?;
        if !persisted {
            // The refresh response is an authoritative snapshot.  Do not
            // replay it over a newer namespace after a CAS conflict.
            return Ok(false);
        }
    }
    state
        .update_provider_catalog_key_oauth_runtime_state(
            key_id,
            latest_key.oauth_invalid_at,
            latest_key.oauth_invalid_reason.as_deref(),
            latest_key.updated_at,
        )
        .await
}

pub(crate) fn provider_quota_refresh_status_patch(
    status_snapshot: Option<&serde_json::Value>,
) -> serde_json::Value {
    let mut patch = serde_json::Map::new();
    if let Some(snapshot) = status_snapshot.and_then(serde_json::Value::as_object) {
        for field in ["quota", "oauth"] {
            if let Some(value) = snapshot.get(field) {
                patch.insert(field.to_string(), value.clone());
            }
        }
    }
    serde_json::Value::Object(patch)
}

pub async fn execute_provider_quota_plan<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    transport: &AdminGatewayProviderTransportSnapshot,
    plan: ExecutionPlan,
    quota_kind: &str,
) -> Result<ProviderQuotaExecutionOutcome, ContractError> {
    let provider_name = plan.provider_name.as_deref().unwrap_or_default();
    if !provider_quota_url_has_allowed_origin(provider_name, &plan.url) {
        warn!(
            key_id = %transport.key.id,
            endpoint_id = %transport.endpoint.id,
            provider_name,
            quota_kind,
            upstream_origin = %aether_contracts::handler_values::security_log_url_origin(&plan.url),
            "gateway provider quota request blocked by origin policy"
        );
        return Ok(ProviderQuotaExecutionOutcome::Failure(
            "Provider quota request origin is not allowed".to_string(),
        ));
    }

    match state.execute_execution_runtime_sync_plan(None, &plan).await {
        Ok(result) => {
            if !aether_provider_transport::is_codex_agent_identity_transport(transport)
                || !aether_provider_transport::is_codex_agent_identity_invalid_task_response(
                    result.status_code,
                    extract_execution_error_detail(&result).as_deref(),
                )
            {
                return Ok(ProviderQuotaExecutionOutcome::Response(Box::new(result)));
            }

            let refreshed_entry = match state.force_local_oauth_refresh_entry(transport).await {
                Ok(Some(entry)) => entry,
                Ok(None) => {
                    return Ok(ProviderQuotaExecutionOutcome::Failure(
                        "Agent Identity 任务重注册未返回认证信息".to_string(),
                    ));
                }
                Err(_) => {
                    warn!(
                        key_id = %transport.key.id,
                        endpoint_id = %transport.endpoint.id,
                        quota_kind = %quota_kind,
                        "gateway Agent Identity quota task recovery failed"
                    );
                    return Ok(ProviderQuotaExecutionOutcome::Failure(
                        "Agent Identity 任务重注册失败".to_string(),
                    ));
                }
            };
            let header_name = refreshed_entry.auth_header_name.trim().to_ascii_lowercase();
            let header_value = refreshed_entry.auth_header_value.trim();
            if header_name.is_empty() || header_value.is_empty() {
                return Ok(ProviderQuotaExecutionOutcome::Failure(
                    "Agent Identity 任务重注册未返回有效认证信息".to_string(),
                ));
            }

            let mut retry_plan = plan.clone();
            retry_plan
                .headers
                .retain(|name, _| !name.eq_ignore_ascii_case(&header_name));
            retry_plan
                .headers
                .insert(header_name, header_value.to_string());
            match state
                .execute_execution_runtime_sync_plan(None, &retry_plan)
                .await
            {
                Ok(result) => Ok(ProviderQuotaExecutionOutcome::Response(Box::new(result))),
                Err(_) => {
                    warn!(
                        key_id = %transport.key.id,
                        endpoint_id = %transport.endpoint.id,
                        quota_kind = %quota_kind,
                        "gateway Agent Identity quota task recovery retry failed"
                    );
                    Ok(ProviderQuotaExecutionOutcome::Failure(
                        "Provider quota request failed".to_string(),
                    ))
                }
            }
        }
        Err(_) => {
            let proxy_node_id = plan
                .proxy
                .as_ref()
                .and_then(|proxy| proxy.node_id.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned);
            let proxy_source = state.resolve_transport_proxy_source(transport).await;
            let proxy_url_present = plan
                .proxy
                .as_ref()
                .and_then(|proxy| proxy.url.as_deref())
                .map(str::trim)
                .is_some_and(|value| !value.is_empty());
            warn!(
                key_id = %transport.key.id,
                endpoint_id = %transport.endpoint.id,
                upstream_origin = %aether_contracts::handler_values::security_log_url_origin(&plan.url),
                proxy_source = ?proxy_source,
                proxy_node_id = ?proxy_node_id,
                proxy_url_present,
                quota_kind = %quota_kind,
                "gateway provider quota execution runtime request failed"
            );
            Ok(ProviderQuotaExecutionOutcome::Failure(
                "Provider quota request failed".to_string(),
            ))
        }
    }
}

