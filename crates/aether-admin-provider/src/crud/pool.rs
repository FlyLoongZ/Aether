//! `POST …/pool/clear-cooldown/{key}` and `POST …/pool/reset-cost/{key}`.
//!
//! Both routes resolve the key's display name first so the success message can
//! name it, then call the pool runtime. The runtime bodies moved in wave 2, so
//! the two mutations are plain calls into [`crate::pool::runtime::mutations`];
//! the name lookup is a cheap read that needs the provider record and its keys,
//! both of which are host reads anyway.

use crate::host::ProviderHost;
use crate::shared::paths::{
    admin_provider_clear_pool_cooldown_parts, admin_provider_reset_pool_cost_parts,
};
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

enum AdminProviderPoolKeyLookup {
    ProviderMissing,
    KeyMissing,
    KeyName(String),
}

fn build_admin_provider_not_found_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

/// Resolve a key id to its display name, distinguishing "no such provider" from
/// "no such key" so the two `404` bodies stay different.
async fn lookup_admin_provider_pool_key_name<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    key_id: &str,
) -> Result<AdminProviderPoolKeyLookup, ContractError> {
    let provider_id_owned = provider_id.to_string();
    let provider_exists = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id_owned))
        .await?
        .into_iter()
        .next()
        .is_some();
    if !provider_exists {
        return Ok(AdminProviderPoolKeyLookup::ProviderMissing);
    }

    let key = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider_id_owned))
        .await?
        .into_iter()
        .find(|key| key.id == key_id)
        .map(|key| key.name);

    Ok(match key {
        Some(name) => AdminProviderPoolKeyLookup::KeyName(name),
        None => AdminProviderPoolKeyLookup::KeyMissing,
    })
}

pub async fn maybe_build_local_admin_provider_pool_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    route_kind: Option<&str>,
) -> Result<Option<Response<Body>>, ContractError> {
    if route_kind == Some("clear_pool_cooldown") && request_context.method() == http::Method::POST {
        let Some((provider_id, key_id)) =
            admin_provider_clear_pool_cooldown_parts(request_context.path())
        else {
            return Ok(Some(build_admin_provider_not_found_response("Key 不存在")));
        };
        match lookup_admin_provider_pool_key_name(state, &provider_id, &key_id).await? {
            AdminProviderPoolKeyLookup::ProviderMissing => {
                return Ok(Some(build_admin_provider_not_found_response(format!(
                    "Provider {provider_id} 不存在"
                ))));
            }
            AdminProviderPoolKeyLookup::KeyMissing => {
                return Ok(Some(build_admin_provider_not_found_response(format!(
                    "Key {key_id} 不存在"
                ))));
            }
            AdminProviderPoolKeyLookup::KeyName(key_name) => {
                crate::pool::runtime::mutations::clear_admin_provider_pool_cooldown(
                    state,
                    &provider_id,
                    &key_id,
                )
                .await;
                return Ok(Some(
                    state.attach_admin_audit_response(
                        Json(json!({
                            "message": format!("已清除 Key {} 的冷却状态", key_name),
                        }))
                        .into_response(),
                        "admin_provider_pool_cooldown_cleared",
                        "clear_provider_pool_cooldown",
                        "provider_key",
                        &key_id,
                    ),
                ));
            }
        }
    }

    if route_kind == Some("reset_pool_cost") && request_context.method() == http::Method::POST {
        let Some((provider_id, key_id)) =
            admin_provider_reset_pool_cost_parts(request_context.path())
        else {
            return Ok(Some(build_admin_provider_not_found_response("Key 不存在")));
        };
        match lookup_admin_provider_pool_key_name(state, &provider_id, &key_id).await? {
            AdminProviderPoolKeyLookup::ProviderMissing => {
                return Ok(Some(build_admin_provider_not_found_response(format!(
                    "Provider {provider_id} 不存在"
                ))));
            }
            AdminProviderPoolKeyLookup::KeyMissing => {
                return Ok(Some(build_admin_provider_not_found_response(format!(
                    "Key {key_id} 不存在"
                ))));
            }
            AdminProviderPoolKeyLookup::KeyName(key_name) => {
                crate::pool::runtime::mutations::reset_admin_provider_pool_cost(
                    state,
                    &provider_id,
                    &key_id,
                )
                .await;
                return Ok(Some(
                    state.attach_admin_audit_response(
                        Json(json!({
                            "message": format!("已重置 Key {} 的成本窗口", key_name),
                        }))
                        .into_response(),
                        "admin_provider_pool_cost_reset",
                        "reset_provider_pool_cost",
                        "provider_key",
                        &key_id,
                    ),
                ));
            }
        }
    }

    Ok(None)
}
