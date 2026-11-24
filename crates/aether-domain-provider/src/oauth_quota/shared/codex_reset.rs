use super::*;

pub(crate) fn merge_codex_oauth_response_state(
    latest_key: &StoredProviderCatalogKey,
    incoming_invalid_at: Option<DateTime<Utc>>,
    incoming_invalid_reason: Option<&str>,
    observed_at_unix_secs: u64,
) -> (Option<DateTime<Utc>>, Option<String>) {
    match incoming_invalid_reason {
        Some(reason) => admin_provider_quota_pure::codex_build_invalid_state(
            latest_key,
            reason.to_string(),
            u64::try_from(
                incoming_invalid_at
                    .unwrap_or_else(|| instant_from_unix_secs(observed_at_unix_secs))
                    .timestamp(),
            )
            .unwrap_or_default(),
        ),
        None => admin_provider_quota_pure::quota_refresh_success_invalid_state(latest_key),
    }
}

pub(crate) fn codex_reset_credential_matches(
    key: &StoredProviderCatalogKey,
    expected_encrypted_auth_config: &str,
    expected_credential: &ProviderCatalogKeyOAuthCredentialFence,
) -> bool {
    key.encrypted_auth_config.as_deref() == Some(expected_encrypted_auth_config)
        && key.encrypted_api_key == expected_credential.encrypted_api_key
        && key.auth_type == expected_credential.auth_type
        && key.provider_id == expected_credential.provider_id
}

pub(crate) fn codex_reset_reservation_from_object(
    codex: &serde_json::Map<String, serde_json::Value>,
) -> Option<CodexAccountResetReservation> {
    let reservation = codex
        .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_RESERVATION_KEY)?
        .as_object()?;
    let idempotency_key = reservation.get("idempotency_key")?.as_str()?.trim();
    let generation = reservation
        .get("generation")
        .and_then(admin_provider_quota_pure::coerce_json_u64)
        .filter(|generation| *generation > 0)?;
    (!idempotency_key.is_empty()).then(|| CodexAccountResetReservation {
        idempotency_key: idempotency_key.to_string(),
        generation,
    })
}

pub(crate) fn codex_reset_history_from_object(
    codex: &serde_json::Map<String, serde_json::Value>,
) -> Vec<CodexAccountResetTerminal> {
    codex
        .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_HISTORY_KEY)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| {
            let object = value.as_object()?;
            let idempotency_key = object.get("idempotency_key")?.as_str()?.trim();
            let generation = object
                .get("generation")
                .and_then(admin_provider_quota_pure::coerce_json_u64)?;
            let outcome = object.get("outcome")?.as_str()?.trim();
            (!idempotency_key.is_empty() && !outcome.is_empty()).then(|| {
                CodexAccountResetTerminal {
                    idempotency_key: idempotency_key.to_string(),
                    generation,
                    outcome: outcome.to_string(),
                }
            })
        })
        .collect()
}

pub(crate) fn codex_reset_write_bounded_history(
    codex: &mut serde_json::Map<String, serde_json::Value>,
    terminal: &CodexAccountResetTerminal,
) {
    let mut history = codex_reset_history_from_object(codex);
    history.retain(|entry| entry.idempotency_key != terminal.idempotency_key);
    history.push(terminal.clone());
    if history.len() > CODEX_RESET_HISTORY_LIMIT {
        history.drain(..history.len() - CODEX_RESET_HISTORY_LIMIT);
    }
    codex.insert(
        admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_HISTORY_KEY.to_string(),
        serde_json::Value::Array(
            history
                .into_iter()
                .map(|entry| {
                    serde_json::json!({
                        "idempotency_key": entry.idempotency_key,
                        "generation": entry.generation,
                        "outcome": entry.outcome,
                    })
                })
                .collect(),
        ),
    );

    codex_reset_write_processed_id(codex, &terminal.idempotency_key);
}

pub(crate) fn codex_reset_write_processed_id(
    codex: &mut serde_json::Map<String, serde_json::Value>,
    idempotency_key: &str,
) -> bool {
    let mut processed_ids = codex
        .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_PROCESSED_IDS_KEY)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    let already_processed = processed_ids.iter().any(|value| value == idempotency_key);
    processed_ids.retain(|value| value != idempotency_key);
    processed_ids.push(idempotency_key.to_string());
    codex.insert(
        admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_PROCESSED_IDS_KEY.to_string(),
        serde_json::Value::Array(
            processed_ids
                .into_iter()
                .map(serde_json::Value::String)
                .collect(),
        ),
    );
    already_processed
}

async fn persist_codex_reset_namespace<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key: &StoredProviderCatalogKey,
    expected_codex: Option<serde_json::Value>,
    next_codex: serde_json::Value,
    expected_encrypted_auth_config: &str,
    expected_credential: &ProviderCatalogKeyOAuthCredentialFence,
    updated_at: u64,
) -> Result<bool, ContractError> {
    state
        .compare_and_update_provider_catalog_key_oauth_runtime_state(
            &ProviderCatalogKeyOAuthRuntimeStateCasUpdate {
                key_id: key.id.clone(),
                expected_encrypted_auth_config: Some(expected_encrypted_auth_config.to_string()),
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
                oauth_invalid_at: key.oauth_invalid_at,
                oauth_invalid_reason: key.oauth_invalid_reason.clone(),
                upstream_metadata_patch: Some(serde_json::json!({"codex": next_codex})),
                upstream_metadata_namespace_to_remove: None,
                status_snapshot_patch: serde_json::json!({}),
                reset_error_count: false,
                updated_at: Some(now_instant(updated_at)),
            },
        )
        .await
}

pub async fn reserve_codex_account_reset<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    expected_encrypted_auth_config: &str,
    expected_credential: &ProviderCatalogKeyOAuthCredentialFence,
    expected_credential_generation: Option<&str>,
    idempotency_key: &str,
) -> Result<Option<CodexAccountResetReserveResult>, ContractError> {
    let idempotency_key = idempotency_key.trim();
    if idempotency_key.is_empty() {
        return Ok(None);
    }
    for attempt in 0..CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
        let Some(key) = state
            .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
            .await?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        if !codex_reset_credential_matches(
            &key,
            expected_encrypted_auth_config,
            expected_credential,
        ) {
            return Ok(None);
        }
        let expected_codex = key
            .upstream_metadata
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .and_then(|metadata| metadata.get("codex"))
            .cloned();
        if !admin_provider_quota_pure::codex_credential_generation_matches(
            expected_codex.as_ref(),
            expected_credential_generation,
        ) {
            return Ok(Some(
                CodexAccountResetReserveResult::CredentialGenerationMismatch,
            ));
        }
        let mut codex = expected_codex
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();
        if let Some(terminal) = codex_reset_history_from_object(&codex)
            .into_iter()
            .find(|entry| entry.idempotency_key == idempotency_key)
        {
            return Ok(Some(CodexAccountResetReserveResult::Replay(terminal)));
        }
        if codex
            .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_PROCESSED_IDS_KEY)
            .and_then(serde_json::Value::as_array)
            .is_some_and(|ids| {
                ids.iter()
                    .any(|value| value.as_str() == Some(idempotency_key))
            })
        {
            let active_generation = codex
                .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_GENERATION_KEY)
                .and_then(admin_provider_quota_pure::coerce_json_u64)
                .unwrap_or(0);
            let active_fence_matches = codex
                .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_ID_KEY)
                .and_then(serde_json::Value::as_str)
                == Some(format!("reset:{idempotency_key}").as_str());
            if active_generation > 0 && active_fence_matches {
                return Ok(Some(CodexAccountResetReserveResult::Replay(
                    CodexAccountResetTerminal {
                        idempotency_key: idempotency_key.to_string(),
                        generation: active_generation,
                        outcome: "already_redeemed".to_string(),
                    },
                )));
            }
            return Ok(Some(CodexAccountResetReserveResult::LegacyReplay));
        }
        if let Some(reservation) = codex_reset_reservation_from_object(&codex) {
            return Ok(Some(if reservation.idempotency_key == idempotency_key {
                CodexAccountResetReserveResult::Reserved(reservation)
            } else {
                CodexAccountResetReserveResult::Busy(reservation)
            }));
        }
        let active_generation = codex
            .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_GENERATION_KEY)
            .and_then(admin_provider_quota_pure::coerce_json_u64)
            .unwrap_or(0);
        let sequence = codex
            .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_SEQUENCE_KEY)
            .and_then(admin_provider_quota_pure::coerce_json_u64)
            .unwrap_or(active_generation)
            .max(active_generation);
        let Some(generation) = sequence.checked_add(1) else {
            return Err(ContractError::Internal(
                "Codex reset generation exhausted".to_string(),
            ));
        };
        let reservation = CodexAccountResetReservation {
            idempotency_key: idempotency_key.to_string(),
            generation,
        };
        codex.insert(
            admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_SEQUENCE_KEY.to_string(),
            serde_json::json!(generation),
        );
        codex.insert(
            admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_RESERVATION_KEY.to_string(),
            serde_json::json!({
                "idempotency_key": reservation.idempotency_key,
                "generation": reservation.generation,
            }),
        );
        if persist_codex_reset_namespace(
            state,
            &key,
            expected_codex,
            serde_json::Value::Object(codex),
            expected_encrypted_auth_config,
            expected_credential,
            aether_contracts::unix_time::current_unix_secs(),
        )
        .await?
        {
            return Ok(Some(CodexAccountResetReserveResult::Reserved(reservation)));
        }
        if attempt + 1 < CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
            tokio::task::yield_now().await;
        }
    }
    Ok(None)
}

pub(crate) fn record_locally_consumed_codex_reset_credit(
    codex: &mut serde_json::Map<String, serde_json::Value>,
    observed_at_unix_secs: u64,
) {
    let Some(reset_credits) = codex
        .get_mut("reset_credits")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return;
    };
    let Some(available_count) = reset_credits
        .get("available_count")
        .and_then(admin_provider_quota_pure::coerce_json_u64)
    else {
        return;
    };

    reset_credits.insert(
        "available_count".to_string(),
        serde_json::json!(available_count.saturating_sub(1)),
    );
    reset_credits.insert(
        "updated_at".to_string(),
        serde_json::json!(observed_at_unix_secs),
    );
    reset_credits.insert(
        "detail_source".to_string(),
        serde_json::json!("local_consume"),
    );
    reset_credits.insert(
        "detail_status".to_string(),
        serde_json::json!("pending_refresh"),
    );
    reset_credits.remove("detail_error");
    if let Some(credits) = reset_credits
        .get_mut("credits")
        .and_then(serde_json::Value::as_array_mut)
    {
        if !credits.is_empty() {
            credits.remove(0);
        }
    }
}

pub async fn complete_codex_account_reset<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    expected_encrypted_auth_config: &str,
    expected_credential: &ProviderCatalogKeyOAuthCredentialFence,
    reservation: &CodexAccountResetReservation,
    outcome: &str,
    fence_unix_ms: u64,
) -> Result<Option<CodexAccountResetCompleteResult>, ContractError> {
    let outcome = outcome.trim();
    let activates = matches!(outcome, "reset" | "already_redeemed");
    let noop = matches!(outcome, "nothing_to_reset" | "no_credit");
    if (!activates && !noop) || fence_unix_ms == 0 {
        return Ok(None);
    }
    for attempt in 0..CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
        let Some(key) = state
            .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
            .await?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        if !codex_reset_credential_matches(
            &key,
            expected_encrypted_auth_config,
            expected_credential,
        ) {
            return Ok(None);
        }
        let expected_codex = key
            .upstream_metadata
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .and_then(|metadata| metadata.get("codex"))
            .cloned();
        let mut codex = expected_codex
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();
        let existing_terminal = codex_reset_history_from_object(&codex)
            .into_iter()
            .find(|entry| entry.idempotency_key == reservation.idempotency_key);
        let upgrades_noop = existing_terminal.as_ref().is_some_and(|terminal| {
            terminal.generation == reservation.generation
                && !matches!(terminal.outcome.as_str(), "reset" | "already_redeemed")
                && activates
        });
        if let Some(terminal) = existing_terminal.as_ref().filter(|_| !upgrades_noop) {
            return Ok(Some(CodexAccountResetCompleteResult::Replay(
                terminal.clone(),
            )));
        }
        if !upgrades_noop
            && codex_reset_reservation_from_object(&codex).as_ref() != Some(reservation)
        {
            return Ok(None);
        }
        let terminal = CodexAccountResetTerminal {
            idempotency_key: reservation.idempotency_key.clone(),
            generation: reservation.generation,
            outcome: outcome.to_string(),
        };
        if outcome == "reset" {
            record_locally_consumed_codex_reset_credit(&mut codex, fence_unix_ms / 1_000);
        }
        codex_reset_write_bounded_history(&mut codex, &terminal);
        if codex_reset_reservation_from_object(&codex).as_ref() == Some(reservation) {
            codex.remove(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_RESERVATION_KEY);
        }
        let active_generation = codex
            .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_GENERATION_KEY)
            .and_then(admin_provider_quota_pure::coerce_json_u64)
            .unwrap_or(0);
        let completed = if activates && active_generation <= reservation.generation {
            let fence = CodexAccountResetFence {
                unix_ms: fence_unix_ms,
                id: format!("reset:{}", reservation.idempotency_key),
                generation: reservation.generation,
            };
            codex.insert(
                admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_GENERATION_KEY.to_string(),
                serde_json::json!(reservation.generation),
            );
            codex.insert(
                admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_PENDING_GENERATION_KEY
                    .to_string(),
                serde_json::json!(reservation.generation),
            );
            codex.insert(
                admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_PENDING_KEY.to_string(),
                serde_json::json!(true),
            );
            codex.insert(
                admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_UNIX_MS_KEY.to_string(),
                serde_json::json!(fence_unix_ms),
            );
            codex.insert(
                admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_ID_KEY.to_string(),
                serde_json::json!(fence.id),
            );
            CodexAccountResetCompleteResult::Activated(fence)
        } else if activates {
            CodexAccountResetCompleteResult::Replay(terminal)
        } else {
            CodexAccountResetCompleteResult::Noop(terminal)
        };
        if persist_codex_reset_namespace(
            state,
            &key,
            expected_codex,
            serde_json::Value::Object(codex),
            expected_encrypted_auth_config,
            expected_credential,
            fence_unix_ms / 1_000,
        )
        .await?
        {
            return Ok(Some(completed));
        }
        if attempt + 1 < CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
            tokio::task::yield_now().await;
        }
    }
    Ok(None)
}

/// Force-install a Codex account-reset barrier, idempotently.
///
/// The OAuth completion path installs its barrier through
/// [`complete_codex_account_reset`]; this entry point takes the fence values
/// directly, which is what the app's state-machine tests drive (they need
/// `AppState::new()`, so they stay in the app — see this module's parents). It is
/// `pub` rather than `#[cfg(test)]` for the same reason
/// [`CodexAccountResetFenceInstall`] is.
pub async fn persist_codex_account_reset_fence<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    expected_encrypted_auth_config: Option<&str>,
    expected_credential: Option<&ProviderCatalogKeyOAuthCredentialFence>,
    fence_unix_ms: u64,
    fence_id: &str,
    idempotency_key: &str,
) -> Result<Option<CodexAccountResetFenceInstall>, ContractError> {
    if expected_encrypted_auth_config.is_some() != expected_credential.is_some() {
        return Err(ContractError::Internal(
            "Codex reset credential fence must include auth_config and credential identity"
                .to_string(),
        ));
    }
    let fence_id = fence_id.trim();
    let idempotency_key = idempotency_key.trim();
    if fence_unix_ms == 0 || fence_id.is_empty() || idempotency_key.is_empty() {
        return Ok(None);
    }

    for attempt in 0..CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
        let Some(latest_key) = state
            .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
            .await?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        let expected_codex = latest_key
            .upstream_metadata
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .and_then(|metadata| metadata.get("codex"))
            .cloned();
        let mut next_codex = expected_codex
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();
        let already_processed = codex_reset_write_processed_id(&mut next_codex, idempotency_key);
        let stored_fence = next_codex
            .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_UNIX_MS_KEY)
            .and_then(admin_provider_quota_pure::coerce_json_u64)
            .zip(
                next_codex
                    .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_ID_KEY)
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned),
            );
        let owns_stored_fence = already_processed
            && stored_fence
                .as_ref()
                .is_some_and(|(_, stored_id)| stored_id == fence_id);
        let installs_fence = !already_processed
            && stored_fence
                .as_ref()
                .is_none_or(|(stored_unix_ms, stored_id)| {
                    (fence_unix_ms, fence_id) > (*stored_unix_ms, stored_id.as_str())
                });
        if installs_fence {
            next_codex.insert(
                admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_UNIX_MS_KEY.to_string(),
                serde_json::json!(fence_unix_ms),
            );
            next_codex.insert(
                admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_ID_KEY.to_string(),
                serde_json::json!(fence_id),
            );
            next_codex.insert(
                admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_PENDING_KEY.to_string(),
                serde_json::json!(true),
            );
        }
        let effective_fence = CodexAccountResetFence {
            unix_ms: next_codex
                .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_UNIX_MS_KEY)
                .and_then(admin_provider_quota_pure::coerce_json_u64)
                .unwrap_or(fence_unix_ms),
            id: next_codex
                .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_FENCE_ID_KEY)
                .and_then(serde_json::Value::as_str)
                .unwrap_or(fence_id)
                .to_string(),
            generation: next_codex
                .get(admin_provider_quota_pure::CODEX_QUOTA_ACCOUNT_RESET_GENERATION_KEY)
                .and_then(admin_provider_quota_pure::coerce_json_u64)
                .unwrap_or(0),
        };
        let install = if installs_fence || owns_stored_fence {
            CodexAccountResetFenceInstall::Owned(effective_fence)
        } else {
            CodexAccountResetFenceInstall::Superseded
        };
        if already_processed {
            let credential_matches = match (expected_encrypted_auth_config, expected_credential) {
                (Some(expected_auth), Some(expected_credential)) => {
                    latest_key.encrypted_auth_config.as_deref() == Some(expected_auth)
                        && latest_key.encrypted_api_key == expected_credential.encrypted_api_key
                        && latest_key.auth_type == expected_credential.auth_type
                        && latest_key.provider_id == expected_credential.provider_id
                }
                (Some(expected_auth), None) => {
                    latest_key.encrypted_auth_config.as_deref() == Some(expected_auth)
                }
                (None, _) => true,
            };
            return Ok(credential_matches.then_some(install));
        }
        let next_codex = serde_json::Value::Object(next_codex);

        let persisted = if let Some(expected_encrypted_auth_config) = expected_encrypted_auth_config
        {
            if latest_key.encrypted_auth_config.as_deref() != Some(expected_encrypted_auth_config) {
                return Ok(None);
            }
            state
                .compare_and_update_provider_catalog_key_oauth_runtime_state(
                    &ProviderCatalogKeyOAuthRuntimeStateCasUpdate {
                        key_id: key_id.to_string(),
                        expected_encrypted_auth_config: Some(
                            expected_encrypted_auth_config.to_string(),
                        ),
                        expected_credential: expected_credential.cloned(),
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
                        upstream_metadata_patch: Some(serde_json::json!({
                            "codex": next_codex
                        })),
                        upstream_metadata_namespace_to_remove: None,
                        status_snapshot_patch: serde_json::json!({}),
                        reset_error_count: false,
                        updated_at: Some(now_instant(fence_unix_ms / 1_000)),
                    },
                )
                .await?
        } else {
            state
                .update_provider_catalog_key_runtime_metadata(
                    &ProviderCatalogKeyRuntimeMetadataUpdate {
                        key_id: key_id.to_string(),
                        namespace: "codex".to_string(),
                        expected_upstream_metadata_value: expected_codex,
                        upstream_metadata_value: next_codex,
                        status_snapshot_patch: serde_json::json!({}),
                        updated_at: Some(now_instant(fence_unix_ms / 1_000)),
                    },
                )
                .await?
        };
        if persisted {
            return Ok(Some(install));
        }
        if attempt + 1 < CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS {
            let backoff_us = 50_u64.saturating_mul((attempt + 1) as u64).min(1_000);
            tokio::time::sleep(std::time::Duration::from_micros(backoff_us)).await;
        }
    }
    Ok(None)
}

