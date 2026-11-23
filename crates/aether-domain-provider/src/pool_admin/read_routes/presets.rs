use aether_domain_values::provider::pool as admin_provider_pool_pure;
use axum::{
    body::Body,
    response::{IntoResponse, Response},
    Json,
};

pub(super) fn build_admin_pool_scheduling_presets_response() -> Response<Body> {
    // The preset rules and the payload shape live in the policy crate; the
    // adapter facts (provider types, capabilities, default-enabled presets)
    // come from the builtin adapter registry here.
    Json(
        admin_provider_pool_pure::build_admin_pool_scheduling_presets_payload(
            &aether_provider_pool::provider_pool_scheduling_preset_providers(),
        ),
    )
    .into_response()
}
