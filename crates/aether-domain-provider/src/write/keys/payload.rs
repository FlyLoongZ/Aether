//! The two key-list payloads (`.../keys` and `.../keys/page`).
//!
//! The key page is a capability and not a data-layer forward: `list_provider_catalog_key_page` pages
//! in the data layer, when neither a status filter nor a score sort is in play, and then opens
//! every credential envelope, because the payload renders the masked key and its auth semantics.
//! a plain data-layer read would hand back ciphertext.
//!
//! The whole payload is `Option` because `None` is "this process has no provider-catalog reader",
//! which the route renders as its `503 data unavailable` envelope. It is not an error: a read-only
//! deployment without the catalogue still serves every other route.

use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyListOrder, ProviderCatalogKeyListQuery,
};
use aether_gateway_handler_support::provider_key_auth::provider_key_effective_api_formats;
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

/// One page of a provider's keys, rendered, plus the unpaged total.
async fn build_admin_provider_key_items_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    skip: usize,
    limit: usize,
) -> Option<(Vec<Value>, usize)> {
    if !state.has_provider_catalog_reader() {
        return None;
    }
    let provider = state
        .read_provider_catalog_providers_by_ids(&[provider_id.to_string()])
        .await
        .ok()
        .and_then(|mut providers| providers.drain(..).next())?;
    let key_page = state
        .list_provider_catalog_key_page(&ProviderCatalogKeyListQuery {
            provider_id: provider.id.clone(),
            search: None,
            is_active: None,
            offset: skip,
            limit,
            order: ProviderCatalogKeyListOrder::CreatedAt,
        })
        .await
        .ok()?;
    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
        .await
        .ok()
        .unwrap_or_default();
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let keys = key_page.items;

    let items = keys
        .into_iter()
        .map(|key| {
            let api_formats =
                provider_key_effective_api_formats(&key, &provider.provider_type, &endpoints);
            // A leaf function that takes the ring: the key projection is not
            // host state, and forwarding it would be a second implementation of
            // "what does an operator see for this key".
            aether_gateway_handler_support::catalog::build_admin_provider_key_response(
                state.provider_ops_secret_key_ring(),
                crate::query::models::safe_model_fetch_error,
                &key,
                &provider.provider_type,
                &api_formats,
                now_unix_secs,
            )
        })
        .collect();
    Some((items, key_page.total))
}

/// `.../keys` — a bare array, for the callers that only want the rows.
pub async fn build_admin_provider_keys_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    skip: usize,
    limit: usize,
) -> Option<Value> {
    let (items, _) =
        build_admin_provider_key_items_payload(state, provider_id, skip, limit).await?;
    Some(Value::Array(items))
}

/// `.../keys/page` — the paged envelope the console's table reads.
pub async fn build_admin_provider_keys_page_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    page: usize,
    page_size: usize,
) -> Option<Value> {
    let skip = page.saturating_sub(1).saturating_mul(page_size);
    let (items, total) =
        build_admin_provider_key_items_payload(state, provider_id, skip, page_size).await?;
    Some(json!({
        "total": total,
        "page": page,
        "page_size": page_size,
        "keys": items,
    }))
}
