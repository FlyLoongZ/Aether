use aether_domain_users::host::data_layer_error;
use aether_gateway_control::{GatewayControlDecision, PublicRequestContext};
use aether_public_auth::auth_session::resolve_authenticated_local_user;
use aether_public_auth::build_auth_error_response;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

use crate::host::PublicUsersHost;

pub(super) async fn handle_users_me_referral_get<H>(
    state: &H,
    request_context: &PublicRequestContext<GatewayControlDecision>,
    headers: &http::HeaderMap,
) -> Response<Body>
where
    H: PublicUsersHost,
{
    let auth = match resolve_authenticated_local_user(state, request_context, headers).await {
        Ok(value) => value,
        Err(response) => return response.into(),
    };
    if !state.data().has_referral_data_backend() {
        return build_auth_error_response(
            http::StatusCode::SERVICE_UNAVAILABLE,
            "邀请返利数据暂不可用",
            false,
        );
    }
    let dashboard = match state
        .data()
        .referral_dashboard(&auth.user.id)
        .await
        .map_err(data_layer_error)
    {
        Ok(Some(value)) => value,
        Ok(None) => {
            return build_auth_error_response(
                http::StatusCode::SERVICE_UNAVAILABLE,
                "邀请返利数据暂不可用",
                false,
            );
        }
        Err(err) => {
            return build_auth_error_response(
                http::StatusCode::INTERNAL_SERVER_ERROR,
                format!("referral dashboard failed: {err:?}"),
                false,
            );
        }
    };
    let base = headers
        .get("origin")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_default();
    let invitation_link = if base.is_empty() {
        format!("/register?invite={}", dashboard.invite_code)
    } else {
        format!("{base}/register?invite={}", dashboard.invite_code)
    };
    Json(json!({
        "invite_code": dashboard.invite_code,
        "invitation_link": invitation_link,
        "summary": {
            "total_invites": dashboard.total_invites,
            "effective_invites": dashboard.effective_invites,
            "paid_reward_usd": dashboard.paid_reward_usd,
            "pending_reward_usd": dashboard.pending_reward_usd,
            "reversed_reward_usd": dashboard.reversed_reward_usd,
        }
    }))
    .into_response()
}
