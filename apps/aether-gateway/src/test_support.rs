//! loopback 监听器：绑定重试的实现在 `aether-test-support`。
//!
//! 端口偶发绑定失败是并发测试套件共有的问题，重试预算只在那一处维护。

pub(crate) use aether_test_support::bind_loopback_listener;

// The integration crate owns the end-to-end scenarios now; the app's remaining
// `#[cfg(test)]` unit tests still need the shared fixture surface that used to
// live in `src/tests/{mod,support}.rs`. It stays here, behind `cfg(test)`, so a
// release build (and the testkit feature) does not carry it.
pub(crate) use aether_gateway_fixtures::*;

use std::sync::Mutex;

use axum::Router;

/// Credential-only gateway state for fixtures that just seal or open a
/// provider secret. Avoids repeating the five-line AppState::new() chain in
/// every module that needs a key.
pub(crate) fn development_credential_fixture_state() -> crate::AppState {
    crate::AppState::new()
        .expect("credential fixture state should build")
        .with_data_state_for_tests(
            aether_gateway_data::GatewayDataState::disabled()
                .with_encryption_key_for_tests(aether_crypto::DEVELOPMENT_ENCRYPTION_KEY),
        )
}

pub(crate) fn credential_fixture_state() -> crate::AppState {
    crate::AppState::new()
        .expect("credential fixture state should build")
        .with_data_state_for_tests(
            aether_gateway_data::GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
        )
}

fn mock_router_registry() -> &'static Mutex<std::collections::HashMap<String, Router>> {
    static REGISTRY: std::sync::OnceLock<Mutex<std::collections::HashMap<String, Router>>> =
        std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

pub(crate) fn register_mock_router(base_url: &str, router: Router) {
    mock_router_registry()
        .lock()
        .expect("mock router registry should lock")
        .insert(base_url.to_string(), router);
}

pub(crate) async fn wait_mock_router(base_url: &str) -> Option<Router> {
    for _ in 0..1000 {
        if let Some(router) = mock_router(base_url) {
            return Some(router);
        }
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    mock_router(base_url)
}

fn mock_router(base_url: &str) -> Option<Router> {
    mock_router_registry()
        .lock()
        .expect("mock router registry should lock")
        .get(base_url)
        .cloned()
}

pub(crate) async fn start_server(app: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = bind_loopback_listener()
        .await
        .expect("listener should bind");
    let addr = listener.local_addr().expect("local addr should resolve");
    let url = format!("http://{addr}");
    register_mock_router(&url, app.clone());
    let handle = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .expect("server should run");
    });
    (url, handle)
}
