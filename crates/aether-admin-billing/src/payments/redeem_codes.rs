use super::{
    admin_payment_operator_id, build_admin_payment_order_not_found_response,
    build_admin_payments_backend_unavailable_response, build_admin_payments_bad_request_response,
    parse_admin_payments_limit, parse_admin_payments_offset,
};
use crate::host::{data_layer_error, BillingHost};
use crate::state_mapping::wallet_mutation_outcome;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::handler_values::query_param_value;
use aether_contracts::ContractError;
use aether_contracts::{rfc3339_utc, rfc3339_utc_opt};
use aether_gateway_handler_support::admin_audit::attach_admin_audit_response;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
pub(super) struct AdminRedeemCodeBatchCreateRequest {
    pub(super) name: String,
    pub(super) amount_usd: f64,
    pub(super) total_count: usize,
    #[serde(default)]
    pub(super) expires_at: Option<String>,
    #[serde(default)]
    pub(super) description: Option<String>,
}

fn normalize_required_text(
    value: &str,
    field_name: &str,
    max_len: usize,
) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{field_name} 不能为空"));
    }
    if trimmed.chars().count() > max_len {
        return Err(format!("{field_name} 长度不能超过 {max_len}"));
    }
    Ok(trimmed.to_string())
}

fn normalize_optional_text(
    value: Option<String>,
    field_name: &str,
    max_len: usize,
) -> Result<Option<String>, String> {
    match value {
        Some(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if trimmed.chars().count() > max_len {
                return Err(format!("{field_name} 长度不能超过 {max_len}"));
            }
            Ok(Some(trimmed.to_string()))
        }
        None => Ok(None),
    }
}

fn parse_batch_id_from_detail_path(path: &str) -> Option<String> {
    path.trim_end_matches('/')
        .strip_prefix("/api/admin/payments/redeem-codes/batches/")?
        .split('/')
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.contains('/'))
        .map(ToOwned::to_owned)
}

fn parse_batch_id_from_suffix_path(path: &str, suffix: &str) -> Option<String> {
    path.trim_end_matches('/')
        .strip_prefix("/api/admin/payments/redeem-codes/batches/")?
        .strip_suffix(suffix)
        .map(|value| value.trim().trim_matches('/').to_string())
        .filter(|value| !value.is_empty() && !value.contains('/'))
}

fn parse_code_id_from_suffix_path(path: &str, suffix: &str) -> Option<String> {
    path.trim_end_matches('/')
        .strip_prefix("/api/admin/payments/redeem-codes/codes/")?
        .strip_suffix(suffix)
        .map(|value| value.trim().trim_matches('/').to_string())
        .filter(|value| !value.is_empty() && !value.contains('/'))
}

fn parse_batch_expires_at(
    value: Option<String>,
) -> Result<Option<chrono::DateTime<chrono::Utc>>, String> {
    let Some(value) = normalize_optional_text(value, "expires_at", 64)? else {
        return Ok(None);
    };
    let parsed = chrono::DateTime::parse_from_rfc3339(&value)
        .map_err(|_| "expires_at 必须为 ISO8601 时间".to_string())?;
    Ok(Some(parsed.with_timezone(&chrono::Utc)))
}

fn build_redeem_code_not_found_response(detail: &str) -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": detail })),
    )
        .into_response()
}

fn build_batch_payload(
    batch: &aether_data_contracts::repository::wallet::StoredAdminRedeemCodeBatch,
) -> serde_json::Value {
    json!({
        "id": batch.id,
        "name": batch.name,
        "amount_usd": batch.amount_usd,
        "currency": batch.currency,
        "balance_bucket": batch.balance_bucket,
        "total_count": batch.total_count,
        "redeemed_count": batch.redeemed_count,
        "active_count": batch.active_count,
        "status": batch.status,
        "description": batch.description,
        "created_by": batch.created_by,
        "expires_at": rfc3339_utc_opt(batch.expires_at),
        "created_at": rfc3339_utc(batch.created_at),
        "updated_at": rfc3339_utc(batch.updated_at),
    })
}

fn build_code_payload(
    code: &aether_data_contracts::repository::wallet::StoredAdminRedeemCode,
) -> serde_json::Value {
    json!({
        "id": code.id,
        "batch_id": code.batch_id,
        "batch_name": code.batch_name,
        "code_prefix": code.code_prefix,
        "code_suffix": code.code_suffix,
        "masked_code": code.masked_code,
        "status": code.status,
        "redeemed_by_user_id": code.redeemed_by_user_id,
        "redeemed_by_user_name": code.redeemed_by_user_name,
        "redeemed_wallet_id": code.redeemed_wallet_id,
        "redeemed_payment_order_id": code.redeemed_payment_order_id,
        "redeemed_order_no": code.redeemed_order_no,
        "redeemed_at": rfc3339_utc_opt(code.redeemed_at),
        "disabled_by": code.disabled_by,
        "expires_at": rfc3339_utc_opt(code.expires_at),
        "created_at": rfc3339_utc(code.created_at),
        "updated_at": rfc3339_utc(code.updated_at),
    })
}

/// Read one redeem-code batch, through the data layer, with its reader gate.
///
/// The app's wrapper did two things this crate now does at the call site: answer
/// `Unavailable` when no wallet reader is configured, and fold the repository's
/// `Option<WalletMutationOutcome<_>>` into the admin outcome. Both callers want
/// exactly that, so it lives here rather than twice.
async fn read_admin_redeem_code_batch<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    batch_id: &str,
) -> Result<
    crate::AdminWalletMutationOutcome<
        aether_data_contracts::repository::wallet::StoredAdminRedeemCodeBatch,
    >,
    ContractError,
> {
    if !state.data().has_wallet_reader() {
        return Ok(crate::AdminWalletMutationOutcome::Unavailable);
    }
    state
        .data()
        .find_admin_redeem_code_batch(batch_id)
        .await
        .map_err(data_layer_error)
        .map(|batch| match batch {
            Some(batch) => crate::AdminWalletMutationOutcome::Applied(batch),
            None => crate::AdminWalletMutationOutcome::NotFound,
        })
}

pub(super) async fn maybe_build_local_admin_redeem_codes_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
    route_kind: Option<&str>,
) -> Result<Option<Response<Body>>, ContractError> {
    match route_kind {
        Some("list_redeem_code_batches") => Ok(Some(
            build_admin_redeem_code_batches_response(state, request_context).await?,
        )),
        Some("create_redeem_code_batch") => Ok(Some(
            build_admin_create_redeem_code_batch_response(state, request_context, request_body)
                .await?,
        )),
        Some("get_redeem_code_batch") => Ok(Some(
            build_admin_redeem_code_batch_detail_response(state, request_context).await?,
        )),
        Some("list_redeem_codes") => Ok(Some(
            build_admin_redeem_codes_response(state, request_context).await?,
        )),
        Some("disable_redeem_code_batch") => Ok(Some(
            build_admin_disable_redeem_code_batch_response(state, request_context).await?,
        )),
        Some("delete_redeem_code_batch") => Ok(Some(
            build_admin_delete_redeem_code_batch_response(state, request_context).await?,
        )),
        Some("disable_redeem_code") => Ok(Some(
            build_admin_disable_redeem_code_response(state, request_context).await?,
        )),
        _ => Ok(None),
    }
}

async fn build_admin_redeem_code_batches_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let query = request_context.query_string();
    let limit = match parse_admin_payments_limit(query) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_payments_bad_request_response(detail)),
    };
    let offset = match parse_admin_payments_offset(query) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_payments_bad_request_response(detail)),
    };
    let status = query_param_value(query, "status");
    let page = state
        .data()
        .list_admin_redeem_code_batches(
            &aether_data_contracts::repository::wallet::AdminRedeemCodeBatchListQuery {
                status,
                limit,
                offset,
            },
        )
        .await
        .map_err(data_layer_error)?;
    let (items, total) = (page.items, page.total);
    Ok(Json(json!({
        "items": items.iter().map(build_batch_payload).collect::<Vec<_>>(),
        "total": total,
        "limit": limit,
        "offset": offset,
    }))
    .into_response())
}

async fn build_admin_create_redeem_code_batch_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Response<Body>, ContractError> {
    let Some(body) = request_body else {
        return Ok(build_admin_payments_bad_request_response("请求体不能为空"));
    };
    let payload = match serde_json::from_slice::<AdminRedeemCodeBatchCreateRequest>(body) {
        Ok(value) => value,
        Err(_) => {
            return Ok(build_admin_payments_bad_request_response(
                "请求数据验证失败",
            ))
        }
    };

    let name = match normalize_required_text(&payload.name, "name", 120) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_payments_bad_request_response(detail)),
    };
    if !payload.amount_usd.is_finite() || payload.amount_usd <= 0.0 {
        return Ok(build_admin_payments_bad_request_response(
            "amount_usd 必须大于 0",
        ));
    }
    if payload.total_count == 0 || payload.total_count > 5000 {
        return Ok(build_admin_payments_bad_request_response(
            "total_count 必须在 1 到 5000 之间",
        ));
    }
    let description = match normalize_optional_text(payload.description, "description", 500) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_payments_bad_request_response(detail)),
    };
    let expires_at = match parse_batch_expires_at(payload.expires_at) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_payments_bad_request_response(detail)),
    };

    let Some(result) = state
        .data()
        .create_admin_redeem_code_batch(
            aether_data_contracts::repository::wallet::CreateAdminRedeemCodeBatchInput {
                name,
                amount_usd: payload.amount_usd,
                currency: "USD".to_string(),
                balance_bucket: "gift".to_string(),
                total_count: payload.total_count,
                expires_at,
                description,
                created_by: admin_payment_operator_id(request_context),
            },
        )
        .await
        .map_err(data_layer_error)?
    else {
        return Ok(build_admin_payments_backend_unavailable_response(
            "Redeem code batch backend unavailable",
        ));
    };

    Ok(attach_admin_audit_response(
        Json(json!({
            "batch": build_batch_payload(&result.batch),
            "codes": result
                .codes
                .iter()
                .map(|code| json!({
                    "id": code.code_id,
                    "code": code.code,
                    "masked_code": code.masked_code,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        "admin_redeem_code_batch_created",
        "create_redeem_code_batch",
        "redeem_code_batch",
        &result.batch.id,
    ))
}

async fn build_admin_redeem_code_batch_detail_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some(batch_id) = parse_batch_id_from_detail_path(request_context.path()) else {
        return Ok(build_admin_payment_order_not_found_response());
    };
    match read_admin_redeem_code_batch(state, &batch_id).await? {
        crate::AdminWalletMutationOutcome::Applied(batch) => {
            Ok(Json(json!({ "batch": build_batch_payload(&batch) })).into_response())
        }
        crate::AdminWalletMutationOutcome::NotFound => Ok(build_redeem_code_not_found_response(
            "Redeem code batch not found",
        )),
        crate::AdminWalletMutationOutcome::Invalid(detail) => {
            Ok(build_admin_payments_bad_request_response(detail))
        }
        crate::AdminWalletMutationOutcome::Unavailable => {
            Ok(build_admin_payments_backend_unavailable_response(
                "Redeem code batch backend unavailable",
            ))
        }
    }
}

async fn build_admin_redeem_codes_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some(batch_id) = parse_batch_id_from_suffix_path(request_context.path(), "/codes") else {
        return Ok(build_admin_payment_order_not_found_response());
    };
    let query = request_context.query_string();
    let limit = match parse_admin_payments_limit(query) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_payments_bad_request_response(detail)),
    };
    let offset = match parse_admin_payments_offset(query) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_payments_bad_request_response(detail)),
    };
    let status = query_param_value(query, "status");
    match read_admin_redeem_code_batch(state, &batch_id).await? {
        crate::AdminWalletMutationOutcome::Applied(batch) => {
            let page = state
                .data()
                .list_admin_redeem_codes(
                    &aether_data_contracts::repository::wallet::AdminRedeemCodeListQuery {
                        batch_id,
                        status,
                        limit,
                        offset,
                    },
                )
                .await
                .map_err(data_layer_error)?;
            Ok(Json(json!({
                "batch": build_batch_payload(&batch),
                "items": page.items.iter().map(build_code_payload).collect::<Vec<_>>(),
                "total": page.total,
                "limit": limit,
                "offset": offset,
            }))
            .into_response())
        }
        crate::AdminWalletMutationOutcome::NotFound => Ok(build_redeem_code_not_found_response(
            "Redeem code batch not found",
        )),
        crate::AdminWalletMutationOutcome::Invalid(detail) => {
            Ok(build_admin_payments_bad_request_response(detail))
        }
        crate::AdminWalletMutationOutcome::Unavailable => {
            Ok(build_admin_payments_backend_unavailable_response(
                "Redeem code batch backend unavailable",
            ))
        }
    }
}

async fn build_admin_disable_redeem_code_batch_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some(batch_id) = parse_batch_id_from_suffix_path(request_context.path(), "/disable") else {
        return Ok(build_admin_payment_order_not_found_response());
    };
    match state
        .data()
        .disable_admin_redeem_code_batch(
            aether_data_contracts::repository::wallet::DisableAdminRedeemCodeBatchInput {
                batch_id: batch_id.clone(),
                operator_id: admin_payment_operator_id(request_context),
            },
        )
        .await
        .map_err(data_layer_error)
        .map(wallet_mutation_outcome)?
    {
        crate::AdminWalletMutationOutcome::Applied(batch) => Ok(attach_admin_audit_response(
            Json(json!({ "batch": build_batch_payload(&batch) })).into_response(),
            "admin_redeem_code_batch_disabled",
            "disable_redeem_code_batch",
            "redeem_code_batch",
            &batch_id,
        )),
        crate::AdminWalletMutationOutcome::NotFound => Ok(build_redeem_code_not_found_response(
            "Redeem code batch not found",
        )),
        crate::AdminWalletMutationOutcome::Invalid(detail) => {
            Ok(build_admin_payments_bad_request_response(detail))
        }
        crate::AdminWalletMutationOutcome::Unavailable => {
            Ok(build_admin_payments_backend_unavailable_response(
                "Redeem code batch backend unavailable",
            ))
        }
    }
}

async fn build_admin_delete_redeem_code_batch_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some(batch_id) = parse_batch_id_from_suffix_path(request_context.path(), "/delete") else {
        return Ok(build_admin_payment_order_not_found_response());
    };
    match state
        .data()
        .delete_admin_redeem_code_batch(
            aether_data_contracts::repository::wallet::DeleteAdminRedeemCodeBatchInput {
                batch_id: batch_id.clone(),
                operator_id: admin_payment_operator_id(request_context),
            },
        )
        .await
        .map_err(data_layer_error)
        .map(wallet_mutation_outcome)?
    {
        crate::AdminWalletMutationOutcome::Applied(batch) => Ok(attach_admin_audit_response(
            Json(json!({ "batch": build_batch_payload(&batch) })).into_response(),
            "admin_redeem_code_batch_deleted",
            "delete_redeem_code_batch",
            "redeem_code_batch",
            &batch_id,
        )),
        crate::AdminWalletMutationOutcome::NotFound => Ok(build_redeem_code_not_found_response(
            "Redeem code batch not found",
        )),
        crate::AdminWalletMutationOutcome::Invalid(detail) => {
            Ok(build_admin_payments_bad_request_response(detail))
        }
        crate::AdminWalletMutationOutcome::Unavailable => {
            Ok(build_admin_payments_backend_unavailable_response(
                "Redeem code batch backend unavailable",
            ))
        }
    }
}

async fn build_admin_disable_redeem_code_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some(code_id) = parse_code_id_from_suffix_path(request_context.path(), "/disable") else {
        return Ok(build_admin_payment_order_not_found_response());
    };
    match state
        .data()
        .disable_admin_redeem_code(
            aether_data_contracts::repository::wallet::DisableAdminRedeemCodeInput {
                code_id: code_id.clone(),
                operator_id: admin_payment_operator_id(request_context),
            },
        )
        .await
        .map_err(data_layer_error)
        .map(wallet_mutation_outcome)?
    {
        crate::AdminWalletMutationOutcome::Applied(code) => Ok(attach_admin_audit_response(
            Json(json!({ "code": build_code_payload(&code) })).into_response(),
            "admin_redeem_code_disabled",
            "disable_redeem_code",
            "redeem_code",
            &code_id,
        )),
        crate::AdminWalletMutationOutcome::NotFound => Ok(build_redeem_code_not_found_response(
            "Redeem code not found",
        )),
        crate::AdminWalletMutationOutcome::Invalid(detail) => {
            Ok(build_admin_payments_bad_request_response(detail))
        }
        crate::AdminWalletMutationOutcome::Unavailable => Ok(
            build_admin_payments_backend_unavailable_response("Redeem code backend unavailable"),
        ),
    }
}
