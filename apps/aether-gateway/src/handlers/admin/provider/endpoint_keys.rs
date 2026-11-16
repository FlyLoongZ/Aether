//! `/api/admin/endpoints/keys/**` — a shim over
//! `aether_admin_provider::endpoint_keys`.
//!
//! Wave 5 moved the thirteen route bodies (the five reads, the seven mutations and
//! the quota refresh), their path parsing, their `4xx` envelopes and their one pure
//! test into the crate. What is left here is the spelling
//! `handlers/admin/endpoint/routes.rs` uses:
//!
//! ```ignore
//! endpoint_keys::maybe_build_local_admin_endpoints_keys_response(&request.state(), …).await?
//! ```
//!
//! `request.state()` is `AdminAppState<'_, AppState>`, so the crate's `H` parameter is
//! inferred from it; the `?` converts `ContractError` through the app's `From` impl,
//! which keeps a `Client { status }` the app produced from coming back as a `500`.
//!
//! # Why the whole directory went and not just the bodies
//!
//! Nothing in `endpoint_keys/` reads `AppState` except through `state.<capability>()`,
//! and the four capabilities that were missing were added to
//! `ProviderHost` in the same change. The three things that stayed behind are all
//! `ProviderHost` methods now, because their bodies are in trees this wave may not
//! edit: `set_provider_catalog_key_learned_rpm_limit` and the model fetch
//! (`request/provider/`, `model_fetch/`), plus the field-by-field task-map write.

use crate::admin_api::AdminAppState;
use crate::admin_api::AdminRequestContext;
use crate::GatewayError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

pub(crate) async fn maybe_build_local_admin_endpoints_keys_response(
    state: &AdminAppState<'_>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, GatewayError> {
    aether_admin_provider::endpoint_keys::maybe_build_local_admin_endpoints_keys_response(
        state,
        request_context,
        request_body,
    )
    .await
    .map_err(GatewayError::from)
}
