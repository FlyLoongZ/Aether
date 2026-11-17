//! The one Gemini file-mapping write, shared by the request path and the admin upload.
//!
//! Both call sites used to spell the same normalise → upsert-if-owner-matches → cache
//! sequence: `aether-gateway-orchestration::report_effects` for the request path's
//! `gemini_files_*` reports, and `aether-admin-features::mapping` for the admin upload
//! response. The sequence is the data layer's own — a repository write plus a runtime-KV
//! write — so it lives here, over the two handles every host in this tree already hands
//! out (`data()` and `runtime()`), and neither copy can change the write order alone.
//!
//! The cache key and the TTL are not derived here: both come from
//! `aether-usage-runtime`, which also owns the name normalisation the row is keyed by.

use aether_data_contracts::repository::gemini_file_mappings::UpsertGeminiFileMappingRecord;
use aether_data_contracts::DataLayerError;
use aether_runtime_state::RuntimeState;
use aether_usage_runtime::{
    gemini_file_mapping_cache_key, normalize_gemini_file_name, GEMINI_FILE_MAPPING_TTL_SECONDS,
};
use tracing::warn;
use uuid::Uuid;

use crate::GatewayDataState;

/// Record that `file_name` on `key_id` belongs to a Gemini file mapping, then cache the key
/// id under the file name for the request path. A row without the cache entry stays invisible
/// until a cold lookup, and an unnormalizable name or a fence loss against another owner is
/// not an error.
pub async fn upsert_gemini_file_mapping_and_cache(
    data: &GatewayDataState,
    runtime: &RuntimeState,
    file_name: &str,
    key_id: &str,
    user_id: Option<&str>,
    display_name: Option<&str>,
    mime_type: Option<&str>,
) -> Result<(), DataLayerError> {
    let Some(file_name) = normalize_gemini_file_name(file_name) else {
        return Ok(());
    };
    // The stored expiry is an instant, so the TTL is added with chrono instead of
    // by scaling a raw epoch count.
    let ttl = chrono::Duration::seconds(
        i64::try_from(GEMINI_FILE_MAPPING_TTL_SECONDS).unwrap_or(i64::MAX),
    );
    let expires_at = chrono::Utc::now() + ttl;

    let stored = data
        .upsert_gemini_file_mapping_if_owner_matches(UpsertGeminiFileMappingRecord {
            id: Uuid::new_v4().to_string(),
            file_name: file_name.clone(),
            key_id: key_id.to_string(),
            user_id: user_id.map(ToOwned::to_owned),
            display_name: display_name.map(ToOwned::to_owned),
            mime_type: mime_type.map(ToOwned::to_owned),
            source_hash: None,
            expires_at,
        })
        .await?;
    if stored.is_none() {
        warn!(
            event_name = "gemini_file_mapping_atomic_owner_mismatch",
            log_type = "security",
            file_name = %file_name,
            requested_key_id = %key_id,
            requested_user_id = user_id.unwrap_or_default(),
            "gateway refused to reassign a Gemini file mapping during the atomic write"
        );
        return Ok(());
    }
    runtime
        .kv_set(
            gemini_file_mapping_cache_key(file_name.as_str()).as_str(),
            key_id,
            Some(std::time::Duration::from_secs(
                GEMINI_FILE_MAPPING_TTL_SECONDS,
            )),
        )
        .await?;
    Ok(())
}
