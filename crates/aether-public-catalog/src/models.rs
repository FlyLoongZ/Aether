//! The `models` route family: `/v1/models`, `/v1/models/{id}` and the
//! Responses-family `models` listing, in OpenAI, Claude, Gemini and Codex
//! projection.
//!
//! `models_route` is the switch, `models_responses` the payload builders and
//! `models_shared` the authorization filters plus the `api_format` vocabulary.

use axum::{body::Body, response::Response};

use crate::{CatalogHost, GatewayPublicRequestContext};

#[path = "models/responses.rs"]
mod models_responses;
#[path = "models/route.rs"]
mod models_route;
#[path = "models/shared.rs"]
mod models_shared;

pub use self::models_responses::build_models_auth_error_response;
pub use self::models_route::ModelsRouteTimings;
// `pub`, not `#[cfg(test)]`: the app's own front-door test reads this through
// `handlers::public::support::filter_eligible_model_rows`, and it compiles this
// crate as an ordinary dependency, where `cfg(test)` is false.
pub use self::models_shared::filter_eligible_model_rows;
pub use self::models_shared::models_api_format;

pub async fn maybe_build_local_models_response<H>(
    state: &H,
    request_context: &GatewayPublicRequestContext,
) -> Option<Response<Body>>
where
    H: CatalogHost,
{
    models_route::maybe_build_local_models_route_response(state, request_context).await
}
