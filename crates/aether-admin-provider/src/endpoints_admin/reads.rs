//! The two endpoint payloads: one provider's list, and one endpoint's detail.
//!
//! Both return `Option<Value>` and never a `Result`: `None` is either "no
//! provider-catalog reader" or "this provider or endpoint is gone", and the caller
//! turns it into the `503` envelope or the `404` naming the id.
//!
//! The list sorts newest-created first, then by id; the detail reads one row and does
//! not sort. Both project each endpoint with the key counts for its own api format,
//! which keeps the console's per-row key column right for a provider that serves
//! several formats.

use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_admin_values::provider::endpoints::{
    build_admin_provider_endpoint_response, endpoint_key_counts_by_format,
    normalize_endpoint_api_format,
};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) async fn build_admin_provider_endpoints_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    skip: usize,
    limit: usize,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() {
        return None;
    }

    let provider = state
        .read_provider_catalog_providers_by_ids(&[provider_id.to_string()])
        .await
        .ok()
        .and_then(|mut providers| providers.drain(..).next())?;
    let mut endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
        .await
        .ok()
        .unwrap_or_default();
    endpoints.sort_by(|left, right| {
        right
            .created_at
            .unwrap_or(chrono::DateTime::<chrono::Utc>::UNIX_EPOCH)
            .cmp(
                &left
                    .created_at
                    .unwrap_or(chrono::DateTime::<chrono::Utc>::UNIX_EPOCH),
            )
            .then_with(|| left.id.cmp(&right.id))
    });
    let keys = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
        .await
        .ok()
        .unwrap_or_default();
    let (total_keys_by_format, active_keys_by_format) =
        endpoint_key_counts_by_format(&provider.provider_type, &endpoints, &keys);
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);

    Some(serde_json::Value::Array(
        endpoints
            .into_iter()
            .skip(skip)
            .take(limit)
            .map(|endpoint| {
                let endpoint_api_format = normalize_endpoint_api_format(&endpoint.api_format);
                build_admin_provider_endpoint_response(
                    &endpoint,
                    &provider.name,
                    total_keys_by_format
                        .get(endpoint_api_format.as_str())
                        .copied()
                        .unwrap_or(0),
                    active_keys_by_format
                        .get(endpoint_api_format.as_str())
                        .copied()
                        .unwrap_or(0),
                    now_unix_secs,
                )
            })
            .collect(),
    ))
}

pub(crate) async fn build_admin_endpoint_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    endpoint_id: &str,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() {
        return None;
    }

    let endpoint = state
        .read_provider_catalog_endpoints_by_ids(&[endpoint_id.to_string()])
        .await
        .ok()
        .and_then(|mut endpoints| endpoints.drain(..).next())?;
    let provider = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&endpoint.provider_id))
        .await
        .ok()
        .and_then(|mut providers| providers.drain(..).next())?;
    let keys = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&endpoint.provider_id))
        .await
        .ok()
        .unwrap_or_default();
    let (total_keys_by_format, active_keys_by_format) = endpoint_key_counts_by_format(
        &provider.provider_type,
        std::slice::from_ref(&endpoint),
        &keys,
    );
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let endpoint_api_format = normalize_endpoint_api_format(&endpoint.api_format);

    Some(build_admin_provider_endpoint_response(
        &endpoint,
        &provider.name,
        total_keys_by_format
            .get(endpoint_api_format.as_str())
            .copied()
            .unwrap_or(0),
        active_keys_by_format
            .get(endpoint_api_format.as_str())
            .copied()
            .unwrap_or(0),
        now_unix_secs,
    ))
}
