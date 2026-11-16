//! Compatibility facade for frontdoor access logging.

// `should_downgrade_access_log` and `RequestLogEmitted` are used only by the
// response finalizer, which is now in `aether-gateway-handler-support` and names
// them from there.
pub(crate) use aether_gateway_frontdoor::{
    access_log_middleware, sanitize_access_log_path, GatewayRequestAcceptedAt,
};
