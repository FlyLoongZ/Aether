//! Public billing surfaces: the read-only plan catalogue and a user's plan
//! entitlements. External payment checkout is retired; plans are granted by an
//! administrator through the admin API.

use aether_contracts::rfc3339_utc;
use aether_domain_billing::host::data_layer_error;
use aether_domain_billing::plans::{billing_plan_payload, plan_has_package_rights};
use aether_public_auth::auth_session::resolve_authenticated_local_user;
use aether_public_auth::build_auth_error_response;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use chrono::Utc;
use serde_json::json;

use crate::host::BillingSurfaceHost;
use crate::GatewayPublicRequestContext;

const BILLING_STORAGE_UNAVAILABLE_DETAIL: &str = "套餐后端暂不可用";

fn billing_storage_unavailable_response() -> Response<Body> {
    build_auth_error_response(
        http::StatusCode::SERVICE_UNAVAILABLE,
        BILLING_STORAGE_UNAVAILABLE_DETAIL,
        false,
    )
}

fn entitlement_payload(
    record: &aether_data_contracts::repository::billing::UserPlanEntitlementRecord,
) -> serde_json::Value {
    json!({
        "id": record.id,
        "user_id": record.user_id,
        "plan_id": record.plan_id,
        "payment_order_id": record.payment_order_id,
        "status": record.status,
        "starts_at": rfc3339_utc(record.starts_at),
        "expires_at": rfc3339_utc(record.expires_at),
        "entitlements": record.entitlements_snapshot,
        "created_at": rfc3339_utc(record.created_at),
        "updated_at": rfc3339_utc(record.updated_at),
    })
}

pub(crate) async fn handle_billing_plans_list<H>(state: &H) -> Response<Body>
where
    H: BillingSurfaceHost,
{
    let plans = match state
        .data()
        .list_billing_plans(false)
        .await
        .map_err(data_layer_error)
    {
        Ok(Some(value)) => value,
        Ok(None) => return billing_storage_unavailable_response(),
        Err(err) => {
            return build_auth_error_response(
                http::StatusCode::INTERNAL_SERVER_ERROR,
                format!("billing plan lookup failed: {err:?}"),
                false,
            )
        }
    };
    let items = plans
        .iter()
        .filter(|plan| plan_has_package_rights(plan))
        .map(billing_plan_payload)
        .collect::<Vec<_>>();
    Json(json!({"items": items, "total": items.len()})).into_response()
}

pub(crate) async fn handle_billing_entitlements<H>(
    state: &H,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
) -> Response<Body>
where
    H: BillingSurfaceHost,
{
    let auth = match resolve_authenticated_local_user(state, request_context, headers).await {
        Ok(value) => value,
        Err(response) => return response.into(),
    };
    let entitlements = match state
        .data()
        .list_user_plan_entitlements(&auth.user.id)
        .await
        .map_err(data_layer_error)
    {
        Ok(Some(value)) => value,
        Ok(None) => return billing_storage_unavailable_response(),
        Err(err) => {
            return build_auth_error_response(
                http::StatusCode::INTERNAL_SERVER_ERROR,
                format!("billing entitlement lookup failed: {err:?}"),
                false,
            )
        }
    };
    let now = Utc::now();
    let items = entitlements
        .iter()
        .map(|record| {
            let mut payload = entitlement_payload(record);
            payload["active"] = json!(
                record.status == "active" && record.starts_at <= now && record.expires_at > now
            );
            payload
        })
        .collect::<Vec<_>>();
    Json(json!({"items": items, "total": items.len()})).into_response()
}

pub async fn maybe_build_local_billing_response<H>(
    state: &H,
    request_context: &GatewayPublicRequestContext,
    _headers: &http::HeaderMap,
    _client_ip: std::net::IpAddr,
    _request_body: Option<&Bytes>,
) -> Option<Response<Body>>
where
    H: BillingSurfaceHost,
{
    let decision = request_context.control_decision.as_ref()?;
    if decision.route_family.as_deref() != Some("billing") {
        return None;
    }
    match decision.route_kind.as_deref() {
        Some("plans") if request_context.request_path == "/api/billing/plans" => {
            Some(handle_billing_plans_list(state).await)
        }
        Some("entitlements") if request_context.request_path == "/api/billing/entitlements" => {
            Some(handle_billing_entitlements(state, request_context, _headers).await)
        }
        _ => None,
    }
}
