//! Which response fields may reveal gateway-internal routing metadata.
//!
//! Two rules, both about a client-facing response: never on an auth failure,
//! and never the route taxonomy in a permission-denied body. The header
//! stripping rule keeps the public `x-trace-id` and removes every `x-aether-*`
//! diagnostic. The requesting identity is read off the control-plane decision, so
//! this module takes `aether_gateway_control` and no handler or state type.

use aether_gateway_control::GatewayControlDecision;
use axum::http::{HeaderMap, StatusCode};

/// Returns whether gateway-internal metadata may be exposed on a client-facing
/// response: auth failures never, other responses only for a resolved local user
/// or admin principal. Permission-denied bodies are stricter and carry no
/// `route_family` / `route_kind`, since a scoped token maps routes by probing.
pub fn should_expose_internal_metadata(
    control_decision: Option<&GatewayControlDecision>,
    status: StatusCode,
) -> bool {
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return false;
    }

    control_decision.is_some_and(|decision| {
        decision.auth_context.is_some() || decision.admin_principal.is_some()
    })
}

/// Removes every `x-aether-*` response header while leaving the public
/// `x-trace-id` header untouched.
pub fn strip_internal_metadata_headers(headers: &mut HeaderMap) {
    let names = headers
        .keys()
        .filter(|name| name.as_str().starts_with("x-aether-"))
        .cloned()
        .collect::<Vec<_>>();
    for name in names {
        headers.remove(&name);
    }
}

#[cfg(test)]
mod tests {
    use super::{should_expose_internal_metadata, strip_internal_metadata_headers};
    use axum::http::{HeaderMap, HeaderValue, StatusCode};

    use aether_contracts::headers::TRACE_ID_HEADER;

    #[test]
    fn auth_failures_never_expose_internal_metadata() {
        assert!(!should_expose_internal_metadata(
            None,
            StatusCode::UNAUTHORIZED
        ));
        assert!(!should_expose_internal_metadata(
            None,
            StatusCode::FORBIDDEN
        ));
    }

    #[test]
    fn unauthenticated_non_auth_failures_do_not_expose_internal_metadata() {
        assert!(!should_expose_internal_metadata(
            None,
            StatusCode::NOT_FOUND
        ));
        assert!(!should_expose_internal_metadata(
            None,
            StatusCode::NOT_IMPLEMENTED
        ));
    }

    #[test]
    fn strip_removes_aether_headers_but_keeps_trace_id() {
        let mut headers = HeaderMap::new();
        headers.insert(TRACE_ID_HEADER, HeaderValue::from_static("trace-1"));
        headers.insert(
            "x-aether-control-route-class",
            HeaderValue::from_static("public_support"),
        );
        headers.insert(
            "x-aether-execution-path",
            HeaderValue::from_static("public_proxy_passthrough"),
        );
        headers.insert(
            "x-aether-body-field",
            HeaderValue::from_static("request_body"),
        );

        strip_internal_metadata_headers(&mut headers);

        assert_eq!(
            headers.get(TRACE_ID_HEADER),
            Some(&HeaderValue::from_static("trace-1"))
        );
        assert!(headers.get("x-aether-control-route-class").is_none());
        assert!(headers.get("x-aether-execution-path").is_none());
        assert!(headers.get("x-aether-body-field").is_none());
    }
}
