//! The family tests that have to stay in the app.
//!
//! They assert on [`crate::audit::AdminAuditEvent`], the app's own type, which
//! never leaves the binary — so they cannot live in `aether-domain-users`. They
//! drive that crate's real permission-denial builders rather than
//! reimplementations, which is what the crate's `testkit` feature exists for.
//!
//! The three pure-function tests that used to sit beside them (API-format
//! normalization, the API-key patch deserializer) went into the crate with the
//! code they cover.

use aether_admin_api::AdminRequestContext;
use axum::http::{HeaderMap, Method, StatusCode, Uri};

use crate::admin_api::AdminAppState;
use crate::control::{GatewayControlDecision, GatewayPublicRequestContext};
use crate::{AppState, GatewayError};

fn wallet_denial_request_context() -> GatewayPublicRequestContext {
    let uri: Uri = "/api/admin/users/batch-action"
        .parse()
        .expect("uri should parse");
    let method = Method::POST;
    let headers = HeaderMap::new();
    let decision = GatewayControlDecision::synthetic(
        uri.path(),
        Some("admin_proxy".to_string()),
        Some("users_manage".to_string()),
        Some("batch_user_action".to_string()),
        Some("admin:users".to_string()),
    );
    GatewayPublicRequestContext::from_request_parts(
        "trace-wallet-permission-denied",
        &method,
        &uri,
        &headers,
        Some(decision),
    )
}

#[test]
fn wallet_permission_denial_uses_wallet_audit_category() {
    let state = AppState::new().expect("gateway state should build");
    let admin_state: AdminAppState<'_> = AdminAppState::new(&state);
    let context = wallet_denial_request_context();
    let request_context = AdminRequestContext::new(&context);

    let response = aether_domain_users::build_admin_users_wallet_permission_denied_response(
        &admin_state,
        &request_context,
    );
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let event = response
        .extensions()
        .get::<crate::audit::AdminAuditEvent>()
        .expect("wallet denial should attach an audit event");

    assert_eq!(
        event.event_name,
        "admin_user_wallet_balance_permission_denied"
    );
    assert_eq!(event.action, "permission_denied");
    assert_eq!(event.target_type, "admin_user_wallet_balance");
}

#[test]
fn account_permission_denial_uses_account_audit_category() {
    let state = AppState::new().expect("gateway state should build");
    let admin_state: AdminAppState<'_> = AdminAppState::new(&state);
    let context = wallet_denial_request_context();
    let request_context = AdminRequestContext::new(&context);

    let response = aether_domain_users::build_admin_users_permission_denied_response(
        &admin_state,
        &request_context,
    );
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let event = response
        .extensions()
        .get::<crate::audit::AdminAuditEvent>()
        .expect("account denial should attach an audit event");

    assert_eq!(event.event_name, "admin_user_account_permission_denied");
    assert_eq!(event.action, "permission_denied");
    assert_eq!(event.target_type, "admin_user_account");
}

/// A `Client { status }` the app produced must survive the crate boundary with
/// its status. The host `impl` narrows with `into_contract_error` for exactly
/// this reason: flattening it to `Internal` would turn a `409` into a `500`.
#[test]
fn contract_conversion_preserves_client_status() {
    let error = GatewayError::Client {
        status: StatusCode::CONFLICT,
        message: "conflict".to_string(),
    };
    let converted = error.into_contract_error();
    assert_eq!(converted.status(), 409);
}
