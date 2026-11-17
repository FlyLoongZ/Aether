//! Seed the pool-score rows for the keys a route just wrote.
//!
//! The crate's one copy of this loop: the endpoint-key create and update routes call it, and so
//! does `request::tasks`'s batch update. It loops over `state.data()`, checks the two pool-score
//! ports, skips keys that already have a row and upserts the rest, so it is a crate function, not a
//! host method. The endpoint list is not a parameter, and failures are [`ContractError`] rather
//! than the app's `GatewayError`.
//!
//! A key with no score row cannot be scheduled until the next maintenance pass, so a
//! freshly created or re-credentialed key would sit idle for up to a full interval.
//! Every call site logs a failure at debug level and still answers, because the key
//! exists and works and the rebuild worker will catch up.

use crate::host::ProviderHost;
use crate::oauth_quota::build_provider_key_pool_score_upsert;
use crate::shared::support::AdminProviderPoolConfig;
use aether_admin_api::AdminAppState;
use aether_admin_observability::host::data_layer_error;
use aether_contracts::ContractError;
use aether_data_contracts::repository::pool_scores::GetPoolMemberScoresByIdsQuery;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use std::collections::BTreeSet;

/// Upsert the score rows `keys` are missing, up to `max_upserts` of them.
///
/// Returns how many rows were written. The route passes the provider's own `score_fallback_scan_limit`,
/// clamped to `1..=50_000`.
pub(crate) async fn ensure_key_pool_scores_for_keys<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    pool_config: &AdminProviderPoolConfig,
    keys: &[StoredProviderCatalogKey],
    now_unix_secs: u64,
    max_upserts: usize,
) -> Result<usize, ContractError> {
    if max_upserts == 0
        || keys.is_empty()
        || !state.data().has_pool_score_reader()
        || !state.data().has_pool_score_writer()
    {
        return Ok(0);
    }

    let keys = keys
        .iter()
        .filter(|key| key.is_active && key.provider_id == provider.id)
        .collect::<Vec<_>>();
    if keys.is_empty() {
        return Ok(0);
    }

    let build_items = keys
        .into_iter()
        .take(max_upserts)
        .map(|key| {
            let draft = build_provider_key_pool_score_upsert(
                key,
                provider.provider_type.as_str(),
                None,
                now_unix_secs,
                pool_config.score_rules,
            );
            (key, draft.id)
        })
        .collect::<Vec<_>>();
    if build_items.is_empty() {
        return Ok(0);
    }

    let existing_score_ids = state
        .data()
        .get_pool_member_scores_by_ids(&GetPoolMemberScoresByIdsQuery {
            ids: build_items
                .iter()
                .map(|(_, score_id)| score_id.clone())
                .collect(),
        })
        .await
        .unwrap_or_else(|err| {
            tracing::debug!(
                provider_id = %provider.id,
                error = ?err,
                "gateway endpoint keys: failed to read existing pool scores by id"
            );
            Vec::new()
        })
        .into_iter()
        .map(|score| score.id)
        .collect::<BTreeSet<_>>();

    let mut upserted = 0usize;
    for (key, score_id) in &build_items {
        if existing_score_ids.contains(score_id) {
            continue;
        }
        let upsert = build_provider_key_pool_score_upsert(
            key,
            provider.provider_type.as_str(),
            None,
            now_unix_secs,
            pool_config.score_rules,
        );
        if state
            .data()
            .upsert_pool_member_score(upsert)
            .await
            .map_err(data_layer_error)?
            .is_some()
        {
            upserted = upserted.saturating_add(1);
        }
    }

    Ok(upserted)
}
