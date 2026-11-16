use super::{
    build_api_format_health_monitor_payload, build_model_health_monitor_payload,
    build_public_auth_modules_status_payload, build_public_user_modules_status_payload,
    build_related_health_monitor_payload, ApiFormatHealthMonitorOptions,
    HealthMonitorRelationDimension, ModelHealthMonitorOptions,
};
use crate::control::GatewayPublicRequestContext;
use crate::handlers::shared::query_param_value;
use crate::AppState;
use axum::body::{Body, Bytes};
use axum::http::{self, Response};
use axum::response::IntoResponse;
use axum::Json;
use serde_json::json;

// Two of these are now `#[cfg(test)]`-only in everything but their `mod` line:
// `support/payment.rs` (the `AppState` payment-callback tests) and
// `support/dashboard.rs` (the unhandled-route envelope test). `support/wallet.rs`
// keeps the `PublicWalletHost` impl. The other seven here still own app-side
// code; the five that were pure re-export shims are gone
// (`auth_cookie_policy`, `base_url`, `ccswitch`, `test_connection`,
// `wallet/dispatch`), and their entry points are imported from the crates that
// own them, below.

#[path = "support/announcements.rs"]
mod support_announcements;
#[path = "support/auth.rs"]
mod support_auth;
#[path = "support/billing.rs"]
mod support_billing;
#[path = "support/dashboard.rs"]
mod support_dashboard;
#[path = "support/models.rs"]
mod support_models;
#[path = "support/monitoring.rs"]
mod support_monitoring;
#[path = "support/oauth.rs"]
mod support_oauth;
#[path = "support/payment.rs"]
mod support_payment;
#[path = "support/user_me.rs"]
mod support_user_me;
#[path = "support/wallet.rs"]
mod support_wallet;

pub(crate) use self::support_announcements::maybe_build_local_admin_announcements_response;
#[cfg(test)]
pub(crate) use self::support_models::filter_eligible_model_rows;

use self::support_announcements::{
    maybe_build_local_announcement_user_response, maybe_build_local_public_announcements_response,
};
use self::support_auth::auth_session::resolve_authenticated_local_user;
use self::support_auth::dispatch::maybe_build_local_auth_response;
pub(crate) use self::support_auth::enforce_admin_auth_ip_rate_limit;
use self::support_auth::{build_auth_registration_settings_payload, build_auth_settings_payload};
use self::support_billing::maybe_build_local_billing_response;
use self::support_models::{
    build_models_auth_error_response, maybe_build_local_models_response, models_api_format,
};
use self::support_monitoring::maybe_build_local_user_monitoring_response;
use self::support_oauth::maybe_build_local_oauth_response;
use self::support_user_me::maybe_build_local_users_me_response;
use aether_public_catalog::dashboard::maybe_build_local_dashboard_response;

// The families whose shim files held nothing but a re-export are imported from
// the crates that own them. Each is a `pub` entry point generic over the host, so
// `&AppState` resolves and no wrapper is needed. `finalize_refresh_cookie` keeps
// its `support_auth_cookie_policy::` prefix through the module alias below.
use aether_public_auth::auth_cookie_policy as support_auth_cookie_policy;
use aether_public_billing::ccswitch::maybe_build_local_ccswitch_response;
use aether_public_support::test_connection::maybe_build_local_test_connection_response;
use aether_public_wallet::payment::maybe_build_local_payment_callback_response;
use aether_public_wallet::wallet::dispatch::maybe_build_local_wallet_response;

use aether_gateway_handler_support::public_support::build_unhandled_public_support_response;

pub(crate) async fn maybe_build_local_public_support_response(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    remote_addr: &std::net::SocketAddr,
    client_ip: std::net::IpAddr,
    request_body: Option<&Bytes>,
) -> Option<Response<Body>> {
    let response = build_local_public_support_response(
        state,
        request_context,
        headers,
        remote_addr,
        client_ip,
        request_body,
    )
    .await?;
    Some(support_auth_cookie_policy::finalize_refresh_cookie(
        response,
        headers,
        request_context.host_header.as_deref(),
        remote_addr,
    ))
}

async fn build_local_public_support_response(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    remote_addr: &std::net::SocketAddr,
    client_ip: std::net::IpAddr,
    request_body: Option<&Bytes>,
) -> Option<Response<Body>> {
    let decision = request_context.control_decision.as_ref()?;
    if decision.route_class.as_deref() != Some("public_support") {
        return None;
    }

    if decision.route_family.as_deref() == Some("auth") {
        return maybe_build_local_auth_response(
            state,
            request_context,
            headers,
            client_ip,
            request_body,
        )
        .await;
    }

    if decision.route_family.as_deref() == Some("oauth") {
        return maybe_build_local_oauth_response(
            state,
            request_context,
            headers,
            client_ip,
            request_body,
        )
        .await;
    }

    if decision.route_family.as_deref() == Some("dashboard") {
        return Some(maybe_build_local_dashboard_response(state, request_context, headers).await);
    }

    if decision.route_family.as_deref() == Some("monitoring_user") {
        return maybe_build_local_user_monitoring_response(state, request_context, headers).await;
    }

    if decision.route_family.as_deref() == Some("announcement_user") {
        return maybe_build_local_announcement_user_response(
            state,
            request_context,
            headers,
            request_body,
        )
        .await;
    }

    if decision.route_family.as_deref() == Some("wallet") {
        if let Some(response) = maybe_build_local_wallet_response(
            state,
            request_context,
            headers,
            client_ip,
            request_body,
        )
        .await
        {
            return Some(response);
        }
        return Some(build_unhandled_public_support_response(request_context));
    }

    if decision.route_family.as_deref() == Some("billing") {
        if let Some(response) = maybe_build_local_billing_response(
            state,
            request_context,
            headers,
            client_ip,
            request_body,
        )
        .await
        {
            return Some(response);
        }
        return Some(build_unhandled_public_support_response(request_context));
    }

    if decision.route_family.as_deref() == Some("ccswitch") {
        if let Some(response) = maybe_build_local_ccswitch_response(state, request_context).await {
            return Some(response);
        }
        return Some(build_unhandled_public_support_response(request_context));
    }

    if decision.route_family.as_deref() == Some("users_me") {
        return maybe_build_local_users_me_response(
            state,
            request_context,
            headers,
            remote_addr,
            request_body,
        )
        .await;
    }

    if decision.route_family.as_deref() == Some("payment_callback") {
        return maybe_build_local_payment_callback_response(
            state,
            request_context,
            headers,
            request_body,
        )
        .await;
    }

    if decision.route_family.as_deref() == Some("models") {
        if decision.auth_context.is_none() {
            return Some(build_models_auth_error_response(
                models_api_format(request_context).unwrap_or("openai:chat"),
            ));
        }
        if let Some(response) = maybe_build_local_models_response(state, request_context).await {
            return Some(response);
        }
    }

    if decision.route_family.as_deref() == Some("auth_public") {
        if decision.route_kind.as_deref() == Some("registration_settings")
            && request_context.request_path == "/api/auth/registration-settings"
        {
            let payload = build_auth_registration_settings_payload(state).await.ok()?;
            return Some(Json(payload).into_response());
        }

        if decision.route_kind.as_deref() == Some("settings")
            && request_context.request_path == "/api/auth/settings"
        {
            let payload = build_auth_settings_payload(state).await.ok()?;
            return Some(Json(payload).into_response());
        }
    }

    if decision.route_family.as_deref() == Some("announcements") {
        return maybe_build_local_public_announcements_response(state, request_context, headers)
            .await;
    }

    if decision.route_family.as_deref() == Some("public_catalog") {
        if matches!(
            decision.route_kind.as_deref(),
            Some("health_api_formats" | "health_models" | "health_related")
        ) {
            if let Err(response) =
                resolve_authenticated_local_user(state, request_context, headers).await
            {
                return Some(response.into());
            }
        }

        if decision.route_kind.as_deref() == Some("site_info")
            && request_context.request_path == "/api/public/site-info"
        {
            let site_name = state
                .read_system_config_json_value("site_name")
                .await
                .ok()
                .flatten()
                .and_then(|value| value.as_str().map(ToOwned::to_owned))
                .unwrap_or_else(|| "Aether".to_string());
            let site_subtitle = state
                .read_system_config_json_value("site_subtitle")
                .await
                .ok()
                .flatten()
                .and_then(|value| value.as_str().map(ToOwned::to_owned))
                .unwrap_or_else(|| "AI Gateway".to_string());
            return Some(
                Json(json!({
                    "site_name": site_name,
                    "site_subtitle": site_subtitle,
                }))
                .into_response(),
            );
        }

        if decision.route_kind.as_deref() == Some("health_api_formats")
            && request_context.request_path == "/api/public/health/api-formats"
        {
            let lookback_hours = query_param_value(
                request_context.request_query_string.as_deref(),
                "lookback_hours",
            )
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| (1..=168).contains(value))
            .unwrap_or(6);
            let per_format_limit = query_param_value(
                request_context.request_query_string.as_deref(),
                "per_format_limit",
            )
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (10..=500).contains(value))
            .unwrap_or(100);
            let payload = build_api_format_health_monitor_payload(
                state,
                lookback_hours,
                per_format_limit,
                ApiFormatHealthMonitorOptions {
                    include_api_path: true,
                    include_provider_count: false,
                    include_key_count: false,
                },
            )
            .await?;
            return Some(Json(payload).into_response());
        }

        if decision.route_kind.as_deref() == Some("health_models")
            && request_context.request_path == "/api/public/health/models"
        {
            let lookback_hours = query_param_value(
                request_context.request_query_string.as_deref(),
                "lookback_hours",
            )
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| (1..=168).contains(value))
            .unwrap_or(6);
            let model_limit = query_param_value(
                request_context.request_query_string.as_deref(),
                "model_limit",
            )
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (1..=50).contains(value))
            .unwrap_or(12);
            let per_model_limit = query_param_value(
                request_context.request_query_string.as_deref(),
                "per_model_limit",
            )
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (10..=500).contains(value))
            .unwrap_or(100);
            let payload = build_model_health_monitor_payload(
                state,
                lookback_hours,
                model_limit,
                per_model_limit,
                ModelHealthMonitorOptions {
                    include_provider_count: false,
                },
            )
            .await?;
            return Some(Json(payload).into_response());
        }

        if decision.route_kind.as_deref() == Some("health_related")
            && request_context.request_path == "/api/public/health/related"
        {
            let Some(dimension) =
                query_param_value(request_context.request_query_string.as_deref(), "dimension")
                    .and_then(|value| HealthMonitorRelationDimension::parse(&value))
            else {
                return Some(
                    (
                        http::StatusCode::BAD_REQUEST,
                        Json(json!({ "detail": "dimension 必须是 endpoint 或 model" })),
                    )
                        .into_response(),
                );
            };
            if matches!(dimension, HealthMonitorRelationDimension::Provider) {
                return Some(
                    (
                        http::StatusCode::BAD_REQUEST,
                        Json(json!({ "detail": "公开健康监控不支持 provider 维度" })),
                    )
                        .into_response(),
                );
            }
            let Some(value) =
                query_param_value(request_context.request_query_string.as_deref(), "value")
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
            else {
                return Some(
                    (
                        http::StatusCode::BAD_REQUEST,
                        Json(json!({ "detail": "value 不能为空" })),
                    )
                        .into_response(),
                );
            };
            let lookback_hours = query_param_value(
                request_context.request_query_string.as_deref(),
                "lookback_hours",
            )
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| (1..=168).contains(value))
            .unwrap_or(6);
            let related_limit = query_param_value(
                request_context.request_query_string.as_deref(),
                "related_limit",
            )
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (1..=50).contains(value))
            .unwrap_or(8);
            let per_item_limit = query_param_value(
                request_context.request_query_string.as_deref(),
                "per_item_limit",
            )
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (10..=500).contains(value))
            .unwrap_or(100);
            let payload = build_related_health_monitor_payload(
                state,
                lookback_hours,
                dimension,
                &value,
                related_limit,
                per_item_limit,
                false,
            )
            .await?;
            return Some(Json(payload).into_response());
        }
    }

    if decision.route_family.as_deref() == Some("modules") {
        if decision.route_kind.as_deref() == Some("user_status")
            && request_context.request_path == "/api/modules/user-status"
        {
            return Some(
                match build_public_user_modules_status_payload(state).await {
                    Ok(payload) => Json(payload).into_response(),
                    Err(error) => error.into_response(),
                },
            );
        }
        if decision.route_kind.as_deref() == Some("auth_status")
            && request_context.request_path == "/api/modules/auth-status"
        {
            let payload = build_public_auth_modules_status_payload(state).await.ok()?;
            return Some(Json(payload).into_response());
        }
    }

    if decision.route_family.as_deref() == Some("system_catalog") {
        if decision.route_kind.as_deref() == Some("health")
            && request_context.request_path == "/health"
        {
            return Some(Json(json!({ "status": "healthy" })).into_response());
        }

        if decision.route_kind.as_deref() == Some("health")
            && request_context.request_path == "/v1/health"
        {
            return Some(Json(json!({ "status": "ok" })).into_response());
        }

        if decision.route_kind.as_deref() == Some("root") && request_context.request_path == "/" {
            return Some(Json(json!({ "status": "running" })).into_response());
        }

        if decision.route_kind.as_deref() == Some("test_connection")
            && request_context.request_path == "/v1/test-connection"
        {
            return maybe_build_local_test_connection_response(state, request_context, headers)
                .await;
        }

        if decision.route_kind.as_deref() == Some("test_connection")
            && request_context.request_path == "/test-connection"
        {
            return Some(
                (
                    http::StatusCode::GONE,
                    Json(json!({
                        "detail": "Deprecated endpoint. Please use /v1/test-connection.",
                    })),
                )
                    .into_response(),
            );
        }
    }

    None
}
