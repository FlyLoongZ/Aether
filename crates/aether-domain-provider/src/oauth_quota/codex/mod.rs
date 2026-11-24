mod invalid;
mod parse;
mod refresh;
pub use refresh::refresh_codex_provider_quota_locally;
use refresh::refresh_codex_provider_quota_locally_with_reset_fence;
mod helpers;
pub(crate) use helpers::*;
mod plan;

use self::invalid::{
    codex_build_invalid_state, codex_looks_like_token_expired, codex_looks_like_token_invalidated,
    codex_looks_like_workspace_deactivated, codex_soft_request_failure_reason,
    codex_structured_invalid_reason,
};
use self::parse::{
    build_codex_quota_exhausted_fallback_metadata, normalize_codex_reset_credit_consume_outcome,
    parse_codex_usage_headers, parse_codex_wham_reset_credits_detail_response,
    parse_codex_wham_usage_response,
};
use self::plan::{
    build_codex_quota_request_spec, build_codex_reset_credit_consume_request_spec,
    build_codex_reset_credits_request_spec, execute_codex_quota_plan,
    execute_codex_reset_credit_plan,
};
use super::shared::{
    build_quota_snapshot_payload, complete_codex_account_reset, extract_execution_error_message,
    oauth_refresh_auto_removed_result, persist_codex_provider_quota_refresh_state,
    persist_fenced_provider_quota_refresh_state, provider_auto_remove_banned_keys,
    provider_auto_remove_quota_exhausted_keys, quota_key_auto_removed,
    quota_refresh_success_invalid_state, reserve_codex_account_reset,
    should_auto_remove_oauth_invalid_key, CodexAccountResetCompleteResult,
    CodexAccountResetReserveResult, CodexAccountResetTerminal, ProviderQuotaExecutionOutcome,
};
use super::ProviderOAuthCredentialFence;
use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_domain_values::provider::redaction::admin_provider_metadata_bucket_safe_json;
use aether_contracts::{ContractError, ProxySnapshot};
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyOAuthCredentialCasDelete,
    ProviderCatalogUpstreamMetadataNamespaceExpectation, StoredProviderCatalogEndpoint,
    StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_gateway_handler_support::provider_key_auth::provider_key_is_oauth_managed;
use aether_provider_transport::GatewayProviderTransportSnapshot as AdminGatewayProviderTransportSnapshot;
use axum::http::StatusCode;
use serde_json::{json, Map, Value};

const CODEX_OAUTH_CREDENTIAL_STABILIZATION_ATTEMPTS: usize = 3;
const CODEX_RESET_QUOTA_RECONCILIATION_DELAYS_MS: [u64; 4] = [1_000, 2_000, 4_000, 8_000];

enum CodexOAuthRequestPreparation {
    Ready {
        transport: Box<AdminGatewayProviderTransportSnapshot>,
        auth: (String, String),
        credential_fence: ProviderOAuthCredentialFence,
    },
    MissingAuth,
    Conflict,
}

async fn prepare_codex_oauth_request<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    initial_transport: &AdminGatewayProviderTransportSnapshot,
) -> Result<CodexOAuthRequestPreparation, ContractError> {
    for _ in 0..CODEX_OAUTH_CREDENTIAL_STABILIZATION_ATTEMPTS {
        let Some(transport) = state
            .read_provider_transport_snapshot_uncached(
                &initial_transport.provider.id,
                &initial_transport.endpoint.id,
                &initial_transport.key.id,
            )
            .await?
        else {
            return Ok(CodexOAuthRequestPreparation::Conflict);
        };
        if !super::shared::provider_transport_context_allows_credential_rotation(
            initial_transport,
            &transport,
        ) {
            return Ok(CodexOAuthRequestPreparation::Conflict);
        }
        let Some(before_fence) = state
            .capture_provider_transport_credential_fence(&transport)
            .await?
        else {
            continue;
        };

        let resolved_auth = super::shared::resolve_oauth_header_auth(state, &transport).await?;
        let Some(current_transport) = state
            .read_provider_transport_snapshot_uncached(
                &initial_transport.provider.id,
                &initial_transport.endpoint.id,
                &initial_transport.key.id,
            )
            .await?
        else {
            return Ok(CodexOAuthRequestPreparation::Conflict);
        };
        if !super::shared::provider_transport_context_allows_credential_rotation(
            initial_transport,
            &current_transport,
        ) {
            return Ok(CodexOAuthRequestPreparation::Conflict);
        }
        let Some(after_fence) = state
            .capture_provider_transport_credential_fence(&current_transport)
            .await?
        else {
            continue;
        };
        if before_fence != after_fence {
            continue;
        }

        return Ok(match resolved_auth {
            Some(auth) => CodexOAuthRequestPreparation::Ready {
                transport: Box::new(current_transport),
                auth,
                credential_fence: after_fence,
            },
            None => CodexOAuthRequestPreparation::MissingAuth,
        });
    }

    Ok(CodexOAuthRequestPreparation::Conflict)
}

pub async fn consume_codex_reset_credit_locally<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    endpoint: &StoredProviderCatalogEndpoint,
    key: StoredProviderCatalogKey,
    idempotency_key: &str,
    expected_credential_generation: Option<&str>,
) -> Result<(StatusCode, Value), ContractError> {
    let transport = match state
        .read_provider_transport_snapshot(&provider.id, &endpoint.id, &key.id)
        .await?
    {
        Some(transport) => transport,
        None => {
            return Ok((
                StatusCode::BAD_GATEWAY,
                json!({
                    "key_id": key.id,
                    "status": "error",
                    "outcome": "error",
                    "message": "Provider transport snapshot unavailable",
                }),
            ));
        }
    };

    let is_oauth_managed = provider_key_is_oauth_managed(&key, provider.provider_type.as_str());
    if !is_oauth_managed {
        return Ok((
            StatusCode::BAD_REQUEST,
            json!({
                "key_id": key.id,
                "status": "error",
                "outcome": "error",
                "message": "Codex reset credit 仅支持 OAuth 托管账号",
            }),
        ));
    }
    let (transport, resolved_oauth_auth, reset_credential_fence) =
        match prepare_codex_oauth_request(state, &transport).await? {
            CodexOAuthRequestPreparation::Ready {
                transport,
                auth,
                credential_fence,
            } => (*transport, Some(auth), credential_fence),
            CodexOAuthRequestPreparation::MissingAuth => {
                return Ok((
                    StatusCode::BAD_REQUEST,
                    json!({
                        "key_id": key.id,
                        "status": "error",
                        "outcome": "error",
                        "message": "缺少 Codex OAuth 认证信息，请先重新授权/刷新 Token",
                    }),
                ));
            }
            CodexOAuthRequestPreparation::Conflict => {
                return Ok((
                    StatusCode::CONFLICT,
                    json!({
                        "key_id": key.id,
                        "status": "error",
                        "outcome": "error",
                        "idempotency_key": idempotency_key,
                        "message": "Codex credential changed before reset credit could be consumed",
                    }),
                ));
            }
        };

    let request_spec = match build_codex_reset_credit_consume_request_spec(
        &transport,
        resolved_oauth_auth,
        idempotency_key,
    ) {
        Ok(request_spec) => request_spec,
        Err(message) => {
            return Ok((
                StatusCode::BAD_REQUEST,
                json!({
                    "key_id": key.id,
                    "status": "error",
                    "outcome": "error",
                    "message": message,
                }),
            ));
        }
    };

    let reservation = match reserve_codex_account_reset(
        state,
        &key.id,
        reset_credential_fence.encrypted_auth_config.as_str(),
        &reset_credential_fence.credential,
        expected_credential_generation,
        idempotency_key,
    )
    .await?
    {
        Some(CodexAccountResetReserveResult::Reserved(reservation)) => reservation,
        Some(CodexAccountResetReserveResult::Replay(terminal)) => {
            return finish_codex_reset_replay(
                state,
                provider,
                endpoint,
                &key,
                &reset_credential_fence,
                terminal,
            )
            .await;
        }
        Some(CodexAccountResetReserveResult::LegacyReplay) => {
            return Ok((
                StatusCode::OK,
                json!({
                    "key_id": key.id,
                    "status": "success",
                    "outcome": "historical_replay",
                    "idempotency_key": idempotency_key,
                    "refresh_status": "skipped",
                }),
            ));
        }
        Some(CodexAccountResetReserveResult::Busy(active)) => {
            return Ok((
                StatusCode::CONFLICT,
                json!({
                    "key_id": key.id,
                    "status": "error",
                    "outcome": "busy",
                    "idempotency_key": idempotency_key,
                    "active_idempotency_key": active.idempotency_key,
                    "message": "Another Codex reset credit operation is unresolved",
                }),
            ));
        }
        Some(CodexAccountResetReserveResult::CredentialGenerationMismatch) => {
            return Ok((
                StatusCode::CONFLICT,
                json!({
                    "key_id": key.id,
                    "status": "error",
                    "outcome": "credential_changed",
                    "idempotency_key": idempotency_key,
                    "message": "Codex credential changed since this reset request was prepared",
                }),
            ));
        }
        None => {
            return Ok((
                StatusCode::CONFLICT,
                json!({
                    "key_id": key.id,
                    "status": "error",
                    "outcome": "error",
                    "idempotency_key": idempotency_key,
                    "message": "Codex reset reservation could not be persisted",
                }),
            ));
        }
    };

    let result =
        match execute_codex_reset_credit_plan(state, &transport, request_spec, None).await? {
            ProviderQuotaExecutionOutcome::Response(result) => *result,
            ProviderQuotaExecutionOutcome::Failure(_) => {
                return Ok((
                    StatusCode::BAD_GATEWAY,
                    json!({
                        "key_id": key.id,
                        "status": "error",
                        "outcome": "error",
                        "message": "reset credit consume 请求执行失败",
                    }),
                ));
            }
        };

    let body_json = result
        .body
        .as_ref()
        .and_then(|body| body.json_body.as_ref());
    let outcome = normalize_codex_reset_credit_consume_outcome(body_json)
        .unwrap_or_else(|| "unknown".to_string());
    let known_terminal_outcome = matches!(
        outcome.as_str(),
        "reset" | "already_redeemed" | "nothing_to_reset" | "no_credit"
    );
    if !known_terminal_outcome {
        return Ok((
            StatusCode::BAD_GATEWAY,
            json!({
                "key_id": key.id,
                "status": "error",
                "outcome": "error",
                "idempotency_key": idempotency_key,
                "message": "reset credit consume outcome is ambiguous",
                "status_code": result.status_code,
            }),
        ));
    }

    let fence_unix_ms = result
        .response_observation
        .as_ref()
        .map(|observation| observation.response_headers_observed_at_unix_ms)
        .unwrap_or_else(aether_contracts::unix_time::current_unix_ms);
    let Some(completed) = complete_codex_account_reset(
        state,
        &key.id,
        reset_credential_fence.encrypted_auth_config.as_str(),
        &reset_credential_fence.credential,
        &reservation,
        &outcome,
        fence_unix_ms,
    )
    .await?
    else {
        return Ok((
            StatusCode::CONFLICT,
            json!({
                "key_id": key.id,
                "status": "error",
                "outcome": "error",
                "idempotency_key": idempotency_key,
                "message": "Codex reset completion could not be persisted",
            }),
        ));
    };

    let (effective_outcome, reset_fence) = match completed {
        CodexAccountResetCompleteResult::Activated(fence) => (outcome.clone(), Some(fence)),
        CodexAccountResetCompleteResult::Noop(terminal)
        | CodexAccountResetCompleteResult::Replay(terminal) => {
            let fence =
                codex_reset_credit_outcome_allows_usage_drop(&terminal.outcome).then(|| {
                    super::shared::CodexAccountResetFence {
                        unix_ms: fence_unix_ms,
                        id: format!("reset:{}", terminal.idempotency_key),
                        generation: terminal.generation,
                    }
                });
            (terminal.outcome, fence)
        }
    };

    let (refresh_status, refresh_error, metadata, quota_snapshot) = match reset_fence.as_ref() {
        Some(reset_fence) => {
            match refresh_codex_quota_after_reset_until_settled(
                state,
                provider,
                endpoint,
                &key,
                reset_fence,
                &reset_credential_fence,
            )
            .await
            {
                Ok(refresh_payload) => {
                    codex_extract_refresh_result_fields(refresh_payload.as_ref(), &key.id)
                }
                Err(err) => (
                    "failed".to_string(),
                    Some(safe_codex_quota_refresh_error(&err).to_string()),
                    None,
                    None,
                ),
            }
        }
        None => match refresh_codex_provider_quota_locally_with_reset_fence(
            state,
            provider,
            endpoint,
            vec![key.clone()],
            None,
            None,
            None,
            Some(&reset_credential_fence),
        )
        .await
        {
            Ok(refresh_payload) => {
                codex_extract_refresh_result_fields(refresh_payload.as_ref(), &key.id)
            }
            Err(err) => (
                "failed".to_string(),
                Some(safe_codex_quota_refresh_error(&err).to_string()),
                None,
                None,
            ),
        },
    };

    let mut payload = Map::new();
    payload.insert("key_id".to_string(), json!(key.id));
    payload.insert(
        "status".to_string(),
        json!(codex_consume_success_status(&effective_outcome)),
    );
    payload.insert("outcome".to_string(), json!(effective_outcome));
    payload.insert("idempotency_key".to_string(), json!(idempotency_key));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_reset_credit_detail_count_overrides_usage_count() {
        let mut metadata = json!({
            "reset_credits": {
                "available_count": 0,
                "detail_source": "wham_usage"
            }
        })
        .as_object()
        .cloned()
        .expect("metadata object");
        let detail = json!({
            "reset_credits": {
                "available_count": 2,
                "detail_source": "wham_readonly"
            }
        });

        merge_codex_reset_credit_detail_metadata(&mut metadata, &detail);

        assert_eq!(
            metadata
                .get("reset_credits")
                .and_then(Value::as_object)
                .and_then(|credits| credits.get("available_count")),
            Some(&json!(2u64))
        );
    }

    #[test]
    fn codex_reset_credit_only_allows_usage_drop_after_confirmed_redemption() {
        assert!(codex_reset_credit_outcome_allows_usage_drop("reset"));
        assert!(codex_reset_credit_outcome_allows_usage_drop(
            "already_redeemed"
        ));
        assert!(!codex_reset_credit_outcome_allows_usage_drop(
            "nothing_to_reset"
        ));
        assert!(!codex_reset_credit_outcome_allows_usage_drop("no_credit"));
        assert!(!codex_reset_credit_outcome_allows_usage_drop("unknown"));
    }

    #[test]
    fn codex_reset_credit_detail_failure_records_attempt_time() {
        let mut metadata = Map::new();

        mark_codex_reset_credit_detail_failed(&mut metadata, 1_777_000_000, "request failed");

        assert_eq!(
            metadata
                .get("reset_credits")
                .and_then(Value::as_object)
                .and_then(|credits| credits.get("updated_at")),
            Some(&json!(1_777_000_000u64))
        );
    }

    #[test]
    fn codex_reset_credit_detail_truncation_preserves_utf8_boundaries() {
        let detail = format!("{}密钥", "a".repeat(239));

        let truncated = truncate_codex_reset_credit_detail_error(detail);

        assert_eq!(truncated, format!("{}…", "a".repeat(239)));
    }

    #[test]
    fn codex_quota_refresh_error_projection_discards_internal_details() {
        let secrets = [
            "https://user:password@internal.test/v1/quota?q=secret",
            "Authorization: Bearer upstream-secret",
            "user:password",
            "upstream-secret",
        ];
        let connection_error = ContractError::Internal(format!(
            "connection failed for {}; {}",
            secrets[0], secrets[1]
        ));
        let generic_error = ContractError::Internal(format!(
            "repository failure while processing {}; {}",
            secrets[0], secrets[1]
        ));
        // What the app's `into_contract_error` makes of a planning timeout; the
        // phrase is `GatewayError::message`'s own wording, and it is the only
        // thing the classifier reads.
        let timeout_error = ContractError::Internal(format!(
            "local execution planning timed out in quota_refresh after 5000ms; {}",
            secrets[1]
        ));

        let projected = [
            safe_codex_quota_refresh_error(&connection_error),
            safe_codex_quota_refresh_error(&generic_error),
            safe_codex_quota_refresh_error(&timeout_error),
        ];

        assert_eq!(projected[0], "Quota refresh connection failed");
        assert_eq!(projected[1], "Quota refresh failed");
        assert_eq!(projected[2], "Quota refresh timed out");
        for safe_error in projected {
            for secret in secrets {
                assert!(!safe_error.contains(secret));
            }
        }
    }

    #[test]
    fn codex_quota_coverage_only_replaces_observed_window_families() {
        assert_eq!(
            codex_quota_window_coverage(Some(&json!({"credits":{"balance":5}}))),
            aether_domain_values::provider::quota::CodexQuotaWindowCoverage::Patch
        );
        assert_eq!(
            codex_quota_window_coverage(None),
            aether_domain_values::provider::quota::CodexQuotaWindowCoverage::Patch
        );
        assert_eq!(
            codex_quota_window_coverage(Some(&json!({
                "rate_limit":{"primary_window":{}}
            }))),
            aether_domain_values::provider::quota::CodexQuotaWindowCoverage::AccountSnapshot
        );
        assert_eq!(
            codex_quota_window_coverage(Some(&json!({
                "rate_limit":{"primary_window":{}},
                "additional_rate_limits":[]
            }))),
            aether_domain_values::provider::quota::CodexQuotaWindowCoverage::FullSnapshot
        );
    }
}
