//! The one write the admin Gemini-files upload performs after a successful
//! upstream call.
//!
//! `apps/aether-gateway/src/orchestration/report_effects.rs` keeps its own copy for
//! the request path, so **if the write order changes, both copies must learn it**.
//! The cache key and the TTL are not duplicated: both come from
//! `aether-usage-runtime`.

use aether_contracts::ContractError;
use aether_data_contracts::repository::gemini_file_mappings::UpsertGeminiFileMappingRecord;
use aether_usage_runtime::{
    gemini_file_mapping_cache_key, normalize_gemini_file_name, GEMINI_FILE_MAPPING_TTL_SECONDS,
};
use tracing::warn;
use uuid::Uuid;

use crate::host::{data_layer_error, FeaturesHost};
use aether_admin_api::AdminAppState;

/// Record that `file_name` on `key_id` belongs to a Gemini file mapping, then cache the key
/// id under the file name for the request path. A row without the cache entry stays invisible
/// until a cold lookup, and an unnormalizable name or a fence loss against another owner is
/// not an error.
pub(crate) async fn store_local_gemini_file_mapping<H: FeaturesHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    file_name: &str,
    key_id: &str,
    user_id: Option<&str>,
    display_name: Option<&str>,
    mime_type: Option<&str>,
) -> Result<(), ContractError> {
    let Some(file_name) = normalize_gemini_file_name(file_name) else {
        return Ok(());
    };
    // The stored expiry is an instant, so the TTL is added with chrono instead of
    // by scaling a raw epoch count.
    let ttl = chrono::Duration::seconds(
        i64::try_from(GEMINI_FILE_MAPPING_TTL_SECONDS).unwrap_or(i64::MAX),
    );
    let expires_at = chrono::Utc::now() + ttl;

    let stored = state
        .data()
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
        .await
        .map_err(data_layer_error)?;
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
    state
        .runtime()
        .kv_set(
            gemini_file_mapping_cache_key(file_name.as_str()).as_str(),
            key_id,
            Some(std::time::Duration::from_secs(
                GEMINI_FILE_MAPPING_TTL_SECONDS,
            )),
        )
        .await
        .map_err(data_layer_error)?;
    Ok(())
}
