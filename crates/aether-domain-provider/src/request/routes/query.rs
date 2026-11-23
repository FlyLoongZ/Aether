//! `provider_query_manage`: the console's model-catalogue probe and its local model test.
//!
//! Three route kinds, one body each: `query_models` (and the fallback), `test_model` and
//! `test_model_failover`.
//!
//! The `400`s are pre-checked here because the log line is the dispatch's: it names the route
//! kind, the path, the request id and the payload's key set, so a rejected probe can be
//! reconstructed from logs without the body. The extraction therefore happens twice, once to log
//! and once inside the body, which beats threading a `Result` through two builders.
//!
//! `request_id` is shortened for the log with `aether_contracts::request_id::short_request_id`: a
//! full id is 36 characters and the console sends one per probe.

use crate::host::ProviderHost;
use crate::query::models::{
    build_admin_provider_query_models_response,
    build_admin_provider_query_test_model_failover_local_response,
    build_admin_provider_query_test_model_local_response,
};
use crate::query::payload::{
    parse_admin_provider_query_body, provider_query_extract_failover_models,
    provider_query_extract_model, provider_query_extract_provider_id,
    provider_query_extract_request_id, provider_query_payload_keys,
};
use crate::query::response::{
    build_admin_provider_query_bad_request_response,
    ADMIN_PROVIDER_QUERY_FAILOVER_MODELS_REQUIRED_DETAIL,
    ADMIN_PROVIDER_QUERY_MODEL_REQUIRED_DETAIL, ADMIN_PROVIDER_QUERY_PROVIDER_ID_REQUIRED_DETAIL,
};
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::request_id::short_request_id;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::Response,
};
use tracing::warn;

/// The `provider_query_manage` half of the family dispatch.
pub async fn maybe_build_local_admin_provider_query_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() != Some("provider_query_manage") {
        return Ok(None);
    }

    if request_context.method() != http::Method::POST {
        return Ok(None);
    }

    let payload = match parse_admin_provider_query_body(request_body) {
        Ok(value) => value,
        Err(response) => return Ok(Some(response.into())),
    };

    let route_kind = decision.route_kind.as_deref().unwrap_or("query_models");
    match route_kind {
        "query_models" => Ok(Some(
            build_admin_provider_query_models_response(state, &payload).await?,
        )),
        "test_model" => {
            let Some(_provider_id) = provider_query_extract_provider_id(&payload) else {
                log_admin_provider_query_validation_failure(
                    request_context,
                    route_kind,
                    ADMIN_PROVIDER_QUERY_PROVIDER_ID_REQUIRED_DETAIL,
                    &payload,
                );
                return Ok(Some(build_admin_provider_query_bad_request_response(
                    ADMIN_PROVIDER_QUERY_PROVIDER_ID_REQUIRED_DETAIL,
                )));
            };
            let Some(_model) = provider_query_extract_model(&payload) else {
                log_admin_provider_query_validation_failure(
                    request_context,
                    route_kind,
                    ADMIN_PROVIDER_QUERY_MODEL_REQUIRED_DETAIL,
                    &payload,
                );
                return Ok(Some(build_admin_provider_query_bad_request_response(
                    ADMIN_PROVIDER_QUERY_MODEL_REQUIRED_DETAIL,
                )));
            };
            Ok(Some(
                build_admin_provider_query_test_model_local_response(state, &payload).await?,
            ))
        }
        "test_model_failover" => {
            let Some(_provider_id) = provider_query_extract_provider_id(&payload) else {
                log_admin_provider_query_validation_failure(
                    request_context,
                    route_kind,
                    ADMIN_PROVIDER_QUERY_PROVIDER_ID_REQUIRED_DETAIL,
                    &payload,
                );
                return Ok(Some(build_admin_provider_query_bad_request_response(
                    ADMIN_PROVIDER_QUERY_PROVIDER_ID_REQUIRED_DETAIL,
                )));
            };
            let failover_models = provider_query_extract_failover_models(&payload);
            if failover_models.is_empty() {
                log_admin_provider_query_validation_failure(
                    request_context,
                    route_kind,
                    ADMIN_PROVIDER_QUERY_FAILOVER_MODELS_REQUIRED_DETAIL,
                    &payload,
                );
                return Ok(Some(build_admin_provider_query_bad_request_response(
                    ADMIN_PROVIDER_QUERY_FAILOVER_MODELS_REQUIRED_DETAIL,
                )));
            }
            Ok(Some(
                build_admin_provider_query_test_model_failover_local_response(state, &payload)
                    .await?,
            ))
        }
        // An unknown route kind is answered by the model probe rather than by a
        // `404`: the route table is the control plane's, and a kind this process
        // does not know is a deployment skew, not a bad request.
        _ => Ok(Some(
            build_admin_provider_query_models_response(state, &payload).await?,
        )),
    }
}

/// The rejection log: what was asked for, by whom, and which key set arrived.
///
/// Values are trimmed to field names and to `-` placeholders, so a probe that carried a stray
/// credential in a value is not echoed into the log.
fn log_admin_provider_query_validation_failure(
    request_context: &AdminRequestContext<'_>,
    route_kind: &str,
    detail: &'static str,
    payload: &serde_json::Value,
) {
    let provider_id =
        provider_query_extract_provider_id(payload).unwrap_or_else(|| "-".to_string());
    let model = provider_query_extract_model(payload).unwrap_or_else(|| "-".to_string());
    let request_id = provider_query_extract_request_id(payload).unwrap_or_else(|| "-".to_string());
    let request_id_for_log = short_request_id(request_id.as_str());
    let payload_keys = provider_query_payload_keys(payload);
    warn!(
        event_name = "admin_provider_query_request_rejected",
        log_type = "validation",
        route_kind,
        path = %request_context.path(),
        request_id = %request_id_for_log,
        provider_id = %provider_id,
        model = %model,
        payload_keys = ?payload_keys,
        detail,
        "admin provider query request rejected"
    );
}
