//! The five `/api/admin/endpoints/keys/**` reads.
//!
//! * `keys/grouped-by-format` — the console's per-format key matrix, whose body is
//!   `handlers/public/system_modules_helpers/keys_grouped.rs` and therefore the one
//!   [`ProviderHost::build_admin_keys_grouped_by_format_payload`] capability here
//!   (the public catalogue renders the same matrix, and two copies would let the
//!   admin view and the public view disagree about which keys exist).
//! * `keys/{id}/reveal` and `keys/{id}/export` — both hand the decrypted document
//!   to [`crate::write::reveal`] and then tag the response `no-store` + audited.
//! * `providers/{id}/keys` and `.../keys?page=` — [`crate::write::keys`]'s payloads.
//!
//! # Why every one of these is a `404`, not a `403`
//!
//! An id that does not parse and an id that parses but is gone answer the same
//! sentence, because the console offers the same "refresh the list" affordance for
//! both. The two listings answer `404` naming the *provider* instead, which is
//! what the page renders in its empty state.
//!
//! [`ProviderHost::build_admin_keys_grouped_by_format_payload`]: crate::host::ProviderHost::build_admin_keys_grouped_by_format_payload

use crate::endpoint_keys::responses::{bad_request_response, not_found_response};
use crate::host::ProviderHost;
use crate::shared::paths::{admin_export_key_id, admin_provider_id_for_keys, admin_reveal_key_id};
use crate::write::keys::{
    build_admin_provider_keys_page_payload, build_admin_provider_keys_payload,
};
use crate::write::reveal::{build_admin_export_key_payload, build_admin_reveal_key_payload};
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::handler_values::query_param_value;
use aether_contracts::ContractError;
use aether_gateway_handler_support::admin_proxy::mark_sensitive_admin_response_no_store;
use axum::{
    body::{Body, Bytes},
    response::{IntoResponse, Response},
    Json,
};

fn parse_provider_keys_page_param(raw: Option<String>) -> Result<usize, String> {
    match raw {
        None => Ok(1),
        Some(value) => {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| "page must be an integer between 1 and 10000".to_string())?;
            if (1..=10_000).contains(&parsed) {
                Ok(parsed)
            } else {
                Err("page must be an integer between 1 and 10000".to_string())
            }
        }
    }
}

fn parse_provider_keys_page_size_param(raw: Option<String>) -> Result<usize, String> {
    match raw {
        None => Ok(20),
        Some(value) => {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| "page_size must be an integer between 1 and 1000".to_string())?;
            if (1..=1000).contains(&parsed) {
                Ok(parsed)
            } else {
                Err("page_size must be an integer between 1 and 1000".to_string())
            }
        }
    }
}

pub(super) async fn maybe_handle<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    _request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() == Some("endpoints_manage")
        && decision.route_kind.as_deref() == Some("keys_grouped_by_format")
        && request_context.path() == "/api/admin/endpoints/keys/grouped-by-format"
    {
        let Some(payload) = state.build_admin_keys_grouped_by_format_payload().await else {
            return Ok(None);
        };
        return Ok(Some(Json(payload).into_response()));
    }

    if decision.route_family.as_deref() == Some("endpoints_manage")
        && decision.route_kind.as_deref() == Some("reveal_key")
        && request_context
            .path()
            .starts_with("/api/admin/endpoints/keys/")
        && request_context.path().ends_with("/reveal")
    {
        let Some(key_id) = admin_reveal_key_id(request_context.path()) else {
            return Ok(Some(not_found_response("Key 不存在")));
        };
        let Some(key) = state
            .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
            .await?
            .into_iter()
            .next()
        else {
            return Ok(Some(not_found_response(format!("Key {key_id} 不存在"))));
        };
        return Ok(Some(match build_admin_reveal_key_payload(state, &key) {
            Ok(payload) => {
                mark_sensitive_admin_response_no_store(state.attach_admin_audit_response(
                    Json(payload).into_response(),
                    "admin_provider_key_revealed",
                    "reveal_provider_key",
                    "provider_key",
                    &key_id,
                ))
            }
            Err(detail) => bad_request_response(detail),
        }));
    }

    if decision.route_family.as_deref() == Some("endpoints_manage")
        && decision.route_kind.as_deref() == Some("export_key")
        && request_context
            .path()
            .starts_with("/api/admin/endpoints/keys/")
        && request_context.path().ends_with("/export")
    {
        let Some(key_id) = admin_export_key_id(request_context.path()) else {
            return Ok(Some(not_found_response("Key 不存在")));
        };
        let Some(key) = state
            .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
            .await?
            .into_iter()
            .next()
        else {
            return Ok(Some(not_found_response(format!("Key {key_id} 不存在"))));
        };
        return Ok(Some(
            match build_admin_export_key_payload(state, &key).await {
                Ok(payload) => {
                    mark_sensitive_admin_response_no_store(state.attach_admin_audit_response(
                        Json(payload).into_response(),
                        "admin_provider_key_exported",
                        "export_provider_key",
                        "provider_key_export",
                        &key_id,
                    ))
                }
                Err(detail) => bad_request_response(detail),
            },
        ));
    }

    if decision.route_family.as_deref() == Some("endpoints_manage")
        && decision.route_kind.as_deref() == Some("list_provider_keys")
        && request_context
            .path()
            .starts_with("/api/admin/endpoints/providers/")
        && request_context.path().ends_with("/keys")
    {
        let Some(provider_id) = admin_provider_id_for_keys(request_context.path()) else {
            return Ok(Some(not_found_response("Provider 不存在")));
        };
        let page_param = query_param_value(request_context.query_string(), "page");
        let page_size_param = query_param_value(request_context.query_string(), "page_size");
        if page_param.is_some() || page_size_param.is_some() {
            let page = match parse_provider_keys_page_param(page_param) {
                Ok(value) => value,
                Err(detail) => return Ok(Some(bad_request_response(detail))),
            };
            let page_size = match parse_provider_keys_page_size_param(page_size_param) {
                Ok(value) => value,
                Err(detail) => return Ok(Some(bad_request_response(detail))),
            };
            return Ok(Some(
                match build_admin_provider_keys_page_payload(state, &provider_id, page, page_size)
                    .await
                {
                    Some(payload) => Json(payload).into_response(),
                    None => not_found_response(format!("Provider {provider_id} 不存在")),
                },
            ));
        }
        let skip = query_param_value(request_context.query_string(), "skip")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let limit = query_param_value(request_context.query_string(), "limit")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(100);
        return Ok(Some(
            match build_admin_provider_keys_payload(state, &provider_id, skip, limit).await {
                Some(payload) => Json(payload).into_response(),
                None => not_found_response(format!("Provider {provider_id} 不存在")),
            },
        ));
    }

    Ok(None)
}
