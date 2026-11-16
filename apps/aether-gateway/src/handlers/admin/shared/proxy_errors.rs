//! The admin proxy error envelope now lives in `aether-gateway-handler-support`,
//! next to the other admin proxy response builders. Re-exported so the 17 app
//! call sites keep spelling `crate::handlers::admin::shared::build_proxy_error_response`.

pub(crate) use aether_gateway_handler_support::admin_proxy::build_proxy_error_response;
