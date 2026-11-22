//! `/api/admin/gemini-files/**` — the file-mapping ledger and its upload.
//!
//! The reads (`list_mappings`, `stats`, `delete_mapping`, `cleanup_mappings`,
//! `capable_keys`) live in `read_routes`; the multipart upload that walks a set of
//! keys is `upload`.
//!
//! The catalogue is read through the plain `state.data_list_provider_catalog_*` forwards, not the
//! app's `read_provider_catalog_*` accessors: those open each row's credential envelope, and this
//! family only reads plain
//! columns (`id`, `name`, `provider_id`, `is_active`, `capabilities`, `api_format`). The
//! transport snapshot, which needs the credential, goes through
//! [`FeaturesHost::read_provider_transport_snapshot`](crate::FeaturesHost::read_provider_transport_snapshot).

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use axum::body::{Body, Bytes};
use axum::http::{self, Response};
use axum::response::IntoResponse;
use axum::Json;
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::host::FeaturesHost;

const ADMIN_GEMINI_FILES_DATA_UNAVAILABLE_DETAIL: &str = "Admin Gemini files data unavailable";
const ADMIN_GEMINI_FILES_DEFAULT_PAGE: usize = 1;
const ADMIN_GEMINI_FILES_DEFAULT_PAGE_SIZE: usize = 20;
const ADMIN_GEMINI_FILES_MAX_PAGE_SIZE: usize = 100;

mod read_routes;
mod upload;

pub async fn maybe_build_local_admin_gemini_files_response<H: FeaturesHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("gemini_files_manage") {
        return Ok(None);
    }

    if let Some(response) =
        read_routes::maybe_build_local_admin_gemini_files_read_response(state, request_context)
            .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = upload::maybe_build_local_admin_gemini_files_upload_response(
        state,
        request_context,
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}

fn admin_gemini_files_key_capable(key: &StoredProviderCatalogKey) -> bool {
    key.is_active
        && key
            .capabilities
            .as_ref()
            .and_then(|value| value.get("gemini_files"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
}

fn admin_gemini_files_error_response(
    status: http::StatusCode,
    detail: impl Into<String>,
) -> Response<Body> {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

fn admin_gemini_files_now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::admin_gemini_files_key_capable;
    use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
    use serde_json::json;

    fn key(
        id: &str,
        capabilities: Option<serde_json::Value>,
        is_active: bool,
    ) -> StoredProviderCatalogKey {
        StoredProviderCatalogKey::new(
            id.to_string(),
            "provider-1".to_string(),
            "key".to_string(),
            "api_key".to_string(),
            capabilities,
            is_active,
        )
        .expect("key should build")
    }

    #[test]
    fn only_active_keys_that_declare_gemini_files_are_capable() {
        assert!(admin_gemini_files_key_capable(&key(
            "k1",
            Some(json!({ "gemini_files": true })),
            true
        )));
        assert!(!admin_gemini_files_key_capable(&key(
            "k2",
            Some(json!({ "gemini_files": true })),
            false
        )));
        assert!(!admin_gemini_files_key_capable(&key(
            "k3",
            Some(json!({ "gemini_files": false })),
            true
        )));
        assert!(!admin_gemini_files_key_capable(&key(
            "k4",
            Some(json!({ "gemini_files": "true" })),
            true
        )));
        assert!(!admin_gemini_files_key_capable(&key("k5", None, true)));
    }
}
