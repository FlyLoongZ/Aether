//! The two pool maintenance mutations an admin route can trigger.
//!
//! Both are single-key runtime deletions; neither reads the catalog, so both
//! take the borrowed host for `runtime()` and nothing else. `clear` also drops
//! the key from the provider's cooldown index set — leaving it there would keep
//! the provider's "N keys cooling" counter high until the index TTL expired.

use super::keys::{pool_cooldown_index_key, pool_cooldown_key, pool_cost_key};
use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;

/// Drop one key's pool cooldown and its index entry.
pub async fn clear_admin_provider_pool_cooldown<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    key_id: &str,
) {
    let _ = state
        .runtime()
        .kv_delete(&pool_cooldown_key(provider_id, key_id))
        .await;
    let _ = state
        .runtime()
        .set_remove(&pool_cooldown_index_key(provider_id), key_id)
        .await;
}

/// Reset one key's pool cost window.
pub async fn reset_admin_provider_pool_cost<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    key_id: &str,
) {
    let _ = state
        .runtime()
        .score_remove_by_score(&pool_cost_key(provider_id, key_id), f64::INFINITY)
        .await;
}
