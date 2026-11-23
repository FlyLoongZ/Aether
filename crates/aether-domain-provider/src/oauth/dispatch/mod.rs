//! The `provider_oauth_manage` route dispatch: twenty-one route kinds, seventeen answered
//! here and four with "backend unavailable".
//!
//! [`maybe_build_local_admin_provider_oauth_response`] reads `decision.route_family`, matches
//! `route_kind` + method + the exact path shape, and hands off to the module that owns the
//! route. Path parsing is `shared::paths`' `admin_provider_oauth_*`, so no module here
//! invents which segment is a provider id.
//!
//! Most routes wrap their response in [`helpers::attach_admin_provider_oauth_audit_response`],
//! which tags a successful response with an `AdminAuditEvent`. The `supported-types` list,
//! the task status reads and the device poll attach their own events instead. The four
//! backend-bound kinds answer `503 provider oauth backend unavailable`, not `404`.

use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};

use crate::oauth::host::ProviderOAuthHost;
use crate::oauth::state::{
    build_admin_provider_oauth_backend_unavailable_response,
    build_admin_provider_oauth_supported_types_payload,
};
use crate::shared::paths::{
    admin_provider_oauth_agent_identity_import_task_provider_id,
    admin_provider_oauth_batch_import_provider_id,
    admin_provider_oauth_batch_import_task_provider_id, admin_provider_oauth_complete_key_id,
    admin_provider_oauth_complete_provider_id, admin_provider_oauth_cookie_provider_id,
    admin_provider_oauth_cookie_task_provider_id,
    admin_provider_oauth_device_authorize_provider_id, admin_provider_oauth_import_provider_id,
    admin_provider_oauth_refresh_key_id, admin_provider_oauth_start_key_id,
    admin_provider_oauth_start_provider_id,
};

mod batch;
mod complete;
mod cookie;
mod cookie_task;
mod device;
mod helpers;
mod import;
mod kiro;
mod refresh;
mod start;
mod tasks;
mod token_import;

pub async fn maybe_build_local_admin_provider_oauth_response<H: ProviderOAuthHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("provider_oauth_manage") {
        return Ok(None);
    }

    let route_kind = decision.route_kind.as_deref();
    let method = &request_context.method();

    if route_kind == Some("supported_types")
        && *method == http::Method::GET
        && request_context.path() == "/api/admin/provider-oauth/supported-types"
    {
        return Ok(Some(
            Json(build_admin_provider_oauth_supported_types_payload()).into_response(),
        ));
    }

    if route_kind == Some("start_key_oauth") && *method == http::Method::POST {
        let response = start::handle_admin_provider_oauth_start_key(state, request_context).await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_authorization_started",
            "start_provider_oauth_for_key",
            "provider_key",
            admin_provider_oauth_start_key_id(request_context.path()),
        )));
    }

    if route_kind == Some("start_provider_oauth") && *method == http::Method::POST {
        let response =
            start::handle_admin_provider_oauth_start_provider(state, request_context).await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_authorization_started",
            "start_provider_oauth_for_provider",
            "provider",
            admin_provider_oauth_start_provider_id(request_context.path()),
        )));
    }

    if route_kind == Some("get_batch_import_task_status") && *method == http::Method::GET {
        return Ok(Some(
            tasks::handle_admin_provider_oauth_batch_import_task_status(state, request_context)
                .await?,
        ));
    }

    if route_kind == Some("get_agent_identity_import_task_status") && *method == http::Method::GET {
        return Ok(Some(
            tasks::handle_admin_provider_oauth_agent_identity_import_task_status(
                state,
                request_context,
            )
            .await?,
        ));
    }

    if route_kind == Some("get_cookie_authorize_task_status") && *method == http::Method::GET {
        return Ok(Some(
            tasks::handle_admin_provider_oauth_cookie_task_status(state, request_context).await?,
        ));
    }

    if route_kind == Some("complete_key_oauth") && *method == http::Method::POST {
        let response = complete::handle_admin_provider_oauth_complete_key(
            state,
            request_context,
            request_body,
        )
        .await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_completed",
            "complete_provider_oauth_for_key",
            "provider_key",
            admin_provider_oauth_complete_key_id(request_context.path()),
        )));
    }

    if route_kind == Some("refresh_key_oauth") && *method == http::Method::POST {
        let response =
            refresh::handle_admin_provider_oauth_refresh_key(state, request_context).await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_refreshed",
            "refresh_provider_oauth_for_key",
            "provider_key",
            admin_provider_oauth_refresh_key_id(request_context.path()),
        )));
    }

    if route_kind == Some("complete_provider_oauth") && *method == http::Method::POST {
        let response = complete::handle_admin_provider_oauth_complete_provider(
            state,
            request_context,
            request_body,
        )
        .await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_completed",
            "complete_provider_oauth_for_provider",
            "provider",
            admin_provider_oauth_complete_provider_id(request_context.path()),
        )));
    }

    if route_kind == Some("import_refresh_token") && *method == http::Method::POST {
        let (event_name, action) =
            helpers::admin_provider_oauth_single_import_audit_taxonomy(request_body);
        let response = import::handle_admin_provider_oauth_import_refresh_token(
            state,
            request_context,
            request_body,
        )
        .await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            event_name,
            action,
            "provider",
            admin_provider_oauth_import_provider_id(request_context.path()),
        )));
    }

    if route_kind == Some("cookie_authorize") && *method == http::Method::POST {
        let response = cookie::handle_admin_provider_oauth_cookie_authorize(
            state,
            request_context,
            request_body,
        )
        .await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_cookie_authorized",
            "authorize_provider_oauth_with_cookie",
            "provider",
            admin_provider_oauth_cookie_provider_id(request_context.path()),
        )));
    }

    if route_kind == Some("start_cookie_authorize_task") && *method == http::Method::POST {
        let response = cookie_task::handle_admin_provider_oauth_start_cookie_task(
            state,
            request_context,
            request_body,
        )
        .await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_cookie_task_started",
            "start_provider_oauth_cookie_task",
            "provider",
            admin_provider_oauth_cookie_task_provider_id(request_context.path()),
        )));
    }

    if route_kind == Some("batch_import_oauth") && *method == http::Method::POST {
        let response =
            batch::handle_admin_provider_oauth_batch_import(state, request_context, request_body)
                .await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_batch_import_completed",
            "batch_import_provider_oauth",
            "provider",
            admin_provider_oauth_batch_import_provider_id(request_context.path()),
        )));
    }

    if route_kind == Some("start_batch_import_oauth_task") && *method == http::Method::POST {
        let response = batch::handle_admin_provider_oauth_start_batch_import_task(
            state,
            request_context,
            request_body,
        )
        .await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_batch_import_started",
            "start_provider_oauth_batch_import",
            "provider",
            admin_provider_oauth_batch_import_task_provider_id(request_context.path()),
        )));
    }

    if route_kind == Some("start_agent_identity_import_task") && *method == http::Method::POST {
        let response = batch::handle_admin_provider_oauth_start_agent_identity_import_task(
            state,
            request_context,
            request_body,
        )
        .await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_agent_identity_import_started",
            "start_provider_agent_identity_import",
            "provider",
            admin_provider_oauth_agent_identity_import_task_provider_id(request_context.path()),
        )));
    }

    if route_kind == Some("device_authorize") && *method == http::Method::POST {
        let response = device::handle_admin_provider_oauth_device_authorize(
            state,
            request_context,
            request_body,
        )
        .await?;
        return Ok(Some(helpers::attach_admin_provider_oauth_audit_response(
            state,
            response,
            "admin_provider_oauth_device_authorization_started",
            "start_provider_oauth_device_authorization",
            "provider",
            admin_provider_oauth_device_authorize_provider_id(request_context.path()),
        )));
    }

    if route_kind == Some("device_poll") && *method == http::Method::POST {
        return Ok(Some(
            device::handle_admin_provider_oauth_device_poll(state, request_context, request_body)
                .await?,
        ));
    }

    if matches!(
        route_kind,
        Some(
            "refresh_key_oauth"
                | "import_refresh_token"
                | "cookie_authorize"
                | "start_cookie_authorize_task",
        )
    ) {
        return Ok(Some(
            build_admin_provider_oauth_backend_unavailable_response(),
        ));
    }

    Ok(None)
}

// Dispatch-specific helpers have moved to helpers.rs, so nothing remains here.
