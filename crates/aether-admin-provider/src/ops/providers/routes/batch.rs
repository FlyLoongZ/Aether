//! `POST /api/admin/provider-ops/providers/batch-balance` — many providers at once.
//!
//! The console's dashboard calls this on load. It runs the same cache policy as
//! the single-provider read per provider, bounded by
//! `BATCH_BALANCE_CONCURRENCY` (`buffer_unordered`), and answers a map keyed by
//! provider id.
//!
//! When the body names no providers, the set is "every active provider with a
//! `config.provider_ops` object" — the same predicate the single route uses to
//! decide whether a provider is configured at all.

use std::collections::{HashMap, HashSet};

use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use futures_util::stream::{self, StreamExt};
use serde_json::json;

use super::super::actions::admin_provider_ops_local_action_response;
use super::super::balance_cache::{
    admin_provider_ops_batch_balance_concurrency, admin_provider_ops_pending_balance_response,
    read_admin_provider_ops_balance_cache, spawn_admin_provider_ops_balance_refresh,
    store_admin_provider_ops_balance_cache, AdminProviderOpsBalanceCacheLookup,
};
use super::super::config::admin_provider_ops_config_object;
use crate::host::ProviderHost;

pub(super) async fn handle_admin_provider_ops_batch_balance<H>(
    state: &AdminAppState<'_, H>,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError>
where
    H: ProviderHost + Sized + Clone + 'static,
{
    let requested_provider_ids = match request_body {
        Some(body) if !body.is_empty() => match parse_provider_ids(body) {
            Ok(provider_ids) => Some(provider_ids),
            Err(response) => return Ok(response),
        },
        _ => None,
    };

    let provider_ids = if let Some(provider_ids) = requested_provider_ids {
        provider_ids
    } else {
        state
            .list_provider_catalog_providers(true)
            .await?
            .into_iter()
            .filter(|provider| {
                provider
                    .config
                    .as_ref()
                    .and_then(serde_json::Value::as_object)
                    .is_some_and(|config| config.contains_key("provider_ops"))
            })
            .map(|provider| provider.id)
            .collect::<Vec<_>>()
    };

    if provider_ids.is_empty() {
        return Ok(Json(json!({})).into_response());
    }

    let providers = state
        .read_provider_catalog_providers_by_ids(&provider_ids)
        .await?;
    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(&provider_ids)
        .await?;
    let providers_by_id = providers
        .into_iter()
        .map(|provider| (provider.id.clone(), provider))
        .collect::<HashMap<_, _>>();
    let mut endpoints_by_provider = HashMap::<String, Vec<_>>::new();
    for endpoint in endpoints {
        endpoints_by_provider
            .entry(endpoint.provider_id.clone())
            .or_default()
            .push(endpoint);
    }

    let results = stream::iter(provider_ids.into_iter().map(|provider_id| {
        let provider = providers_by_id.get(&provider_id).cloned();
        let provider_endpoints = endpoints_by_provider
            .get(&provider_id)
            .cloned()
            .unwrap_or_default();
        async move {
            let result = if provider
                .as_ref()
                .is_some_and(|provider| admin_provider_ops_config_object(provider).is_some())
            {
                match read_admin_provider_ops_balance_cache(state, &provider_id).await {
                    AdminProviderOpsBalanceCacheLookup::Hit(cached) => {
                        spawn_admin_provider_ops_balance_refresh(state, &provider_id).await;
                        cached
                    }
                    AdminProviderOpsBalanceCacheLookup::Miss => {
                        if state.runtime().is_memory() {
                            let payload = admin_provider_ops_local_action_response(
                                state,
                                &provider_id,
                                provider.as_ref(),
                                &provider_endpoints,
                                "query_balance",
                                None,
                            )
                            .await;
                            store_admin_provider_ops_balance_cache(state, &provider_id, &payload)
                                .await;
                            payload
                        } else {
                            spawn_admin_provider_ops_balance_refresh(state, &provider_id).await;
                            admin_provider_ops_pending_balance_response(
                                "余额数据加载中，请稍后刷新",
                            )
                        }
                    }
                    AdminProviderOpsBalanceCacheLookup::Unavailable => {
                        let payload = admin_provider_ops_local_action_response(
                            state,
                            &provider_id,
                            provider.as_ref(),
                            &provider_endpoints,
                            "query_balance",
                            None,
                        )
                        .await;
                        store_admin_provider_ops_balance_cache(state, &provider_id, &payload).await;
                        payload
                    }
                }
            } else {
                admin_provider_ops_local_action_response(
                    state,
                    &provider_id,
                    provider.as_ref(),
                    &provider_endpoints,
                    "query_balance",
                    None,
                )
                .await
            };
            (provider_id, result)
        }
    }))
    .buffer_unordered(admin_provider_ops_batch_balance_concurrency())
    .collect::<Vec<_>>()
    .await;

    let payload = results.into_iter().collect::<serde_json::Map<_, _>>();

    Ok(Json(serde_json::Value::Object(payload)).into_response())
}

fn parse_provider_ids(body: &Bytes) -> Result<Vec<String>, Response<Body>> {
    let raw_value = serde_json::from_slice::<serde_json::Value>(body).map_err(|_| {
        (
            http::StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "请求体必须是 provider_id 数组" })),
        )
            .into_response()
    })?;

    let items = raw_value
        .as_array()
        .or_else(|| {
            raw_value
                .get("provider_ids")
                .and_then(serde_json::Value::as_array)
        })
        .ok_or_else(|| {
            (
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": "请求体必须是 provider_id 数组" })),
            )
                .into_response()
        })?;
    let mut seen = HashSet::with_capacity(items.len());
    let mut provider_ids = Vec::with_capacity(items.len());
    for item in items {
        let Some(provider_id) = item.as_str().map(str::trim) else {
            return Err((
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": "provider_ids 必须是非空字符串数组" })),
            )
                .into_response());
        };
        if provider_id.is_empty() {
            return Err((
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": "provider_ids 必须是非空字符串数组" })),
            )
                .into_response());
        }
        if seen.insert(provider_id) {
            provider_ids.push(provider_id.to_string());
        }
    }
    Ok(provider_ids)
}

#[cfg(test)]
mod tests {
    use super::parse_provider_ids;
    use axum::body::Bytes;

    #[test]
    fn provider_ops_batch_ids_are_deduplicated_without_reordering() {
        let body =
            Bytes::from_static(br#"{"provider_ids":["provider-1"," provider-1 ","provider-2"]}"#);
        assert_eq!(
            parse_provider_ids(&body).expect("valid ids"),
            vec!["provider-1".to_string(), "provider-2".to_string()]
        );
    }

    #[test]
    fn provider_ops_batch_ids_reject_non_string_entries() {
        let body = Bytes::from_static(r#"{"provider_ids":["provider-1",42]}"#.as_bytes());
        assert!(parse_provider_ids(&body).is_err());
    }
}
