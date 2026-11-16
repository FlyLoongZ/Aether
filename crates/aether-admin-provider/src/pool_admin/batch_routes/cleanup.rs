//! `POST /api/admin/pool/{provider_id}/keys/cleanup-banned`.
//!
//! Two capability probes and one host call. The deletion loop itself — CAS on
//! Codex credentials, cooldown/cost reset, ref cleanup — is the app's
//! `cleanup_known_banned_provider_catalog_keys` body in
//! `handlers/admin/request/provider/tasks.rs`, so this route asks for the
//! rendered response.

use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;
use axum::{body::Body, http, response::Response};

use super::{
    build_admin_pool_error_response, ADMIN_POOL_PROVIDER_CATALOG_READER_UNAVAILABLE_DETAIL,
    ADMIN_POOL_PROVIDER_CATALOG_WRITER_UNAVAILABLE_DETAIL,
};
use crate::host::ProviderHost;

pub(super) async fn build_admin_pool_cleanup_banned_keys_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: String,
) -> Result<Response<Body>, ContractError> {
    if !state.data().has_provider_catalog_reader() {
        return Ok(build_admin_pool_error_response(
            http::StatusCode::SERVICE_UNAVAILABLE,
            ADMIN_POOL_PROVIDER_CATALOG_READER_UNAVAILABLE_DETAIL,
        ));
    }
    if !state.data().has_provider_catalog_writer() {
        return Ok(build_admin_pool_error_response(
            http::StatusCode::SERVICE_UNAVAILABLE,
            ADMIN_POOL_PROVIDER_CATALOG_WRITER_UNAVAILABLE_DETAIL,
        ));
    }

    state
        .build_admin_pool_cleanup_banned_keys_response(&provider_id)
        .await
}
