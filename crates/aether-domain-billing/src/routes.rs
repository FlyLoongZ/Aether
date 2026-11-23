//! Route dispatch for the billing family.
//!
//! [`maybe_build_local_admin_billing_routes_response`] tries the `billing_manage`
//! family, then hands the same request to `payments` and `wallets`, which answer
//! their own `route_family` values. `billing_manage` answers the two
//! dashboard-shaped routes first (`provider-accounts`, `provider-expenses`), then
//! gates on the route shape, then dispatches presets / rules / collectors / plans.
//!
//! A path that survives the gate but has no handler answers `503 Admin billing
//! data unavailable`: the router advertised the route and the module does not know
//! it.

use super::{
    build_admin_billing_data_unavailable_response, collectors, payments, plans, presets,
    provider_accounts, provider_expenses, rules, wallets,
};
use aether_admin_api::{AdminAppState, AdminRequestContext, AdminRouteRequest, AdminRouteResult};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::Response,
};

use crate::host::BillingHost;

pub(crate) async fn maybe_build_local_admin_billing_routes_response<H: BillingHost>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult {
    if let Some(response) = maybe_build_local_admin_billing_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = payments::maybe_build_local_admin_payments_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = wallets::maybe_build_local_admin_wallets_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}

pub(crate) async fn maybe_build_local_admin_billing_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() != Some("billing_manage") {
        return Ok(None);
    }

    if let Some(response) = provider_accounts::response(state, request_context).await? {
        return Ok(Some(response));
    }
    if let Some(response) =
        provider_expenses::response(state, request_context, request_body).await?
    {
        return Ok(Some(response));
    }

    let path = request_context.path();
    let is_billing_route = (request_context.method() == http::Method::GET
        && matches!(
            path,
            "/api/admin/billing/presets" | "/api/admin/billing/presets/"
        ))
        || (request_context.method() == http::Method::POST
            && matches!(
                path,
                "/api/admin/billing/presets/apply" | "/api/admin/billing/presets/apply/"
            ))
        || (request_context.method() == http::Method::GET
            && matches!(
                path,
                "/api/admin/billing/rules" | "/api/admin/billing/rules/"
            ))
        || (request_context.method() == http::Method::GET
            && path.starts_with("/api/admin/billing/rules/")
            && path.matches('/').count() == 5)
        || (request_context.method() == http::Method::POST
            && matches!(
                path,
                "/api/admin/billing/rules" | "/api/admin/billing/rules/"
            ))
        || (request_context.method() == http::Method::PUT
            && path.starts_with("/api/admin/billing/rules/")
            && path.matches('/').count() == 5)
        || (request_context.method() == http::Method::GET
            && matches!(
                path,
                "/api/admin/billing/collectors" | "/api/admin/billing/collectors/"
            ))
        || (request_context.method() == http::Method::GET
            && path.starts_with("/api/admin/billing/collectors/")
            && path.matches('/').count() == 5)
        || (request_context.method() == http::Method::POST
            && matches!(
                path,
                "/api/admin/billing/collectors" | "/api/admin/billing/collectors/"
            ))
        || (request_context.method() == http::Method::PUT
            && path.starts_with("/api/admin/billing/collectors/")
            && path.matches('/').count() == 5)
        || (matches!(
            request_context.method(),
            &http::Method::GET | &http::Method::POST
        ) && matches!(
            path,
            "/api/admin/billing/plans" | "/api/admin/billing/plans/"
        ))
        || (request_context.method() == http::Method::PUT
            && path.starts_with("/api/admin/billing/plans/")
            && path.matches('/').count() == 5)
        || (request_context.method() == http::Method::DELETE
            && path.starts_with("/api/admin/billing/plans/")
            && path.matches('/').count() == 5)
        || (request_context.method() == http::Method::PATCH
            && path.starts_with("/api/admin/billing/plans/")
            && path.ends_with("/status")
            && path.matches('/').count() == 6);

    if !is_billing_route {
        return Ok(None);
    }

    if let Some(response) = presets::maybe_build_local_admin_billing_presets_response(
        state,
        request_context,
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        rules::maybe_build_local_admin_billing_rules_response(state, request_context, request_body)
            .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) = collectors::maybe_build_local_admin_billing_collectors_response(
        state,
        request_context,
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        plans::maybe_build_local_admin_billing_plans_response(state, request_context, request_body)
            .await?
    {
        return Ok(Some(response));
    }

    let _ = decision.route_kind.as_deref();
    Ok(Some(build_admin_billing_data_unavailable_response()))
}
