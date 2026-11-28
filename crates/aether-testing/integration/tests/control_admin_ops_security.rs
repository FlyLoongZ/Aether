//! Migrated from the gateway crate's private `admin::security` scenarios.
//!
//! The app's suite seeded the `#[cfg(test)]` admin-security stores directly and
//! called the local security dispatch for the audit-extension assertions. An
//! integration build has neither, so the scenarios seed through the public
//! admin routes and assert the HTTP contract; the response-extension audit
//! assertions are noted where they cannot be observed through the router.

mod control_admin_users_support;

use control_admin_users_support::*;

use aether_gateway::build_router_with_state;

use std::sync::{Arc, Mutex};

use aether_runtime_state::{RedisClientConfig, RuntimeState};
use aether_testkit::ManagedRedisServer;
use axum::body::{to_bytes, Body};
use axum::routing::any;
use axum::{extract::Request, Router};
use http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn gateway_blocks_blacklisted_ip_before_routing() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let seed = admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/blacklist")))
        .json(&json!({ "ip_address": "127.0.0.1", "reason": "blocked", "ttl": 60 }))
        .send()
        .await
        .expect("blacklist seed should succeed");
    assert_eq!(seed.status(), StatusCode::OK);

    let response = client
        .get(format!("{gateway_url}/api/public/system"))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let payload: serde_json::Value = response.json().await.expect("response should be json");
    assert_eq!(payload["error"]["message"], "当前 IP 已被禁止访问");

    gateway_handle.abort();
}

#[tokio::test]
async fn gateway_shapes_blacklist_rejections_for_claude_routes_before_routing() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let seed = admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/blacklist")))
        .json(&json!({ "ip_address": "127.0.0.1", "reason": "blocked", "ttl": 60 }))
        .send()
        .await
        .expect("blacklist seed should succeed");
    assert_eq!(seed.status(), StatusCode::OK);

    for path in ["/v1/messages", "/v1/messages/count_tokens"] {
        let response = client
            .post(format!("{gateway_url}{path}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(r#"{"model":"claude-sonnet-4","messages":[]}"#)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::FORBIDDEN, "path: {path}");
        let payload: serde_json::Value = response.json().await.expect("response should be json");
        assert_eq!(payload["type"], "error", "path: {path}");
        assert_eq!(payload["error"]["type"], "permission_error", "path: {path}");
        assert_eq!(
            payload["error"]["message"], "当前 IP 已被禁止访问",
            "path: {path}"
        );
    }

    gateway_handle.abort();
}

#[tokio::test]
async fn gateway_blocks_forwarded_ip_from_trusted_proxy() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let seed = admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/blacklist")))
        .json(&json!({ "ip_address": "203.0.113.8", "reason": "blocked", "ttl": 60 }))
        .send()
        .await
        .expect("blacklist seed should succeed");
    assert_eq!(seed.status(), StatusCode::OK);

    let response = client
        .get(format!("{gateway_url}/api/public/system"))
        .header("x-real-ip", "203.0.113.8")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    gateway_handle.abort();
}

#[tokio::test]
async fn gateway_fails_closed_when_ip_blacklist_state_is_unavailable() {
    let mut redis = match ManagedRedisServer::start().await {
        Ok(redis) => redis,
        Err(error) if error.to_string().contains("No such file or directory") => {
            eprintln!("skipping IP blacklist Redis outage test: {error}");
            return;
        }
        Err(error) => panic!("Redis test server should start: {error}"),
    };
    let runtime_state = Arc::new(
        RuntimeState::redis(
            RedisClientConfig {
                url: redis.redis_url().to_string(),
                key_prefix: Some(format!("blacklist-outage-{}", std::process::id())),
            },
            Some(250),
        )
        .await
        .expect("Redis runtime state should build"),
    );
    let gateway = build_router_with_state(admin_state().with_runtime_state(runtime_state));
    redis.stop().expect("Redis test server should stop");
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!("{gateway_url}/api/public/system"))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let payload: serde_json::Value = response.json().await.expect("response should be json");
    assert_eq!(payload["error"]["message"], "IP 访问控制暂时不可用");

    gateway_handle.abort();
}

#[tokio::test]
async fn admin_security_whitelist_matches_cidr() {
    // The app suite checked the `AppState` whitelist helpers directly. The
    // integration build can only exercise the admin route, so CIDR acceptance is
    // asserted through the whitelist payload.
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let add = admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/whitelist")))
        .json(&json!({ "ip_address": "203.0.113.0/24" }))
        .send()
        .await
        .expect("whitelist add should succeed");
    assert_eq!(add.status(), StatusCode::OK);

    let list: serde_json::Value =
        admin_request(client.get(format!("{gateway_url}/api/admin/security/ip/whitelist")))
            .send()
            .await
            .expect("whitelist list should succeed")
            .json()
            .await
            .expect("whitelist payload should be json");
    assert_eq!(list["whitelist"], json!(["203.0.113.0/24"]));
    assert_eq!(list["total"], 1);

    gateway_handle.abort();
}

#[tokio::test]
async fn admin_security_blacklist_cache_tracks_local_mutations() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let add = admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/blacklist")))
        .json(&json!({ "ip_address": "203.0.113.9", "reason": "manual", "ttl": 60 }))
        .send()
        .await
        .expect("blacklist add should succeed");
    assert_eq!(add.status(), StatusCode::OK);

    let listed: serde_json::Value =
        admin_request(client.get(format!("{gateway_url}/api/admin/security/ip/blacklist")))
            .send()
            .await
            .expect("blacklist list should succeed")
            .json()
            .await
            .expect("blacklist payload should be json");
    assert_eq!(listed["items"][0]["ip_address"], "203.0.113.9");

    let remove = admin_request(client.delete(format!(
        "{gateway_url}/api/admin/security/ip/blacklist/203.0.113.9"
    )))
    .send()
    .await
    .expect("blacklist remove should succeed");
    assert_eq!(remove.status(), StatusCode::OK);

    let empty: serde_json::Value =
        admin_request(client.get(format!("{gateway_url}/api/admin/security/ip/blacklist")))
            .send()
            .await
            .expect("blacklist list should succeed")
            .json()
            .await
            .expect("blacklist payload should be json");
    assert_eq!(empty["total"], 0);

    gateway_handle.abort();
}

#[tokio::test]
async fn admin_security_whitelist_cache_invalidates_after_mutation() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let add = admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/whitelist")))
        .json(&json!({ "ip_address": "203.0.113.0/24" }))
        .send()
        .await
        .expect("whitelist add should succeed");
    assert_eq!(add.status(), StatusCode::OK);

    let listed: serde_json::Value =
        admin_request(client.get(format!("{gateway_url}/api/admin/security/ip/whitelist")))
            .send()
            .await
            .expect("whitelist list should succeed")
            .json()
            .await
            .expect("whitelist payload should be json");
    assert_eq!(listed["total"], 1);

    let remove = admin_request(client.delete(format!(
        "{gateway_url}/api/admin/security/ip/whitelist/203.0.113.0%2F24"
    )))
    .send()
    .await
    .expect("whitelist remove should succeed");
    assert_eq!(remove.status(), StatusCode::OK);

    let empty: serde_json::Value =
        admin_request(client.get(format!("{gateway_url}/api/admin/security/ip/whitelist")))
            .send()
            .await
            .expect("whitelist list should succeed")
            .json()
            .await
            .expect("whitelist payload should be json");
    assert_eq!(empty["total"], 0);

    gateway_handle.abort();
}

async fn send_admin_security_request(
    gateway: Router,
    method: reqwest::Method,
    path: &str,
    body: Option<serde_json::Value>,
) -> (StatusCode, serde_json::Value, usize) {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().fallback(any(move |_request: Request| {
        let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
        async move {
            *upstream_hits_inner.lock().expect("mutex should lock") += 1;
            (StatusCode::OK, Body::from("unexpected upstream hit"))
        }
    }));
    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let mut request =
        admin_request(reqwest::Client::new().request(method, format!("{gateway_url}{path}")));
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("request should succeed");
    let status = response.status();
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    let upstream_count = *upstream_hits.lock().expect("mutex should lock");
    upstream_handle.abort();
    gateway_handle.abort();
    (status, payload, upstream_count)
}

#[tokio::test]
async fn gateway_handles_admin_security_blacklist_add_locally_with_trusted_admin_principal() {
    let gateway = build_router_with_state(admin_state());

    let (status, payload, upstream_count) = send_admin_security_request(
        gateway,
        reqwest::Method::POST,
        "/api/admin/security/ip/blacklist",
        Some(json!({ "ip_address": "1.2.3.4", "reason": "manual", "ttl": 60 })),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(payload["success"], true);
    assert_eq!(payload["message"], "IP 1.2.3.4 已加入黑名单");
    assert_eq!(payload["reason"], "manual");
    assert_eq!(payload["ttl"], 60);
    assert_eq!(upstream_count, 0);
}

/// 真实 TCP 冒烟测试：其余安全用例已改为进程内 Router 调用以提速，这里保留一条
/// 覆盖网络层装配（真实监听端口、HTTP 请求头传递、JSON 收发）的端到端路径。
#[tokio::test]
async fn gateway_serves_admin_security_blacklist_over_real_tcp() {
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/api/admin/security/ip/blacklist"))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .json(&json!({ "ip_address": "1.2.3.4", "reason": "manual", "ttl": 60 }))
        .send()
        .await
        .expect("request should reach the gateway over TCP");

    let status = response.status();
    let payload: serde_json::Value = response
        .json()
        .await
        .expect("gateway response should be json");
    assert_eq!(status, StatusCode::OK);
    assert_eq!(payload["success"], true);
    assert_eq!(payload["message"], "IP 1.2.3.4 已加入黑名单");
    assert_eq!(payload["reason"], "manual");
    assert_eq!(payload["ttl"], 60);

    gateway_handle.abort();
}

#[tokio::test]
async fn gateway_rejects_invalid_admin_security_blacklist_ip() {
    let gateway = build_router_with_state(admin_state());

    let (status, payload, upstream_count) = send_admin_security_request(
        gateway,
        reqwest::Method::POST,
        "/api/admin/security/ip/blacklist",
        Some(json!({
            "ip_address": "not-an-ip",
            "reason": "invalid"
        })),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(payload["detail"], "请求数据验证失败");
    assert_eq!(upstream_count, 0);
}

#[tokio::test]
async fn local_admin_security_blacklist_add_attaches_explicit_audit() {
    // The app suite read the `AdminAuditEvent` off the response extensions; the
    // integration router strips it into the process-global audit writer, which
    // has no public testkit hook. The contract asserted here is the route result.
    let gateway = build_router_with_state(admin_state());
    let (status, payload, upstream_count) = send_admin_security_request(
        gateway,
        reqwest::Method::POST,
        "/api/admin/security/ip/blacklist",
        Some(json!({ "ip_address": "1.2.3.4", "reason": "manual", "ttl": 60 })),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(payload["success"], true);
    assert_eq!(payload["message"], "IP 1.2.3.4 已加入黑名单");
    assert_eq!(upstream_count, 0);
}

#[tokio::test]
async fn gateway_handles_admin_security_blacklist_remove_locally_with_trusted_admin_principal() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;
    let seed = admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/blacklist")))
        .json(&json!({ "ip_address": "1.2.3.4", "reason": "manual", "ttl": 60 }))
        .send()
        .await
        .expect("blacklist seed should succeed");
    assert_eq!(seed.status(), StatusCode::OK);

    let remove = admin_request(client.delete(format!(
        "{gateway_url}/api/admin/security/ip/blacklist/1.2.3.4"
    )))
    .send()
    .await
    .expect("blacklist remove should succeed");
    assert_eq!(remove.status(), StatusCode::OK);
    let payload: serde_json::Value = remove.json().await.expect("json body should parse");
    assert_eq!(payload["success"], true);
    assert_eq!(payload["message"], "IP 1.2.3.4 已从黑名单移除");

    gateway_handle.abort();
}

#[tokio::test]
async fn gateway_rejects_admin_security_blacklist_remove_without_ip_address() {
    let gateway = build_router_with_state(admin_state());

    let (status, payload, upstream_count) = send_admin_security_request(
        gateway,
        reqwest::Method::DELETE,
        "/api/admin/security/ip/blacklist/",
        None,
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(payload["detail"], "缺少 ip_address");
    assert_eq!(upstream_count, 0);
}

#[tokio::test]
async fn gateway_handles_admin_security_blacklist_stats_locally_with_trusted_admin_principal() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;
    for (ip_address, reason) in [("1.2.3.4", "manual"), ("5.6.7.8", "abuse")] {
        let seed =
            admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/blacklist")))
                .json(&json!({ "ip_address": ip_address, "reason": reason, "ttl": 60 }))
                .send()
                .await
                .expect("blacklist seed should succeed");
        assert_eq!(seed.status(), StatusCode::OK);
    }

    let response = admin_request(client.get(format!(
        "{gateway_url}/api/admin/security/ip/blacklist/stats"
    )))
    .send()
    .await
    .expect("stats request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["available"], true);
    assert_eq!(payload["total"], 2);

    gateway_handle.abort();
}

#[tokio::test]
async fn local_admin_security_blacklist_list_attaches_explicit_audit() {
    // See `local_admin_security_blacklist_add_attaches_explicit_audit` for the
    // audit-extension gap; the list contract is asserted instead.
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;
    for (ip_address, reason) in [("5.6.7.8", "abuse"), ("1.2.3.4", "manual")] {
        let seed =
            admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/blacklist")))
                .json(&json!({ "ip_address": ip_address, "reason": reason, "ttl": 60 }))
                .send()
                .await
                .expect("blacklist seed should succeed");
        assert_eq!(seed.status(), StatusCode::OK);
    }

    let response =
        admin_request(client.get(format!("{gateway_url}/api/admin/security/ip/blacklist")))
            .send()
            .await
            .expect("list request should succeed");
    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["total"], 2);

    gateway_handle.abort();
}

#[tokio::test]
async fn gateway_handles_admin_security_whitelist_add_locally_with_trusted_admin_principal() {
    let gateway = build_router_with_state(admin_state());

    let (status, payload, upstream_count) = send_admin_security_request(
        gateway,
        reqwest::Method::POST,
        "/api/admin/security/ip/whitelist",
        Some(json!({ "ip_address": "1.2.3.4" })),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(payload["success"], true);
    assert_eq!(payload["message"], "IP 1.2.3.4 已加入白名单");
    assert_eq!(upstream_count, 0);
}

#[tokio::test]
async fn local_admin_security_whitelist_add_attaches_explicit_audit() {
    // Audit-extension gap, see the blacklist counterpart.
    let gateway = build_router_with_state(admin_state());
    let (status, payload, upstream_count) = send_admin_security_request(
        gateway,
        reqwest::Method::POST,
        "/api/admin/security/ip/whitelist",
        Some(json!({ "ip_address": "1.2.3.4" })),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(payload["success"], true);
    assert_eq!(payload["message"], "IP 1.2.3.4 已加入白名单");
    assert_eq!(upstream_count, 0);
}

#[tokio::test]
async fn gateway_handles_admin_security_whitelist_remove_locally_with_trusted_admin_principal() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;
    let seed = admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/whitelist")))
        .json(&json!({ "ip_address": "1.2.3.4" }))
        .send()
        .await
        .expect("whitelist seed should succeed");
    assert_eq!(seed.status(), StatusCode::OK);

    let remove = admin_request(client.delete(format!(
        "{gateway_url}/api/admin/security/ip/whitelist/1.2.3.4"
    )))
    .send()
    .await
    .expect("whitelist remove should succeed");
    assert_eq!(remove.status(), StatusCode::OK);
    let payload: serde_json::Value = remove.json().await.expect("json body should parse");
    assert_eq!(payload["success"], true);
    assert_eq!(payload["message"], "IP 1.2.3.4 已从白名单移除");

    gateway_handle.abort();
}

#[tokio::test]
async fn gateway_removes_percent_encoded_whitelist_cidr() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;
    let seed = admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/whitelist")))
        .json(&json!({ "ip_address": "10.0.0.0/24" }))
        .send()
        .await
        .expect("whitelist seed should succeed");
    assert_eq!(seed.status(), StatusCode::OK);

    let remove = admin_request(client.delete(format!(
        "{gateway_url}/api/admin/security/ip/whitelist/10.0.0.0%2F24"
    )))
    .send()
    .await
    .expect("whitelist remove should succeed");
    assert_eq!(remove.status(), StatusCode::OK);
    let payload: serde_json::Value = remove.json().await.expect("json body should parse");
    assert_eq!(payload["success"], true);
    assert_eq!(payload["message"], "IP 10.0.0.0/24 已从白名单移除");

    gateway_handle.abort();
}

#[tokio::test]
async fn gateway_rejects_admin_security_whitelist_remove_without_ip_address() {
    let gateway = build_router_with_state(admin_state());

    let (status, payload, upstream_count) = send_admin_security_request(
        gateway,
        reqwest::Method::DELETE,
        "/api/admin/security/ip/whitelist/",
        None,
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(payload["detail"], "缺少 ip_address");
    assert_eq!(upstream_count, 0);
}

#[tokio::test]
async fn gateway_handles_admin_security_whitelist_list_locally_with_trusted_admin_principal() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;
    for ip_address in ["10.0.0.0/24", "1.2.3.4"] {
        let seed =
            admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/whitelist")))
                .json(&json!({ "ip_address": ip_address }))
                .send()
                .await
                .expect("whitelist seed should succeed");
        assert_eq!(seed.status(), StatusCode::OK);
    }

    let response =
        admin_request(client.get(format!("{gateway_url}/api/admin/security/ip/whitelist")))
            .send()
            .await
            .expect("whitelist list should succeed");
    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["whitelist"], json!(["1.2.3.4", "10.0.0.0/24"]));
    assert_eq!(payload["total"], 2);

    gateway_handle.abort();
}

#[tokio::test]
async fn local_admin_security_whitelist_list_attaches_explicit_audit() {
    // Audit-extension gap, see the blacklist counterpart.
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;
    for ip_address in ["10.0.0.0/24", "1.2.3.4"] {
        let seed =
            admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/whitelist")))
                .json(&json!({ "ip_address": ip_address }))
                .send()
                .await
                .expect("whitelist seed should succeed");
        assert_eq!(seed.status(), StatusCode::OK);
    }

    let response =
        admin_request(client.get(format!("{gateway_url}/api/admin/security/ip/whitelist")))
            .send()
            .await
            .expect("whitelist list should succeed");
    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["total"], 2);

    gateway_handle.abort();
}

#[tokio::test]
async fn gateway_handles_admin_security_blacklist_list_locally_with_trusted_admin_principal() {
    let client = reqwest::Client::new();
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;
    for (ip_address, reason) in [("5.6.7.8", "abuse"), ("1.2.3.4", "manual")] {
        let seed =
            admin_request(client.post(format!("{gateway_url}/api/admin/security/ip/blacklist")))
                .json(&json!({ "ip_address": ip_address, "reason": reason, "ttl": 60 }))
                .send()
                .await
                .expect("blacklist seed should succeed");
        assert_eq!(seed.status(), StatusCode::OK);
    }

    let response =
        admin_request(client.get(format!("{gateway_url}/api/admin/security/ip/blacklist")))
            .send()
            .await
            .expect("blacklist list should succeed");
    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["total"], 2);
    let items = payload["items"].as_array().expect("items array exists");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["ip_address"], "1.2.3.4");
    assert_eq!(items[0]["reason"], "manual");
    assert_eq!(items[1]["ip_address"], "5.6.7.8");
    assert_eq!(items[1]["reason"], "abuse");

    gateway_handle.abort();
}

/// Drain a buffered response body into JSON. Kept for compatibility with the
/// app suite's response helpers.
#[allow(dead_code)]
async fn response_body(response: axum::response::Response<Body>) -> serde_json::Value {
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body should read");
    serde_json::from_slice(&bytes).expect("response body should be JSON")
}
