//! The one write the admin Gemini-files upload performs after a successful
//! upstream call.
//!
//! The sequence itself — normalise → upsert-if-owner-matches → cache, the owner-mismatch
//! warning included — is `aether_gateway_data::gemini_file_mapping`, which the request
//! path's `report_effects::store_local_gemini_file_mapping` also calls. Both crates hand
//! it the same two handles (`data()` and `runtime()`); what stays here is the host
//! abstraction this family speaks, so the wrapper is only the generic bound plus this
//! crate's error type.

use aether_contracts::ContractError;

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
    aether_gateway_data::gemini_file_mapping::upsert_gemini_file_mapping_and_cache(
        state.data(),
        state.runtime(),
        file_name,
        key_id,
        user_id,
        display_name,
        mime_type,
    )
    .await
    .map_err(data_layer_error)
}
