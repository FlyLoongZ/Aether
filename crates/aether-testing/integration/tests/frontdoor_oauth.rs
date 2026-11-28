//! Identity OAuth front-door scenarios migrated out of the gateway crate.
//!
//! These drive the real router through HTTP and exercise the one-time OAuth
//! state store, browser binding and account-list cache headers.

use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::users::{
    StoredUserAuthRecord, StoredUserSessionRecord,
};
use aether_data_memory::oauth_providers::InMemoryOAuthProviderRepository;
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_gateway::{build_router_with_state, AppState};
use aether_gateway_data::GatewayDataState;
use aether_oauth::gateway::state_store::{
    identity_oauth_state_storage_key, load_identity_oauth_state, save_identity_oauth_state,
    IdentityOAuthStateMode, StoredIdentityOAuthState,
};
use aether_system_config::runtime_secret_payload_is_sealed;
use aether_testkit::SpawnedServer;
use axum::http::{header, StatusCode};
use serde_json::json;
use sha2::{Digest, Sha256};

mod frontdoor_support;

use frontdoor_support::{
    assert_no_upstream_hits, build_oauth_test_access_token, cookie_pair_from_set_cookie,
    ensure_test_jwt_secret, oauth_login_cookie_name, oauth_state_from_authorize_location,
    sample_identity_oauth_provider, start_unproxied_upstream,
};

async fn spawn_gateway(state: AppState) -> SpawnedServer {
    SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start")
}

async fn default_gateway() -> SpawnedServer {
    spawn_gateway(AppState::new().expect("gateway should build")).await
}

fn oauth_enabled_data_state<T>(provider_repository: std::sync::Arc<T>) -> GatewayDataState
where
    T: aether_data_contracts::repository::oauth_providers::OAuthProviderReadRepository
        + aether_data_contracts::repository::oauth_providers::OAuthProviderWriteRepository
        + 'static,
{
    GatewayDataState::with_oauth_provider_repository_for_tests(provider_repository)
        .with_system_config_values_for_tests(vec![(
            "module.oauth.enabled".to_string(),
            json!(true),
        )])
        .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY)
}

async fn oauth_state_stored(state: &AppState, state_nonce: &str) -> bool {
    state
        .runtime_state()
        .kv_get(&identity_oauth_state_storage_key(state_nonce))
        .await
        .expect("OAuth state lookup should succeed")
        .is_some()
}

fn session_with_refresh(
    user_id: &str,
    session_id: &str,
    device_id: &str,
    refresh_token: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> StoredUserSessionRecord {
    StoredUserSessionRecord::new(
        session_id.to_string(),
        user_id.to_string(),
        device_id.to_string(),
        None,
        StoredUserSessionRecord::hash_refresh_token(refresh_token),
        None,
        None,
        Some(now),
        Some(now + chrono::Duration::days(1)),
        None,
        None,
        Some("127.0.0.1".to_string()),
        Some("oauth-test".to_string()),
        Some(now),
        Some(now),
    )
    .expect("test session should build")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_serves_oauth_public_providers_locally_without_hitting_upstream() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = default_gateway().await;

    let response = reqwest::Client::new()
        .get(format!("{}/api/oauth/providers", gateway.base_url()))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["providers"].as_array().map(Vec::len), Some(0));
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_accepts_oauth_authorize_device_id_header_without_hitting_upstream() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = default_gateway().await;

    let response = reqwest::Client::new()
        .get(format!(
            "{}/api/oauth/linuxdo/authorize",
            gateway.base_url()
        ))
        .header("x-client-device-id", "device-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["detail"], "OAuth Provider 不存在或已禁用");
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_blocks_configured_oauth_provider_when_oauth_module_disabled() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let repository = std::sync::Arc::new(InMemoryOAuthProviderRepository::seed(vec![
        sample_identity_oauth_provider("linuxdo"),
    ]));
    let data_state =
        GatewayDataState::with_oauth_provider_repository_for_tests(repository)
            .with_system_config_values_for_tests(vec![(
                "module.oauth.enabled".to_string(),
                json!(false),
            )])
            .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY);
    let gateway = spawn_gateway(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(data_state),
    )
    .await;

    let providers_response = reqwest::Client::new()
        .get(format!("{}/api/oauth/providers", gateway.base_url()))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(providers_response.status(), StatusCode::OK);
    let providers_payload: serde_json::Value = providers_response
        .json()
        .await
        .expect("json body should parse");
    assert_eq!(
        providers_payload["providers"].as_array().map(Vec::len),
        Some(0)
    );

    let authorize_response = reqwest::Client::new()
        .get(format!(
            "{}/api/oauth/linuxdo/authorize",
            gateway.base_url()
        ))
        .header("x-client-device-id", "device-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(authorize_response.status(), StatusCode::NOT_FOUND);
    let authorize_payload: serde_json::Value = authorize_response
        .json()
        .await
        .expect("json body should parse");
    assert_eq!(authorize_payload["detail"], "OAuth Provider 不存在或已禁用");
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_serves_configured_oauth_provider_when_oauth_module_enabled() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let repository = std::sync::Arc::new(InMemoryOAuthProviderRepository::seed(vec![
        sample_identity_oauth_provider("linuxdo"),
    ]));
    let data_state = oauth_enabled_data_state(repository);
    let gateway = spawn_gateway(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(data_state),
    )
    .await;

    let providers_response = reqwest::Client::new()
        .get(format!("{}/api/oauth/providers", gateway.base_url()))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(providers_response.status(), StatusCode::OK);
    let providers_payload: serde_json::Value = providers_response
        .json()
        .await
        .expect("json body should parse");
    assert_eq!(
        providers_payload["providers"],
        serde_json::json!([{
            "provider_type": "linuxdo",
            "display_name": "Linux DO"
        }])
    );

    let authorize_client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("client should build");
    let authorize_response = authorize_client
        .get(format!(
            "{}/api/oauth/linuxdo/authorize",
            gateway.base_url()
        ))
        .header("x-client-device-id", "device-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(authorize_response.status(), StatusCode::FOUND);
    let location = authorize_response
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .expect("location should exist");
    assert!(location.starts_with("https://connect.linux.do/oauth2/authorize?"));
    assert!(location.contains("client_id=client-id"));
    assert!(location.contains("redirect_uri=https%3A%2F%2Fbackend.example.com%2Foauth%2Fcallback"));
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_rejects_oauth_callback_without_browser_binding_without_consuming_state() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let repository = std::sync::Arc::new(InMemoryOAuthProviderRepository::seed(vec![
        sample_identity_oauth_provider("linuxdo"),
    ]));
    let data_state = oauth_enabled_data_state(repository);
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(data_state);

    let binding_hash = hex::encode(Sha256::digest(b"correct-cookie"));
    let missing_cookie_state = StoredIdentityOAuthState::login(
        "linuxdo",
        "device-csrf-test",
        Some("pkce-verifier".to_string()),
        Some(binding_hash.clone()),
    );
    let wrong_cookie_state = StoredIdentityOAuthState::login(
        "linuxdo",
        "device-csrf-test",
        Some("pkce-verifier".to_string()),
        Some(binding_hash),
    );
    save_identity_oauth_state(&state, &missing_cookie_state)
        .await
        .expect("missing-cookie state should save");
    save_identity_oauth_state(&state, &wrong_cookie_state)
        .await
        .expect("wrong-cookie state should save");

    let gateway = spawn_gateway(state.clone()).await;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("client should build");

    for (state_nonce, cookie_header) in [
        (missing_cookie_state.nonce.as_str(), None),
        (
            wrong_cookie_state.nonce.as_str(),
            Some(format!(
                "{}=wrong-cookie",
                oauth_login_cookie_name(&wrong_cookie_state.nonce)
            )),
        ),
    ] {
        let mut request = client.get(format!(
            "{}/api/oauth/linuxdo/callback?code=provider-code&state={state_nonce}",
            gateway.base_url()
        ));
        if let Some(cookie_header) = cookie_header.as_deref() {
            request = request.header(header::COOKIE, cookie_header);
        }
        let response = request
            .send()
            .await
            .expect("callback request should succeed");
        assert_eq!(response.status(), StatusCode::FOUND);
        let location = response
            .headers()
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .expect("invalid callback should redirect");
        assert!(
            location.contains("invalid_state"),
            "unexpected location: {location}"
        );
        let expected_cookie_name = oauth_login_cookie_name(state_nonce);
        let clear_cookies = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect::<Vec<_>>();
        assert_eq!(clear_cookies.len(), 1);
        assert!(clear_cookies[0].starts_with(&format!("{expected_cookie_name}=;")));
        assert!(clear_cookies[0].contains("Max-Age=0"));
    }

    for state_nonce in [&missing_cookie_state.nonce, &wrong_cookie_state.nonce] {
        assert!(oauth_state_stored(&state, state_nonce).await);

        let cookie_header = format!("{}=correct-cookie", oauth_login_cookie_name(state_nonce));
        let response = client
            .get(format!(
                "{}/api/oauth/linuxdo/callback?error=access_denied&state={state_nonce}",
                gateway.base_url()
            ))
            .header(header::COOKIE, &cookie_header)
            .send()
            .await
            .expect("bound callback request should succeed");
        assert_eq!(response.status(), StatusCode::FOUND);
        let location = response
            .headers()
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .expect("denied callback should redirect");
        assert!(location.contains("authorization_denied"));
        assert!(!oauth_state_stored(&state, state_nonce).await);

        let replay = client
            .get(format!(
                "{}/api/oauth/linuxdo/callback?error=access_denied&state={state_nonce}",
                gateway.base_url()
            ))
            .header(header::COOKIE, cookie_header)
            .send()
            .await
            .expect("replayed callback request should succeed");
        let replay_location = replay
            .headers()
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .expect("replayed callback should redirect");
        assert!(replay_location.contains("invalid_state"));
    }
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_keeps_parallel_oauth_login_cookies_independent_and_clears_only_consumed_state() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let repository = std::sync::Arc::new(InMemoryOAuthProviderRepository::seed(vec![
        sample_identity_oauth_provider("linuxdo"),
    ]));
    let data_state = oauth_enabled_data_state(repository);
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(data_state);

    let gateway = spawn_gateway(state).await;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("client should build");
    let first_authorize = client
        .get(format!(
            "{}/api/oauth/linuxdo/authorize",
            gateway.base_url()
        ))
        .header("x-client-device-id", "parallel-device");
    let second_authorize = client
        .get(format!(
            "{}/api/oauth/linuxdo/authorize",
            gateway.base_url()
        ))
        .header("x-client-device-id", "parallel-device");
    let (first_response, second_response) =
        tokio::join!(first_authorize.send(), second_authorize.send());
    let first_response = first_response.expect("first authorize request should succeed");
    let second_response = second_response.expect("second authorize request should succeed");
    assert_eq!(first_response.status(), StatusCode::FOUND);
    assert_eq!(second_response.status(), StatusCode::FOUND);

    let first_location = first_response
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .expect("first authorize location should exist");
    let second_location = second_response
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .expect("second authorize location should exist");
    let first_state = oauth_state_from_authorize_location(first_location);
    let second_state = oauth_state_from_authorize_location(second_location);
    assert_ne!(first_state, second_state);

    let first_cookie_name = oauth_login_cookie_name(&first_state);
    let second_cookie_name = oauth_login_cookie_name(&second_state);
    assert_ne!(first_cookie_name, second_cookie_name);
    let first_cookie = first_response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .map(cookie_pair_from_set_cookie)
        .expect("first authorize response should set a login cookie");
    let second_cookie = second_response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .map(cookie_pair_from_set_cookie)
        .expect("second authorize response should set a login cookie");
    assert!(first_cookie.starts_with(&format!("{first_cookie_name}=")));
    assert!(second_cookie.starts_with(&format!("{second_cookie_name}=")));

    let combined_cookie_header = format!("{first_cookie}; {second_cookie}");
    let first_callback = client
        .get(format!(
            "{}/api/oauth/linuxdo/callback?error=access_denied&state={first_state}",
            gateway.base_url()
        ))
        .header(header::COOKIE, combined_cookie_header)
        .send()
        .await
        .expect("first callback request should succeed");
    assert_eq!(first_callback.status(), StatusCode::FOUND);
    let first_callback_location = first_callback
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .expect("first callback location should exist");
    assert!(first_callback_location.contains("authorization_denied"));
    let first_clears = first_callback
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>();
    assert_eq!(first_clears.len(), 1);
    assert!(first_clears[0].starts_with(&format!("{first_cookie_name}=;")));
    assert!(!first_clears[0].starts_with(&format!("{second_cookie_name}=;")));

    let second_callback = client
        .get(format!(
            "{}/api/oauth/linuxdo/callback?error=access_denied&state={second_state}",
            gateway.base_url()
        ))
        .header(header::COOKIE, second_cookie)
        .send()
        .await
        .expect("second callback request should succeed");
    assert_eq!(second_callback.status(), StatusCode::FOUND);
    let second_callback_location = second_callback
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .expect("second callback location should exist");
    assert!(second_callback_location.contains("authorization_denied"));
    let second_clears = second_callback
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>();
    assert_eq!(second_clears.len(), 1);
    assert!(second_clears[0].starts_with(&format!("{second_cookie_name}=;")));
    assert!(!second_clears[0].starts_with(&format!("{first_cookie_name}=;")));
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_requires_auth_for_oauth_user_bindable_providers_without_hitting_upstream() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = default_gateway().await;

    let response = reqwest::Client::new()
        .get(format!(
            "{}/api/user/oauth/bindable-providers",
            gateway.base_url()
        ))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["detail"], "缺少用户凭证");
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_oauth_account_lists_are_never_cacheable() {
    ensure_test_jwt_secret();
    let provider_repository = std::sync::Arc::new(InMemoryOAuthProviderRepository::seed(vec![
        sample_identity_oauth_provider("linuxdo"),
    ]));
    let now = chrono::Utc::now();
    let user = StoredUserAuthRecord::new(
        "oauth-list-user".to_string(),
        Some("oauth-list@example.com".to_string()),
        true,
        "oauth-list-user".to_string(),
        Some("unused-password-hash".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        Some(now),
        Some(now),
    )
    .expect("test user should build");
    let session_id = "oauth-list-session";
    let device_id = "oauth-list-device";
    let session = session_with_refresh(
        &user.id,
        session_id,
        device_id,
        "unused-refresh-token",
        now,
    );
    let user_repository = std::sync::Arc::new(
        InMemoryUserReadRepository::seed_auth_users([user.clone()])
            .with_user_sessions([session]),
    );
    let data_state = oauth_enabled_data_state(provider_repository)
        .with_user_reader(user_repository);
    let access_token =
        build_oauth_test_access_token(&user, session_id, now + chrono::Duration::hours(1));
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(data_state);
    let gateway = spawn_gateway(state).await;
    let client = reqwest::Client::new();

    for path in [
        "/api/user/oauth/bindable-providers",
        "/api/user/oauth/links",
    ] {
        let response = client
            .get(format!("{}{path}", gateway.base_url()))
            .header("authorization", format!("Bearer {access_token}"))
            .header("x-client-device-id", device_id)
            .send()
            .await
            .expect("OAuth account list request should succeed");
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("no-store"),
            "{path}"
        );
        assert_eq!(
            response
                .headers()
                .get(header::PRAGMA)
                .and_then(|value| value.to_str().ok()),
            Some("no-cache"),
            "{path}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_requires_auth_for_oauth_user_bind_token_without_hitting_upstream() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = default_gateway().await;

    let response = reqwest::Client::new()
        .post(format!(
            "{}/api/user/oauth/linuxdo/bind-token",
            gateway.base_url()
        ))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["detail"], "缺少用户凭证");
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_oauth_bind_token_returns_authorize_url_and_stores_bound_browser_state() {
    ensure_test_jwt_secret();
    let repository = std::sync::Arc::new(InMemoryOAuthProviderRepository::seed(vec![
        sample_identity_oauth_provider("linuxdo"),
    ]));
    let data_state = oauth_enabled_data_state(repository);
    let now = chrono::Utc::now();
    let user = StoredUserAuthRecord::new(
        "oauth-bind-user".to_string(),
        Some("oauth-bind@example.com".to_string()),
        true,
        "oauth-bind-user".to_string(),
        Some("unused-password-hash".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        Some(now),
        Some(now),
    )
    .expect("test user should build");
    let session_id = "oauth-bind-session";
    let device_id = "oauth-bind-device";
    let session = session_with_refresh(
        &user.id,
        session_id,
        device_id,
        "unused-refresh-token",
        now,
    );
    let user_repository = std::sync::Arc::new(
        InMemoryUserReadRepository::seed_auth_users([user.clone()])
            .with_user_sessions([session]),
    );
    let data_state = data_state.with_user_reader(user_repository);
    let access_token =
        build_oauth_test_access_token(&user, session_id, now + chrono::Duration::hours(1));
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(data_state);
    let gateway = spawn_gateway(state.clone()).await;

    let response = reqwest::Client::new()
        .post(format!(
            "{}/api/user/oauth/linuxdo/bind-token",
            gateway.base_url()
        ))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", device_id)
        .header("user-agent", "AetherOAuthBindTest/1.0")
        .send()
        .await
        .expect("bind-token request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .expect("bind-token response should set the browser binding cookie")
        .to_string();
    assert!(set_cookie.contains("Path=/"));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    let cookie_pair = cookie_pair_from_set_cookie(&set_cookie);
    let (cookie_name, browser_binding) = cookie_pair
        .split_once('=')
        .expect("browser binding cookie should contain a value");

    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert!(payload.get("bind_token").is_none());
    let authorize_url = payload["authorize_url"]
        .as_str()
        .expect("bind-token response should include authorize_url");
    let state_nonce = oauth_state_from_authorize_location(authorize_url);
    assert_eq!(cookie_name, oauth_login_cookie_name(&state_nonce));

    let raw_state = state
        .runtime_state()
        .kv_get(&identity_oauth_state_storage_key(&state_nonce))
        .await
        .expect("OAuth state lookup should succeed")
        .expect("OAuth bind state should be stored");
    assert!(runtime_secret_payload_is_sealed(&raw_state));
    assert!(!raw_state.contains("pkce_verifier"));
    let stored = load_identity_oauth_state(&state, &state_nonce)
        .await
        .expect("OAuth state lookup should succeed")
        .expect("OAuth state should decrypt");
    assert_eq!(stored.mode, IdentityOAuthStateMode::Bind);
    assert_eq!(stored.provider_type, "linuxdo");
    assert_eq!(stored.client_device_id, device_id);
    assert_eq!(stored.bind_user_id.as_deref(), Some(user.id.as_str()));
    assert_eq!(stored.bind_session_id.as_deref(), Some(session_id));
    let expected_binding_hash = hex::encode(Sha256::digest(browser_binding.as_bytes()));
    assert_eq!(
        stored.browser_binding_hash.as_deref(),
        Some(expected_binding_hash.as_str())
    );
}
