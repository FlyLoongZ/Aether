// The worker lives in `aether-gateway-maintenance-core`; the name stays a
// re-export so the scheduler's call site is unchanged.
pub(crate) use aether_gateway_maintenance_core::oauth_token_refresh::perform_oauth_token_refresh_once;
