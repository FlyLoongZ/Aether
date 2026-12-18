//! Public-support front-door scenarios migrated out of the gateway crate:
//! module status, auth refresh-cookie round trips and routing-group selection.

use std::sync::Arc;

use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::auth::AuthApiKeyWriteRepository;
use aether_data_contracts::repository::routing_profiles::{
    CreateRoutingGroupRecord, RoutingGroupWriteRepository, UpdateRoutingGroupRecord,
};
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::routing_profiles::InMemoryRoutingGroupRepository;
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_data_memory::wallet::InMemoryWalletRepository;
use aether_gateway::{build_router_with_state, AppState};
use aether_gateway_data::GatewayDataState;
use aether_gateway_fixtures::{build_test_auth_token, sample_auth_snapshot};
use aether_testkit::SpawnedServer;
use axum::http::{header, StatusCode};
use chrono::Utc;
use serde_json::json;

use aether_integration_tests::support::frontdoor_support::{
    assert_no_upstream_hits, ensure_test_jwt_secret, sample_auth_session, sample_auth_user,
    sample_auth_wallet, start_unproxied_upstream, ts,
};

async fn spawn_gateway(state: AppState) -> SpawnedServer {
    SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start")
}

fn refresh_cookie(response: &reqwest::Response, secure: bool) -> String {
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cookie.starts_with("aether_refresh_token="));
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("Path=/api/auth"));
    assert_eq!(
        cookie
            .split(';')
            .any(|attribute| attribute.trim() == "Secure"),
        secure
    );
    if !secure {
        assert!(!cookie.contains("SameSite=None"));
        assert!(cookie.contains("SameSite=Lax"));
    }
    assert_eq!(
        response.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    cookie.to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_auth_refresh_cookie_roundtrip_adapts_to_http_and_https() {
    ensure_test_jwt_secret();
    for (origin_scheme, forwarded_proto, secure) in [
        ("http", None, false),
        ("https", None, true),
        ("https", Some("https"), true),
        ("http", Some("https"), true),
    ] {
        let (_upstream, upstream_hits) = start_unproxied_upstream().await;
        let now = Utc::now();
        let user_repository = Arc::new(InMemoryUserReadRepository::seed_auth_users([
            sample_auth_user(now),
        ]));
        let wallet_repository = Arc::new(InMemoryWalletRepository::seed([sample_auth_wallet(
            "user-auth-1",
            now,
        )]));
        let data =
            GatewayDataState::with_user_and_wallet_for_tests(user_repository, wallet_repository);
        let state = AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(data);
        let gateway = spawn_gateway(state).await;
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            header::ORIGIN,
            gateway
                .base_url()
                .replacen("http:", &format!("{origin_scheme}:"), 1)
                .parse()
                .unwrap(),
        );
        headers.insert(
            "x-client-device-id",
            "cookie-roundtrip-device".parse().unwrap(),
        );
        if let Some(proto) = forwarded_proto {
            headers.insert("x-forwarded-proto", proto.parse().unwrap());
        }
        let client = reqwest::Client::builder()
            .default_headers(headers)
            .build()
            .unwrap();
        let login = client
            .post(format!("{}/api/auth/login", gateway.base_url()))
            .json(&json!({ "email": "alice@example.com", "password": "secret123", "auth_type": "local" }))
            .send()
            .await
            .unwrap();
        assert_eq!(login.status(), StatusCode::OK);
        let mut cookie = refresh_cookie(&login, secure);

        for _ in 0..3 {
            let refreshed = client
                .post(format!("{}/api/auth/refresh", gateway.base_url()))
                .header(header::COOKIE, cookie.split(';').next().unwrap())
                .send()
                .await
                .unwrap();
            assert_eq!(refreshed.status(), StatusCode::OK);
            let rotated = refresh_cookie(&refreshed, secure);
            assert_ne!(rotated, cookie);
            cookie = rotated;
            let payload: serde_json::Value = refreshed.json().await.unwrap();
            let current_user = client
                .get(format!("{}/api/users/me", gateway.base_url()))
                .bearer_auth(payload["access_token"].as_str().unwrap())
                .send()
                .await
                .unwrap();
            assert_eq!(current_user.status(), StatusCode::OK);
        }

        let logout = client
            .post(format!("{}/api/auth/logout", gateway.base_url()))
            .header(header::COOKIE, cookie.split(';').next().unwrap())
            .send()
            .await
            .unwrap();
        assert_eq!(logout.status(), StatusCode::OK);
        assert!(refresh_cookie(&logout, secure).contains("Max-Age=0"));

        let revoked = client
            .post(format!("{}/api/auth/refresh", gateway.base_url()))
            .header(header::COOKIE, cookie.split(';').next().unwrap())
            .send()
            .await
            .unwrap();
        assert_eq!(revoked.status(), StatusCode::UNAUTHORIZED);
        assert!(refresh_cookie(&revoked, secure).contains("Max-Age=0"));

        let missing = client
            .post(format!("{}/api/auth/refresh", gateway.base_url()))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
        assert!(refresh_cookie(&missing, secure).contains("Max-Age=0"));
        assert_no_upstream_hits(&upstream_hits);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn users_me_api_key_routing_selection_round_trips_and_cannot_bypass_visibility() {
    ensure_test_jwt_secret();
    let groups = Arc::new(InMemoryRoutingGroupRepository::default());
    for (id, enabled, visible) in [
        ("public", true, true),
        ("hidden", true, false),
        ("disabled", false, true),
    ] {
        groups
            .create_routing_group(CreateRoutingGroupRecord {
                id: id.into(),
                name: format!("{id} strategy"),
                description: None,
                enabled,
                is_system_default: false,
                sort_order: 0,
                config_json: json!({"user_visible": visible}),
                version: 1,
                created_at: ts(1),
                updated_at: ts(1),
            })
            .await
            .unwrap();
    }
    let now = Utc::now();
    let mut user = sample_auth_user(now);
    user.role = "user".into();
    let token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".into(), json!(user.id)),
            ("role".into(), json!(user.role)),
            (
                "created_at".into(),
                json!(user.created_at.map(|date| date.to_rfc3339())),
            ),
            ("session_id".into(), json!("session-api-key-routing")),
        ]),
        now + chrono::Duration::hours(1),
    );
    let users = Arc::new(
        InMemoryUserReadRepository::seed_auth_users(vec![user]).with_user_sessions([
            sample_auth_session(
                "user-auth-1",
                "session-api-key-routing",
                "device-api-key-routing",
                "refresh-api-key-routing",
                now,
            ),
        ]),
    );
    // The in-memory repository learns an API key's owner from a seeded snapshot
    // (production reads the users table). Seed a placeholder so the owner
    // registry is trusted, then delete it so the list assertions still see only
    // the key the scenario creates.
    let keys = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        None,
        sample_auth_snapshot("api-key-owner-seed", "user-auth-1"),
    )]));
    keys.delete_user_api_key("user-auth-1", "api-key-owner-seed")
        .await
        .expect("seeded API key owner should be removed");
    let data = GatewayDataState::with_auth_api_key_repository_for_tests(keys)
        .with_user_reader(users)
        .with_routing_group_repository_for_tests(groups.clone())
        .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY);
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(data);
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = spawn_gateway(state).await;
    let client = reqwest::Client::new();
    let endpoint = format!("{}/api/users/me/api-keys", gateway.base_url());
    let request = |method: reqwest::Method, path: &str| {
        client
            .request(method, path)
            .bearer_auth(&token)
            .header("x-client-device-id", "device-api-key-routing")
            .header("user-agent", "AetherTest/1.0")
    };
    let response = request(reqwest::Method::POST, &endpoint)
        .json(&json!({
            "name": "selected key", "routing_group_id": "public",
            "feature_settings": {"chat_pii_redaction": {"enabled": true}},
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let created: serde_json::Value = response.json().await.unwrap();
    assert_eq!(created["routing_group_id"], "public");
    assert_eq!(created["routing_group_name"], "public strategy");
    assert_eq!(created["feature_settings"]["routing_group_id"], "public");
    assert!(created["feature_settings"]
        .get("routing_group_name")
        .is_none());
    let detail_url = format!("{endpoint}/{}", created["id"].as_str().unwrap());

    let list: serde_json::Value = request(reqwest::Method::GET, &endpoint)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list[0]["routing_group_id"], "public");
    assert_eq!(list[0]["routing_group_name"], "public strategy");
    let detail: serde_json::Value = request(reqwest::Method::GET, &detail_url)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(detail["routing_group_id"], "public");
    assert_eq!(detail["routing_group_name"], "public strategy");

    let response = request(reqwest::Method::PUT, &detail_url)
        .json(&json!({
            "name": "renamed key", "feature_settings": {
                "chat_pii_redaction": {"enabled": false}, "routing_group_id": "hidden",
            },
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let edited: serde_json::Value = response.json().await.unwrap();
    assert_eq!(edited["name"], "renamed key");
    assert_eq!(edited["routing_group_id"], "public");
    assert_eq!(
        edited["feature_settings"]["chat_pii_redaction"]["enabled"],
        false
    );
    for id in ["hidden", "disabled", "missing"] {
        let rejected = request(reqwest::Method::PUT, &detail_url)
            .json(&json!({
                "name": "must not change", "routing_group_id": id,
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST, "id={id}");
    }
    let unchanged: serde_json::Value = request(reqwest::Method::GET, &detail_url)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(unchanged["name"], "renamed key");
    assert_eq!(unchanged["routing_group_id"], "public");

    groups
        .update_routing_group(
            "public",
            UpdateRoutingGroupRecord {
                name: Some("renamed strategy".into()),
                config_json: Some(json!({"user_visible": false})),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let response = request(reqwest::Method::PUT, &detail_url)
        .json(&json!({
            "name": "existing hidden choice", "routing_group_id": "public",
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let renamed: serde_json::Value = response.json().await.unwrap();
    assert_eq!(renamed["routing_group_id"], "public");
    assert_eq!(renamed["routing_group_name"], "renamed strategy");
    let response = request(reqwest::Method::PUT, &detail_url)
        .json(&json!({"routing_group_id": null}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let cleared: serde_json::Value = response.json().await.unwrap();
    assert_eq!(cleared["routing_group_id"], serde_json::Value::Null);
    assert_eq!(cleared["routing_group_name"], serde_json::Value::Null);
    assert!(cleared["feature_settings"]
        .get("routing_group_id")
        .is_none());
    assert_eq!(
        cleared["feature_settings"]["chat_pii_redaction"]["enabled"],
        false
    );

    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn users_me_routing_groups_requires_auth_and_exposes_only_public_enabled_summaries() {
    ensure_test_jwt_secret();
    let repository = Arc::new(InMemoryRoutingGroupRepository::default());
    for (id, config, enabled, is_default) in [
        (
            "discount",
            json!({ "user_visible": true, "billing_multiplier": 0.5,
            "disabled_providers": ["secret-provider"] }),
            true,
            false,
        ),
        ("regular", json!({ "user_visible": true }), true, false),
        (
            "free",
            json!({ "user_visible": true, "billing_multiplier": 0.0 }),
            true,
            false,
        ),
        (
            "private-default",
            json!({ "user_visible": false }),
            true,
            true,
        ),
        ("legacy-private", json!({}), true, false),
        ("disabled", json!({ "user_visible": true }), false, false),
    ] {
        repository
            .create_routing_group(CreateRoutingGroupRecord {
                id: id.into(),
                name: format!("{id}-name"),
                description: Some("private-description".into()),
                enabled,
                is_system_default: is_default,
                sort_order: 0,
                config_json: config,
                version: 1,
                created_at: ts(1),
                updated_at: ts(1),
            })
            .await
            .unwrap();
    }
    let now = Utc::now();
    let mut user = sample_auth_user(now);
    user.role = "user".into();
    let token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".into(), json!(user.id)),
            ("role".into(), json!(user.role)),
            (
                "created_at".into(),
                json!(user.created_at.map(|date| date.to_rfc3339())),
            ),
            ("session_id".into(), json!("session-routing-groups")),
        ]),
        now + chrono::Duration::hours(1),
    );
    let users = Arc::new(
        InMemoryUserReadRepository::seed_auth_users(vec![user]).with_user_sessions([
            sample_auth_session(
                "user-auth-1",
                "session-routing-groups",
                "device-routing-groups",
                "refresh-placeholder",
                now,
            ),
        ]),
    );
    let data = GatewayDataState::with_user_reader_for_tests(users)
        .with_routing_group_repository_for_tests(repository.clone());
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(data);
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = spawn_gateway(state).await;
    let client = reqwest::Client::new();
    let endpoint = format!("{}/api/users/me/routing-groups", gateway.base_url());
    let unauthorized = client.get(&endpoint).send().await.unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
    let request = || {
        client
            .get(&endpoint)
            .bearer_auth(&token)
            .header("x-client-device-id", "device-routing-groups")
            .header("user-agent", "AetherTest/1.0")
    };
    let response = request().send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.unwrap();
    assert_eq!(payload["total"], 3);
    let items = payload["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    for (id, multiplier) in [("discount", 0.5), ("regular", 1.0), ("free", 0.0)] {
        assert_eq!(
            items.iter().find(|item| item["id"] == id).unwrap(),
            &json!({
                "id": id, "name": format!("{id}-name"),
                "billing_multiplier": multiplier, "is_default": false,
            })
        );
    }
    assert!(!payload.to_string().contains("private"));
    assert!(!payload.to_string().contains("secret-provider"));
    repository
        .update_routing_group(
            "private-default",
            UpdateRoutingGroupRecord {
                config_json: Some(json!({ "user_visible": true })),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let payload: serde_json::Value = request().send().await.unwrap().json().await.unwrap();
    assert_eq!(payload["total"], 4);
    assert_eq!(
        payload["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == "private-default")
            .unwrap()["is_default"],
        true
    );
    assert_no_upstream_hits(&upstream_hits);
}
