//! The anonymous announcement reads: `GET /api/announcements`,
//! `GET /api/announcements/active` and `GET /api/announcements/{id}`.

use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};

use aether_domain_users::host::data_layer_error;
use aether_gateway_control::{GatewayControlDecision, PublicRequestContext};
use aether_gateway_handler_support::public_support::build_unhandled_public_support_response;

use super::announcements_shared::{
    announcement_is_public_at, announcements_bad_request_response, announcements_internal_detail,
    announcements_internal_error_response, announcements_not_found_response,
    build_public_announcement_list_payload, build_public_announcement_payload,
    parse_public_announcements_query, public_announcement_id_from_path,
};
use crate::host::SupportHost;

pub async fn maybe_build_local_public_announcements_response<H>(
    state: &H,
    request_context: &PublicRequestContext<GatewayControlDecision>,
    _headers: &http::HeaderMap,
) -> Option<Response<Body>>
where
    H: SupportHost,
{
    let decision = request_context.control_decision.as_ref()?;
    if decision.route_family.as_deref() != Some("announcements") {
        return None;
    }
    if !state.data().has_announcement_reader() {
        return None;
    }

    match decision.route_kind.as_deref() {
        Some("list")
            if request_context.request_method == http::Method::GET
                && matches!(
                    request_context.request_path.as_str(),
                    "/api/announcements" | "/api/announcements/"
                ) =>
        {
            let mut query = match parse_public_announcements_query(
                request_context.request_query_string.as_deref(),
                true,
                50,
            ) {
                Ok(value) => value,
                Err(detail) => return Some(announcements_bad_request_response(detail)),
            };
            // This route is anonymous. Drafts and scheduled announcements are
            // only visible through the authenticated admin surface.
            query.active_only = true;
            query.now_unix_secs = Some(chrono::Utc::now().timestamp().max(0) as u64);
            let page = match state.data().list_announcements(&query).await {
                Ok(value) => value,
                Err(err) => {
                    return Some(announcements_internal_error_response(
                        announcements_internal_detail(data_layer_error(err)),
                    ))
                }
            };
            Some(Json(build_public_announcement_list_payload(page)).into_response())
        }
        Some("active")
            if request_context.request_method == http::Method::GET
                && matches!(
                    request_context.request_path.as_str(),
                    "/api/announcements/active" | "/api/announcements/active/"
                ) =>
        {
            let query = aether_data_contracts::repository::announcements::AnnouncementListQuery {
                active_only: true,
                offset: 0,
                limit: 10,
                now_unix_secs: Some(chrono::Utc::now().timestamp().max(0) as u64),
            };
            let page = match state.data().list_announcements(&query).await {
                Ok(value) => value,
                Err(err) => {
                    return Some(announcements_internal_error_response(
                        announcements_internal_detail(data_layer_error(err)),
                    ))
                }
            };
            Some(Json(build_public_announcement_list_payload(page)).into_response())
        }
        Some("detail") => {
            let Some(announcement_id) =
                public_announcement_id_from_path(&request_context.request_path)
            else {
                return Some(build_unhandled_public_support_response(request_context));
            };
            let announcement = match state.data().find_announcement_by_id(announcement_id).await {
                Ok(Some(value)) => value,
                Ok(None) => return Some(announcements_not_found_response()),
                Err(err) => {
                    return Some(announcements_internal_error_response(
                        announcements_internal_detail(data_layer_error(err)),
                    ))
                }
            };
            if !announcement_is_public_at(&announcement, chrono::Utc::now()) {
                return Some(announcements_not_found_response());
            }
            Some(Json(build_public_announcement_payload(&announcement)).into_response())
        }
        _ => Some(build_unhandled_public_support_response(request_context)),
    }
}
