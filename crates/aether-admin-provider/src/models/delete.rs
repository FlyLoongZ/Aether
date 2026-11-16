use crate::host::ProviderHost;
use crate::shared::paths::admin_provider_model_route_parts;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_admin_observability::host::data_layer_error;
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
    _request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    if request_context.route_family() == Some("provider_models_manage")
        && request_context.route_kind() == Some("delete_provider_model")
        && request_context.method() == http::Method::DELETE
        && request_context.path().contains("/models/")
    {
        let Some((provider_id, model_id)) =
            admin_provider_model_route_parts(request_context.path())
        else {
            return Ok(Some(
                (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": "Model 不存在" })),
                )
                    .into_response(),
            ));
        };
        let Some(existing) = state
            .data()
            .get_admin_provider_model(&provider_id, &model_id)
            .await
            .map_err(data_layer_error)?
        else {
            return Ok(Some(
                (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": format!("Model {model_id} 不存在") })),
                )
                    .into_response(),
            ));
        };
        if !state
            .delete_admin_provider_model(&provider_id, &model_id)
            .await?
        {
            return Ok(Some(
                (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": format!("Model {model_id} 不存在") })),
                )
                    .into_response(),
            ));
        }
        return Ok(Some(
            Json(json!({
                "message": format!("Model '{}' deleted successfully", existing.provider_model_name),
            }))
            .into_response(),
        ));
    }

    Ok(None)
}
