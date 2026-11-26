pub(super) use std::convert::Infallible;
pub(super) use std::sync::{Arc, Mutex};

pub(super) use axum::body::{to_bytes, Body, Bytes};
pub(super) use axum::response::Response;
pub(super) use axum::routing::any;
pub(super) use axum::{extract::Request, Json, Router};
pub(super) use http::header::HeaderValue;
pub(super) use http::StatusCode;
pub(super) use serde_json::json;
use sha2::{Digest, Sha256};

/// Stack size for tests that build the full gateway/router tree on the stack.
///
/// These tests still need a deep stack; the constant only removes the 30+
/// per-module copies that had to be kept in sync by hand.
pub(crate) const LARGE_TEST_STACK_BYTES: usize = 16 * 1024 * 1024;

pub(crate) use support::{
    issue_access_token_for_user, seal_auth_api_key, seal_catalog_api_key, seal_catalog_auth_config,
    seal_payment_gateway_secret, seal_provider_ops_config, test_admin_access_token,
    test_admin_alt_access_token, test_admin_session_record, test_admin_user_record, FixtureKeyRing,
    DEV_ENCRYPTION_KEY, TEST_ADMIN_ALT_DEVICE_ID, TEST_ADMIN_ALT_SESSION_ID, TEST_ADMIN_DEVICE_ID,
    TEST_ADMIN_SESSION_ID, TEST_ADMIN_USER_ID,
};

/// Wrap an async impl future in a deep-stack thread and a plain #[test].
macro_rules! large_stack_async_test {
    ($test_name:ident, $impl_name:ident) => {
        #[test]
        fn $test_name() {
            crate::tests::run_async_test_on_large_stack(
                stringify!($test_name),
                crate::tests::LARGE_TEST_STACK_BYTES,
                || $impl_name(),
            );
        }
    };
}

mod ai_execute;
mod audit;
mod concurrency;
mod control;
mod data;
mod files;
mod frontdoor;
pub(crate) mod operational_auth;
pub(crate) mod support;
mod usage;

pub(super) use super::constants::*;
pub(super) use super::fallback_metrics::{GatewayFallbackMetricKind, GatewayFallbackReason};
pub(super) use super::router::{attach_static_frontend, build_router, build_router_with_state};
pub(super) use super::state::{AppState, FrontdoorCorsConfig};
pub(super) use aether_usage_runtime::UsageRuntimeConfig;

pub(crate) fn hash_api_key(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

fn mock_router_registry()
-> &'static Mutex<std::collections::HashMap<String, Router>> {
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

pub(crate) fn mock_router(base_url: &str) -> Option<Router> {
    mock_router_registry()
        .lock()
        .expect("mock router registry should lock")
        .get(base_url)
        .cloned()
}

pub(super) async fn start_server(app: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = crate::test_support::bind_loopback_listener()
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

/// 在独立的大栈线程中运行需要深调用栈的异步测试。
///
/// 这些测试仍保留 16 MiB 栈空间；这里只统一线程和 runtime 的启动逻辑，
/// 避免每个测试分区各自复制一份 helper，降低维护时误改测试执行语义的风险。
pub(crate) fn run_async_test_on_large_stack<F, Fut>(
    test_name: &'static str,
    stack_size: usize,
    make_future: F,
) where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + 'static,
{
    run_async_test_on_large_stack_with_result(test_name, stack_size, make_future);
}

/// 与上面的 helper 相同，但允许深栈测试返回结果，供公共请求 helper 使用。
pub(crate) fn run_async_test_on_large_stack_with_result<F, Fut, R>(
    test_name: &'static str,
    stack_size: usize,
    make_future: F,
) -> R
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = R> + 'static,
    R: Send + 'static,
{
    let handle = std::thread::Builder::new()
        .name(test_name.to_string())
        .stack_size(stack_size)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("test runtime should build");
            runtime.block_on(make_future())
        })
        .expect("large-stack test thread should spawn");

    match handle.join() {
        Ok(result) => result,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

pub(super) const OPERATIONAL_ADMIN_DEVICE_ID: &str = "device-operational-admin";

pub(super) async fn start_authenticated_operational_server(
    state: AppState,
) -> (String, tokio::task::JoinHandle<()>, String) {
    let access_token =
        control::issue_shared_test_admin_access_token(&state, OPERATIONAL_ADMIN_DEVICE_ID).await;
    let (url, handle) = start_server(build_router_with_state(state)).await;
    (url, handle, access_token)
}

pub(super) fn authenticated_operational_client(access_token: &str) -> reqwest::Client {
    authenticated_operational_client_with_builder(reqwest::Client::builder(), access_token)
}

pub(super) fn authenticated_operational_client_with_builder(
    builder: reqwest::ClientBuilder,
    access_token: &str,
) -> reqwest::Client {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::AUTHORIZATION,
        format!("Bearer {access_token}")
            .parse()
            .expect("operational authorization header should build"),
    );
    headers.insert(
        "x-client-device-id",
        OPERATIONAL_ADMIN_DEVICE_ID
            .parse()
            .expect("operational device header should build"),
    );
    builder
        .default_headers(headers)
        .build()
        .expect("operational client should build")
}

pub(super) async fn send_request(app: Router, mut request: Request) -> Response {
    use tower::ServiceExt;

    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            40000,
        ))));
    app.oneshot(request)
        .await
        .expect("router request should complete")
}

pub(super) fn build_router_with_mock_execution_runtime(
    execution_runtime_override_base_url: impl Into<String>,
) -> Router {
    let state = build_state_with_mock_execution_runtime(execution_runtime_override_base_url);
    build_router_with_state(state)
}

pub(super) fn build_state_with_mock_execution_runtime(
    execution_runtime_override_base_url: impl Into<String>,
) -> AppState {
    AppState::new()
        .expect("gateway should build")
        .with_mock_execution_runtime(execution_runtime_override_base_url)
}

pub(super) async fn wait_until(timeout_ms: u64, mut predicate: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        if predicate() {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met within {}ms",
            timeout_ms
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

pub(crate) fn strip_sse_keepalive_comments(body: &str) -> String {
    body.replace(": aether-keepalive\n\n", "")
}

pub(crate) async fn next_non_keepalive_chunk(response: &mut reqwest::Response) -> Bytes {
    loop {
        let chunk = response
            .chunk()
            .await
            .expect("chunk should read")
            .expect("chunk should exist");
        if chunk.as_ref() != b": aether-keepalive\n\n" {
            return chunk;
        }
    }
}
