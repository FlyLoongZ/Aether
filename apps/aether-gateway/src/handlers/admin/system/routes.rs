//! The system family's dispatch order, and the three foreign disposers in it.
//!
//! This dispatcher chains into three *other* admin families at fixed positions,
//! and those families are only nameable from inside the app. The order is
//! `management_tokens`, `auth::oauth` (app, `oauth_manage`), `modules`, the
//! `system_manage` routes, `model::catalog` (app, `model_catalog_manage`),
//! `adaptive`, `provider::pool` (app, `pool_manage`), then `proxy_nodes`.
//!
//! Each step returns `Ok(None)` when the route is not its own, so a changed
//! interleaving would change which family wins a shared path prefix. That is why
//! this is one function and not a list.

use crate::admin_api::{AdminRouteRequest, AdminRouteResult};
use aether_admin_system::{adaptive, management_tokens, modules, proxy_nodes, system_routes};

pub(crate) async fn maybe_build_local_admin_system_response(
    request: AdminRouteRequest<'_>,
) -> AdminRouteResult {
    let state = request.state();
    let request_context = request.request_context();
    let request_body = request.request_body();

    // core
    if let Some(response) = management_tokens::maybe_build_local_admin_management_tokens_response(
        &state,
        &request_context,
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) = crate::handlers::admin::auth::maybe_build_local_admin_oauth_response(
        &state,
        &request_context,
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        modules::maybe_build_local_admin_modules_response(&state, &request_context, request_body)
            .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) = system_routes::maybe_build_local_admin_core_system_response(
        &state,
        &request_context,
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        crate::handlers::admin::model::maybe_build_local_admin_model_catalog_response(
            &state,
            &request_context,
            request_body,
        )
        .await?
    {
        return Ok(Some(response));
    }

    // adaptive
    if let Some(response) =
        adaptive::maybe_build_local_admin_adaptive_response(&state, &request_context, request_body)
            .await?
    {
        return Ok(Some(response));
    }

    // pool
    if let Some(response) =
        crate::handlers::admin::provider::pool_admin::maybe_build_local_admin_pool_response(
            &state,
            &request_context,
            request_body,
        )
        .await?
    {
        return Ok(Some(response));
    }

    // proxy nodes
    if let Some(response) = proxy_nodes::maybe_build_local_admin_proxy_nodes_response(
        &state,
        &request_context,
        request.request_headers(),
        request.remote_addr(),
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}
