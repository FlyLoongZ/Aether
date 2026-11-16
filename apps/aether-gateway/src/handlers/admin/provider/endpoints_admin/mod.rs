//! `/api/admin/endpoints/**` — a shim over `aether_admin_provider::endpoints_admin`.
//!
//! Wave 5 moved the seven route bodies, their three path parsers, their `503`
//! envelope and the two request bodies into the crate. Two things stay here:
//!
//! * the dispatcher below, because `handlers/admin/endpoint/routes.rs` names it;
//! * [`payloads`], because `handlers/admin/request/provider/builders.rs` and
//!   `handlers/admin/request/system/import.rs` — both untouched by this wave — spell
//!   `provider::endpoints_admin::payloads::{AdminProviderEndpointCreateRequest,
//!   AdminProviderEndpointUpdatePatch}`. The two types now live in the crate and are
//!   re-exported, which is what keeps those call sites compiling; the module can go
//!   when they name the crate themselves.
//!
//! # Which capability the endpoints needed that the keys did not
//!
//! Three: `read_provider_catalog_endpoints_by_ids` (opens the envelope),
//! `update_provider_catalog_key` (the key repair a delete performs: seal, write, drop
//! the caches, prune the score row) and `delete_provider_catalog_endpoint` /
//! `delete_provider_catalog_provider`. The two record builders stayed *temporary*
//! `ProviderHost` methods — their bodies are `request/provider/builders.rs`, the tree
//! wave 6 moves.

pub(crate) mod payloads;

use crate::admin_api::AdminAppState;
use crate::admin_api::AdminRequestContext;
use crate::GatewayError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

pub(crate) async fn maybe_build_local_admin_endpoints_routes_response(
    state: &AdminAppState<'_>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, GatewayError> {
    aether_admin_provider::endpoints_admin::maybe_build_local_admin_endpoints_routes_response(
        state,
        request_context,
        request_body,
    )
    .await
    .map_err(GatewayError::from)
}
