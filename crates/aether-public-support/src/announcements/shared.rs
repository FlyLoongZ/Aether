//! The payload builder, the query parser and the four response shapes the three
//! announcement route families share.

use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use serde_json::json;

use aether_contracts::handler_values::{query_param_optional_bool, query_param_value};
use aether_contracts::{rfc3339_utc, rfc3339_utc_opt, ContractError};
use aether_data_contracts::repository::announcements::{
    AnnouncementListQuery, StoredAnnouncement, StoredAnnouncementPage,
};

pub(super) fn announcement_is_public_at(
    announcement: &StoredAnnouncement,
    now: DateTime<Utc>,
) -> bool {
    announcement.is_active
        && announcement.start_time.is_none_or(|value| value <= now)
        && announcement.end_time.is_none_or(|value| value >= now)
}

pub(super) fn parse_public_announcements_query(
    query: Option<&str>,
    default_active_only: bool,
    default_limit: usize,
) -> Result<AnnouncementListQuery, String> {
    let active_only =
        query_param_optional_bool(query, "active_only").unwrap_or(default_active_only);
    let offset = query_param_value(query, "offset")
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| "offset must be a non-negative integer".to_string())
        })
        .transpose()?
        .unwrap_or(0);
    let limit = query_param_value(query, "limit")
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| "limit must be between 1 and 100".to_string())
                .and_then(|parsed| {
                    if (1..=100).contains(&parsed) {
                        Ok(parsed)
                    } else {
                        Err("limit must be between 1 and 100".to_string())
                    }
                })
        })
        .transpose()?
        .unwrap_or(default_limit);
    let now_unix_secs = active_only.then(|| chrono::Utc::now().timestamp().max(0) as u64);

    Ok(AnnouncementListQuery {
        active_only,
        offset,
        limit,
        now_unix_secs,
    })
}

pub(super) fn build_public_announcement_list_payload(
    page: StoredAnnouncementPage,
) -> serde_json::Value {
    let items = page
        .items
        .iter()
        .map(build_public_announcement_payload)
        .collect::<Vec<_>>();
    json!({
        "items": items,
        "total": page.total,
    })
}

pub(super) fn build_public_announcement_payload(
    announcement: &StoredAnnouncement,
) -> serde_json::Value {
    json!({
        "id": announcement.id,
        "title": announcement.title,
        "content": announcement.content,
        "type": announcement.kind,
        "priority": announcement.priority,
        "is_active": announcement.is_active,
        "is_pinned": announcement.is_pinned,
        "requires_ack": announcement.requires_ack,
        "author": {
            "id": announcement.author_id,
            "username": announcement.author_username,
        },
        "start_time": rfc3339_utc_opt(announcement.start_time),
        "end_time": rfc3339_utc_opt(announcement.end_time),
        "created_at": rfc3339_utc(announcement.created_at),
        "updated_at": rfc3339_utc(announcement.updated_at),
    })
}

pub(super) fn public_announcement_id_from_path(path: &str) -> Option<&str> {
    let trimmed = path.trim_end_matches('/');
    let announcement_id = trimmed.strip_prefix("/api/announcements/")?;
    if announcement_id.is_empty() || announcement_id.contains('/') {
        None
    } else {
        Some(announcement_id)
    }
}

pub(super) fn read_status_announcement_id_from_path(path: &str) -> Option<&str> {
    let trimmed = path.trim_end_matches('/');
    let trimmed = trimmed.strip_suffix("/read-status")?;
    let announcement_id = trimmed.strip_prefix("/api/announcements/")?;
    if announcement_id.is_empty() || announcement_id.contains('/') {
        None
    } else {
        Some(announcement_id)
    }
}

pub(super) fn announcements_bad_request_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(super) fn announcements_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "Announcement not found" })),
    )
        .into_response()
}

pub(super) fn announcements_internal_error_response(detail: impl Into<String>) -> Response<Body> {
    let _ = detail.into();
    (
        http::StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({ "detail": "Service temporarily unavailable" })),
    )
        .into_response()
}

/// The detail the internal-error body drops.
///
/// The app spelled this `GatewayError::into_message()`; `ContractError`'s
/// `Display` is the same sentence for a `Client` and the fixed `internal error`
/// for an `Internal`, which is exactly what this path's only reader (a log line
/// the body never renders) needs.
pub(super) fn announcements_internal_detail(err: ContractError) -> String {
    err.to_string()
}

pub(super) fn parse_optional_rfc3339(
    value: Option<&str>,
    field_name: &str,
) -> Result<Option<DateTime<Utc>>, String> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|datetime| Some(datetime.with_timezone(&Utc)))
        .map_err(|_| format!("{field_name} must be a valid RFC3339 datetime"))
}
