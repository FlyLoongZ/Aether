//! The five `/api/admin/gemini-files/**` read/delete route bodies.

use super::{
    admin_gemini_files_error_response, admin_gemini_files_key_capable,
    admin_gemini_files_now_unix_secs, ADMIN_GEMINI_FILES_DATA_UNAVAILABLE_DETAIL,
    ADMIN_GEMINI_FILES_DEFAULT_PAGE, ADMIN_GEMINI_FILES_DEFAULT_PAGE_SIZE,
    ADMIN_GEMINI_FILES_MAX_PAGE_SIZE,
};
use crate::host::{data_layer_error, FeaturesHost};
use crate::paths::{
    admin_gemini_file_mapping_id_from_path, is_admin_gemini_files_capable_keys_root,
    is_admin_gemini_files_mappings_root, is_admin_gemini_files_stats_root,
    ADMIN_GEMINI_FILES_MAPPING_ITEM_PATH_PREFIX,
};
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::handler_values::{query_param_optional_bool, query_param_value};
use aether_contracts::{rfc3339_utc, ContractError, UnixSecs};
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use axum::body::Body;
use axum::http::{self, Response};
use axum::response::IntoResponse;
use axum::Json;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
struct AdminGeminiFilesPageQuery {
    page: usize,
    page_size: usize,
    include_expired: bool,
    search: Option<String>,
}

fn admin_gemini_files_page_query(
    request_context: &AdminRequestContext<'_>,
) -> Result<Option<AdminGeminiFilesPageQuery>, ContractError> {
    let query = request_context.query_string();
    let page = match query_param_value(query, "page") {
        Some(raw) => raw.parse::<usize>().ok().filter(|value| *value >= 1),
        None => Some(ADMIN_GEMINI_FILES_DEFAULT_PAGE),
    }
    .ok_or_else(|| {
        ContractError::Internal("admin gemini files page query should validate".to_string())
    })?;
    let page_size = match query_param_value(query, "page_size") {
        Some(raw) => raw
            .parse::<usize>()
            .ok()
            .filter(|value| (1..=ADMIN_GEMINI_FILES_MAX_PAGE_SIZE).contains(value)),
        None => Some(ADMIN_GEMINI_FILES_DEFAULT_PAGE_SIZE),
    }
    .ok_or_else(|| {
        ContractError::Internal("admin gemini files page_size query should validate".to_string())
    })?;
    let include_expired = query_param_optional_bool(query, "include_expired").unwrap_or(false);
    let search = query_param_value(query, "search").and_then(|value| {
        let trimmed = value.trim().to_string();
        (!trimmed.is_empty()).then_some(trimmed)
    });
    Ok(Some(AdminGeminiFilesPageQuery {
        page,
        page_size,
        include_expired,
        search,
    }))
}

async fn admin_gemini_files_key_name_map<H: FeaturesHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<BTreeMap<String, String>, ContractError> {
    let capable_keys = admin_gemini_files_all_keys(state).await?;
    Ok(capable_keys
        .into_iter()
        .map(|key| (key.id, key.name))
        .collect())
}

async fn admin_gemini_files_username_map<'a, H: FeaturesHost + ?Sized, I>(
    state: &AdminAppState<'_, H>,
    mappings: I,
) -> Result<BTreeMap<String, String>, ContractError>
where
    I: Iterator<
        Item = &'a aether_data_contracts::repository::gemini_file_mappings::StoredGeminiFileMapping,
    >,
{
    let user_ids = mappings
        .filter_map(|mapping| mapping.user_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let users = state
        .data()
        .list_users_by_ids(&user_ids)
        .await
        .map_err(data_layer_error)?;
    Ok(users
        .into_iter()
        .map(|user| (user.id, user.username))
        .collect())
}

async fn admin_gemini_files_capable_keys<H: FeaturesHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<Vec<serde_json::Value>, ContractError> {
    let providers = state
        .data()
        .list_provider_catalog_providers(false)
        .await
        .map_err(data_layer_error)?;
    let provider_name_by_id = providers
        .iter()
        .map(|provider| (provider.id.as_str(), provider.name.as_str()))
        .collect::<BTreeMap<_, _>>();
    let keys = admin_gemini_files_all_keys(state).await?;
    Ok(keys
        .into_iter()
        .filter(admin_gemini_files_key_capable)
        .map(|key| {
            json!({
                "id": key.id,
                "name": key.name,
                "provider_name": provider_name_by_id.get(key.provider_id.as_str()).copied(),
            })
        })
        .collect())
}

async fn admin_gemini_files_all_keys<H: FeaturesHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<Vec<StoredProviderCatalogKey>, ContractError> {
    let providers = state
        .data()
        .list_provider_catalog_providers(false)
        .await
        .map_err(data_layer_error)?;
    let provider_ids = providers
        .into_iter()
        .map(|provider| provider.id)
        .collect::<Vec<_>>();
    state
        .data()
        .list_provider_catalog_keys_by_provider_ids(&provider_ids)
        .await
        .map_err(data_layer_error)
}

/// The admin list carries "now" as unix seconds while expiry is an instant, so
/// the comparison is made between `DateTime<Utc>` values instead of integers.
fn gemini_files_now_instant(now_unix_secs: u64) -> chrono::DateTime<chrono::Utc> {
    UnixSecs::new(now_unix_secs)
        .try_to_datetime()
        .unwrap_or(chrono::DateTime::<chrono::Utc>::MAX_UTC)
}

fn build_admin_gemini_file_mapping_payload(
    mapping: &aether_data_contracts::repository::gemini_file_mappings::StoredGeminiFileMapping,
    key_name: Option<&str>,
    username: Option<&str>,
    now_unix_secs: u64,
) -> serde_json::Value {
    json!({
        "id": mapping.id,
        "file_name": mapping.file_name,
        "key_id": mapping.key_id,
        "key_name": key_name,
        "user_id": mapping.user_id,
        "username": username,
        "display_name": mapping.display_name,
        "mime_type": mapping.mime_type,
        "created_at": rfc3339_utc(mapping.created_at),
        "expires_at": rfc3339_utc(mapping.expires_at),
        "is_expired": mapping.expires_at <= gemini_files_now_instant(now_unix_secs),
    })
}

pub(crate) async fn maybe_build_local_admin_gemini_files_read_response<H: FeaturesHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Option<Response<Body>>, ContractError> {
    let now_unix_secs = admin_gemini_files_now_unix_secs();

    match request_context
        .decision()
        .and_then(|decision| decision.route_kind.as_deref())
    {
        Some("list_mappings")
            if request_context.method() == http::Method::GET
                && is_admin_gemini_files_mappings_root(request_context.path()) =>
        {
            if !state.data().has_gemini_file_mapping_reader() {
                return Ok(Some(admin_gemini_files_error_response(
                    http::StatusCode::SERVICE_UNAVAILABLE,
                    ADMIN_GEMINI_FILES_DATA_UNAVAILABLE_DETAIL,
                )));
            }
            let page = match admin_gemini_files_page_query(request_context)? {
                Some(value) => value,
                None => return Ok(None),
            };
            let mappings = state
                .data()
                .list_gemini_file_mappings(
                    &aether_data_contracts::repository::gemini_file_mappings::GeminiFileMappingListQuery {
                        user_id: None,
                        include_expired: page.include_expired,
                        search: page.search.clone(),
                        offset: (page.page - 1).saturating_mul(page.page_size),
                        limit: page.page_size,
                        now_unix_secs,
                    },
                )
                .await
                .map_err(data_layer_error)?;
            let key_name_by_id = admin_gemini_files_key_name_map(state).await?;
            let username_by_id =
                admin_gemini_files_username_map(state, mappings.items.iter()).await?;
            let items = mappings
                .items
                .iter()
                .map(|mapping| {
                    build_admin_gemini_file_mapping_payload(
                        mapping,
                        key_name_by_id
                            .get(mapping.key_id.as_str())
                            .map(String::as_str),
                        username_by_id
                            .get(mapping.user_id.as_deref().unwrap_or(""))
                            .map(String::as_str),
                        now_unix_secs,
                    )
                })
                .collect::<Vec<_>>();
            Ok(Some(
                Json(json!({
                    "items": items,
                    "total": mappings.total,
                    "page": page.page,
                    "page_size": page.page_size,
                }))
                .into_response(),
            ))
        }
        Some("stats")
            if request_context.method() == http::Method::GET
                && is_admin_gemini_files_stats_root(request_context.path()) =>
        {
            if !state.data().has_gemini_file_mapping_reader() {
                return Ok(Some(admin_gemini_files_error_response(
                    http::StatusCode::SERVICE_UNAVAILABLE,
                    ADMIN_GEMINI_FILES_DATA_UNAVAILABLE_DETAIL,
                )));
            }
            let stats = state
                .data()
                .summarize_gemini_file_mappings(now_unix_secs)
                .await
                .map_err(data_layer_error)?;
            let capable_keys_count = admin_gemini_files_capable_keys(state).await?.len();
            let by_mime_type = stats
                .by_mime_type
                .into_iter()
                .map(|item| (item.mime_type, json!(item.count)))
                .collect::<serde_json::Map<_, _>>();
            Ok(Some(
                Json(json!({
                    "total_mappings": stats.total_mappings,
                    "active_mappings": stats.active_mappings,
                    "expired_mappings": stats.expired_mappings,
                    "by_mime_type": by_mime_type,
                    "capable_keys_count": capable_keys_count,
                }))
                .into_response(),
            ))
        }
        Some("delete_mapping")
            if request_context.method() == http::Method::DELETE
                && request_context
                    .path()
                    .starts_with(ADMIN_GEMINI_FILES_MAPPING_ITEM_PATH_PREFIX) =>
        {
            if !state.data().has_gemini_file_mapping_writer() {
                return Ok(Some(admin_gemini_files_error_response(
                    http::StatusCode::SERVICE_UNAVAILABLE,
                    ADMIN_GEMINI_FILES_DATA_UNAVAILABLE_DETAIL,
                )));
            }
            let Some(mapping_id) = admin_gemini_file_mapping_id_from_path(request_context.path())
            else {
                return Ok(Some(admin_gemini_files_error_response(
                    http::StatusCode::NOT_FOUND,
                    "Mapping not found",
                )));
            };
            let Some(mapping) = state
                .data()
                .delete_gemini_file_mapping_by_id(&mapping_id)
                .await
                .map_err(data_layer_error)?
            else {
                return Ok(Some(admin_gemini_files_error_response(
                    http::StatusCode::NOT_FOUND,
                    "Mapping not found",
                )));
            };
            Ok(Some(
                Json(json!({
                    "message": "Mapping deleted successfully",
                    "file_name": mapping.file_name,
                }))
                .into_response(),
            ))
        }
        Some("cleanup_mappings")
            if request_context.method() == http::Method::DELETE
                && is_admin_gemini_files_mappings_root(request_context.path()) =>
        {
            if !state.data().has_gemini_file_mapping_writer() {
                return Ok(Some(admin_gemini_files_error_response(
                    http::StatusCode::SERVICE_UNAVAILABLE,
                    ADMIN_GEMINI_FILES_DATA_UNAVAILABLE_DETAIL,
                )));
            }
            let deleted_count = state
                .data()
                .delete_expired_gemini_file_mappings(now_unix_secs)
                .await
                .map_err(data_layer_error)?;
            Ok(Some(
                Json(json!({
                    "message": format!("Cleaned up {deleted_count} expired mappings"),
                    "deleted_count": deleted_count,
                }))
                .into_response(),
            ))
        }
        Some("capable_keys")
            if request_context.method() == http::Method::GET
                && is_admin_gemini_files_capable_keys_root(request_context.path()) =>
        {
            let capable_keys = admin_gemini_files_capable_keys(state).await?;
            Ok(Some(Json(capable_keys).into_response()))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::{build_admin_gemini_file_mapping_payload, gemini_files_now_instant};
    use aether_data_contracts::repository::gemini_file_mappings::StoredGeminiFileMapping;
    use chrono::{DateTime, Utc};

    fn ts(secs: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(secs, 0).expect("test instant should be representable")
    }

    #[test]
    fn unrepresentable_unix_seconds_collapse_to_the_far_future() {
        assert_eq!(
            gemini_files_now_instant(u64::MAX),
            DateTime::<Utc>::MAX_UTC,
            "an unrepresentable instant must not make every mapping look expired"
        );
    }

    #[test]
    fn mapping_payload_marks_expiry_against_the_instant_not_the_second_count() {
        let mapping = StoredGeminiFileMapping {
            id: "map-1".to_string(),
            file_name: "files/abc".to_string(),
            key_id: "key-1".to_string(),
            user_id: None,
            display_name: Some("d".to_string()),
            mime_type: Some("text/plain".to_string()),
            source_hash: None,
            created_at: ts(10),
            expires_at: ts(20),
        };

        let expired = build_admin_gemini_file_mapping_payload(&mapping, Some("k"), None, 20);
        assert_eq!(expired["is_expired"], true);
        assert_eq!(expired["key_name"], "k");
        assert_eq!(expired["username"], serde_json::Value::Null);

        let live = build_admin_gemini_file_mapping_payload(&mapping, None, Some("alice"), 19);
        assert_eq!(live["is_expired"], false);
        assert_eq!(live["username"], "alice");
    }
}
