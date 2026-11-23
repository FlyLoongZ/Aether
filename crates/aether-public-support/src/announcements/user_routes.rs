//! The per-user announcement routes: the list, the unread count, the required
//! unread list, read-all and the per-announcement read status.

use aether_data_contracts::repository::announcements::UserAnnouncementListQuery;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

use aether_domain_users::host::data_layer_error;
use aether_gateway_control::{GatewayControlDecision, PublicRequestContext};
use aether_gateway_handler_support::public_support::build_unhandled_public_support_response;
use aether_public_auth::auth_session::resolve_authenticated_local_user;
use aether_public_auth::ApiError;

use super::announcements_shared::{
    announcement_is_public_at, announcements_bad_request_response, announcements_internal_detail,
    announcements_internal_error_response, announcements_not_found_response,
    build_public_announcement_payload, read_status_announcement_id_from_path,
};
use crate::host::SupportHost;

#[derive(Debug, serde::Deserialize)]
struct AnnouncementReadStatusRequest {
    is_read: bool,
}

fn parse_announcement_read_status_request(
    request_body: Option<&axum::body::Bytes>,
) -> Result<AnnouncementReadStatusRequest, ApiError> {
    match request_body {
        Some(body) if !body.is_empty() => Ok(
            serde_json::from_slice::<AnnouncementReadStatusRequest>(body)
                .map_err(|_| announcements_bad_request_response("invalid read-status payload"))?,
        ),
        _ => Ok(AnnouncementReadStatusRequest { is_read: true }),
    }
}

fn parse_user_announcements_query(
    raw: Option<&str>,
    now_unix_secs: u64,
) -> Result<UserAnnouncementListQuery, String> {
    let mut query = UserAnnouncementListQuery {
        unread_only: false,
        offset: 0,
        limit: 20,
        now_unix_secs,
    };
    let mut seen = std::collections::BTreeSet::new();
    for (key, value) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        if !seen.insert(key.clone()) {
            return Err(format!("duplicate announcement query parameter: {key}"));
        }
        match key.as_ref() {
            "limit" => {
                query.limit = value.parse().map_err(|_| "invalid announcement limit")?;
            }
            "offset" => {
                query.offset = value.parse().map_err(|_| "invalid announcement offset")?;
            }
            "unread_only" => {
                query.unread_only = value
                    .parse()
                    .map_err(|_| "unread_only must be true or false")?;
            }
            _ => return Err(format!("unsupported announcement query parameter: {key}")),
        }
    }
    query.validate().map_err(|err| err.to_string())?;
    Ok(query)
}

pub async fn maybe_build_local_announcement_user_response<H>(
    state: &H,
    request_context: &PublicRequestContext<GatewayControlDecision>,
    headers: &http::HeaderMap,
    request_body: Option<&axum::body::Bytes>,
) -> Option<Response<Body>>
where
    H: SupportHost,
{
    let decision = request_context.control_decision.as_ref()?;
    if decision.route_family.as_deref() != Some("announcement_user") {
        return None;
    }
    if !state.data().has_announcement_reader() {
        return None;
    }

    let auth = match resolve_authenticated_local_user(state, request_context, headers).await {
        Ok(value) => value,
        Err(response) => return Some(response.into()),
    };
    let now = chrono::Utc::now();
    let now_unix_secs = now.timestamp().max(0) as u64;

    match decision.route_kind.as_deref() {
        Some("list")
            if request_context.request_method == http::Method::GET
                && matches!(
                    request_context.request_path.as_str(),
                    "/api/announcements/users/me" | "/api/announcements/users/me/"
                ) =>
        {
            let query = match parse_user_announcements_query(
                request_context.request_query_string.as_deref(),
                now_unix_secs,
            ) {
                Ok(query) => query,
                Err(detail) => return Some(announcements_bad_request_response(detail)),
            };
            let page = match state
                .data()
                .list_user_announcements(&auth.user.id, &query)
                .await
            {
                Ok(page) => page,
                Err(err) => {
                    return Some(announcements_internal_error_response(
                        announcements_internal_detail(data_layer_error(err)),
                    ))
                }
            };
            let items = page
                .items
                .iter()
                .map(|item| {
                    let mut value = build_public_announcement_payload(&item.announcement);
                    value["is_read"] = json!(item.is_read);
                    value
                })
                .collect::<Vec<_>>();
            Some(
                Json(json!({
                    "items": items,
                    "total": page.total,
                    "unread_count": page.unread_count,
                    "limit": query.limit,
                    "offset": query.offset,
                }))
                .into_response(),
            )
        }
        Some("unread_count")
            if request_context.request_method == http::Method::GET
                && matches!(
                    request_context.request_path.as_str(),
                    "/api/announcements/users/me/unread-count"
                        | "/api/announcements/users/me/unread-count/"
                ) =>
        {
            let unread_count = match state
                .data()
                .count_unread_active_announcements(&auth.user.id, now_unix_secs)
                .await
            {
                Ok(value) => value,
                Err(err) => {
                    return Some(announcements_internal_error_response(
                        announcements_internal_detail(data_layer_error(err)),
                    ))
                }
            };
            Some(Json(json!({ "unread_count": unread_count })).into_response())
        }
        Some("required_unread")
            if request_context.request_method == http::Method::GET
                && matches!(
                    request_context.request_path.as_str(),
                    "/api/announcements/users/me/required-unread"
                        | "/api/announcements/users/me/required-unread/"
                ) =>
        {
            let items = match state
                .data()
                .list_required_unread_active_announcements(&auth.user.id, now_unix_secs, 20)
                .await
            {
                Ok(value) => value,
                Err(err) => {
                    return Some(announcements_internal_error_response(
                        announcements_internal_detail(data_layer_error(err)),
                    ))
                }
            };
            let payload_items = items
                .iter()
                .map(build_public_announcement_payload)
                .collect::<Vec<_>>();
            Some(
                Json(json!({
                    "items": payload_items,
                    "total": payload_items.len(),
                }))
                .into_response(),
            )
        }
        Some("read_all")
            if request_context.request_method == http::Method::POST
                && matches!(
                    request_context.request_path.as_str(),
                    "/api/announcements/read-all" | "/api/announcements/read-all/"
                ) =>
        {
            if let Err(response) =
                mark_all_announcements_read(state, &auth.user.id, now_unix_secs).await
            {
                return Some(response.into());
            }
            Some(Json(json!({ "message": "已全部标记为已读" })).into_response())
        }
        Some("read_status") if request_context.request_method == http::Method::PATCH => {
            let request = match parse_announcement_read_status_request(request_body) {
                Ok(value) => value,
                Err(response) => return Some(response.into()),
            };
            if !request.is_read {
                return Some(announcements_bad_request_response(
                    "is_read must be true for read-status updates",
                ));
            }
            let announcement_id =
                match read_status_announcement_id_from_path(&request_context.request_path) {
                    Some(value) => value,
                    None => return Some(build_unhandled_public_support_response(request_context)),
                };
            match state.data().find_announcement_by_id(announcement_id).await {
                Ok(Some(announcement)) if announcement_is_public_at(&announcement, now) => {}
                Ok(Some(_)) => return Some(announcements_not_found_response()),
                Ok(None) => return Some(announcements_not_found_response()),
                Err(err) => {
                    return Some(announcements_internal_error_response(
                        announcements_internal_detail(data_layer_error(err)),
                    ))
                }
            }
            if let Err(err) = state
                .data()
                .mark_announcement_as_read(&auth.user.id, announcement_id, now_unix_secs)
                .await
            {
                return Some(announcements_internal_error_response(
                    announcements_internal_detail(data_layer_error(err)),
                ));
            }
            Some(Json(json!({ "message": "公告已标记为已读" })).into_response())
        }
        _ => Some(build_unhandled_public_support_response(request_context)),
    }
}

async fn mark_all_announcements_read<H>(
    state: &H,
    user_id: &str,
    now_unix_secs: u64,
) -> Result<(), ApiError>
where
    H: SupportHost,
{
    let mut offset = 0usize;
    const PAGE_SIZE: usize = 200;

    loop {
        let page = state
            .data()
            .list_announcements(
                &aether_data_contracts::repository::announcements::AnnouncementListQuery {
                    active_only: true,
                    offset,
                    limit: PAGE_SIZE,
                    now_unix_secs: Some(now_unix_secs),
                },
            )
            .await
            .map_err(|err| {
                announcements_internal_error_response(announcements_internal_detail(
                    data_layer_error(err),
                ))
            })?;

        if page.items.is_empty() {
            return Ok(());
        }

        for announcement in &page.items {
            state
                .data()
                .mark_announcement_as_read(user_id, &announcement.id, now_unix_secs)
                .await
                .map_err(|err| {
                    announcements_internal_error_response(announcements_internal_detail(
                        data_layer_error(err),
                    ))
                })?;
        }

        offset += page.items.len();
        if offset >= page.total as usize {
            return Ok(());
        }
    }
}
