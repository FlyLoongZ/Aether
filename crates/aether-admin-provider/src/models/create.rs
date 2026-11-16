use super::payloads::build_admin_provider_model_response;
use crate::host::ProviderHost;
use crate::shared::paths::admin_provider_id_for_models_list;
use crate::shared::payloads::AdminProviderModelCreateRequest;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(super) async fn maybe_handle<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    if request_context.route_family() == Some("provider_models_manage")
        && request_context.route_kind() == Some("create_provider_model")
        && request_context.method() == http::Method::POST
        && request_context.path().ends_with("/models")
    {
        let Some(provider_id) = admin_provider_id_for_models_list(request_context.path()) else {
            return Ok(Some(
                (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": "Provider 不存在" })),
                )
                    .into_response(),
            ));
        };
        let Some(provider) = state
            .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id))
            .await?
            .into_iter()
            .next()
        else {
            return Ok(Some(
                (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": format!("Provider {provider_id} 不存在") })),
                )
                    .into_response(),
            ));
        };
        let Some(request_body) = request_body else {
            return Ok(Some(
                (
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": "请求体不能为空" })),
                )
                    .into_response(),
            ));
        };
        let payload = match serde_json::from_slice::<AdminProviderModelCreateRequest>(request_body)
        {
            Ok(payload) => payload,
            Err(_) => {
                return Ok(Some(
                    (
                        http::StatusCode::BAD_REQUEST,
                        Json(json!({ "detail": "请求体必须是合法的 JSON 对象" })),
                    )
                        .into_response(),
                ));
            }
        };
        let record = match state
            .build_admin_provider_model_create_record(&provider_id, payload)
            .await
        {
            Ok(record) => record,
            Err(detail) => {
                return Ok(Some(
                    (
                        http::StatusCode::BAD_REQUEST,
                        Json(json!({ "detail": detail })),
                    )
                        .into_response(),
                ));
            }
        };
        return Ok(Some(
            match state.create_admin_provider_model(&record).await? {
                Some(created) => {
                    let now = chrono::Utc::now();
                    Json(build_admin_provider_model_response(
                        &provider, &created, now,
                    ))
                    .into_response()
                }
                None => (
                    http::StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "detail": "创建模型失败" })),
                )
                    .into_response(),
            },
        ));
    }

    Ok(None)
}
