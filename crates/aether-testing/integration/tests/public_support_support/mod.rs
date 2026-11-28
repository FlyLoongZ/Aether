//! Fixtures shared by the migrated public-support integration scenarios.
//!
//! The gateway's own `public_support` suite kept these helpers in its private
//! `#[cfg(test)]` module. This copy only depends on the public `testkit`
//! surface: `build_router_with_state`, `GatewayDataState`'s `*_for_tests`
//! constructors and the in-memory repositories. Account sessions are seeded
//! through `InMemoryUserReadRepository::with_user_sessions` because the
//! integration build has no `AppState::auth_session_store`; the production
//! runtime reads sessions through the data layer either way.

#![allow(dead_code)] // every integration target links only part of this module

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::usage::{StoredRequestUsageAudit, UsageRepository};
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
use aether_data_contracts::repository::wallet::StoredWalletSnapshot;
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_data_memory::wallet::InMemoryWalletRepository;
use aether_gateway::{build_router_with_state, AppState};
use aether_gateway_data::GatewayDataState;
use aether_gateway_fixtures::{ts, FixtureKeyRing};
use aether_testkit::SpawnedServer;
use axum::http::StatusCode;
use axum::routing::any;
use axum::Router;
use base64::Engine as _;
use chrono::{TimeZone, Utc};
use serde_json::json;

use crate::frontdoor_support::start_unproxied_upstream;

/// Token the gateway's own fixtures pre-mark as verified.
pub const TEST_EMAIL_VERIFICATION_TOKEN: &str =
    "test-email-verification-token-00000000000000000000000000000000";

/// Mark `(email, verification_token)` as verified through the same public
/// host API the `/api/auth/verify-email` route uses.
///
/// The gateway's own suite seeds this `cfg(test)` store directly; an
/// integration build has no such store, but the production path already writes
/// the proof to runtime-state KV through this public function.
pub async fn seed_verified_email(state: &AppState, email: &str, verification_token: &str) {
    aether_public_auth::auth_email::mark_auth_email_verified(
        state,
        email,
        verification_token,
    )
    .await
    .expect("email registration proof should seed");
}

/// Store a pending email-verification challenge through the public host API.
pub async fn seed_pending_email_code(
    state: &AppState,
    email: &str,
    code: &str,
    verification_token: &str,
    created_at: chrono::DateTime<chrono::Utc>,
) {
    aether_public_auth::auth_email::store_auth_email_verification_code(
        state,
        email,
        code,
        verification_token,
        created_at,
        300,
    )
    .await
    .expect("pending email verification challenge should seed");
}

/// Spawn the real gateway router on a loopback port.
pub async fn spawn_gateway(state: AppState) -> SpawnedServer {
    SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start")
}

/// Spawn an arbitrary router (upstream stub, siteverify endpoint, ...).
pub async fn spawn_router(router: Router) -> SpawnedServer {
    SpawnedServer::start(router)
        .await
        .expect("test server should start")
}

/// `(base_url, server)` adapter for the migrated bodies that used to destructure
/// the gateway's private `start_server`.
pub async fn start_server(router: Router) -> (String, SpawnedServer) {
    let server = spawn_router(router).await;
    (server.base_url().to_string(), server)
}

/// A started gateway plus the state that backs it, for scenarios that must
/// seed runtime state (email verification KV) before sending requests.
pub struct StartedAuthGateway {
    pub gateway_url: String,
    pub upstream_hits: Arc<Mutex<usize>>,
    pub state: AppState,
    pub gateway: SpawnedServer,
    pub upstream: SpawnedServer,
}

/// Like [`start_auth_gateway_with_builder`] but keeps a clone of the built
/// state so a scenario can write the runtime KV the email-verification flow
/// reads through its public host API.
#[allow(clippy::type_complexity)]
pub async fn start_auth_gateway_with_builder_and_state<F>(
    build_state: F,
) -> StartedAuthGateway
where
    F: FnOnce() -> AppState,
{
    let (upstream, upstream_hits) = start_unproxied_upstream().await;
    let state = build_state();
    let gateway = spawn_gateway(state.clone()).await;
    StartedAuthGateway {
        gateway_url: gateway.base_url().to_string(),
        upstream_hits,
        state,
        gateway,
        upstream,
    }
}

/// The one gateway helper most scenarios use: user + wallet repositories, an
/// unproxied upstream, and account sessions seeded through the user reader.
#[allow(clippy::type_complexity)]
pub async fn start_auth_gateway_with_state(
    user: StoredUserAuthRecord,
    wallet: StoredWalletSnapshot,
    sessions: impl IntoIterator<Item = StoredUserSessionRecord>,
) -> (String, Arc<Mutex<usize>>, SpawnedServer, SpawnedServer) {
    start_auth_gateway_with_builder(|| {
        let user_repository = Arc::new(
            InMemoryUserReadRepository::seed_auth_users([user]).with_user_sessions(sessions),
        );
        let wallet_repository = Arc::new(InMemoryWalletRepository::seed([wallet]));
        let data_state =
            GatewayDataState::with_user_and_wallet_for_tests(user_repository, wallet_repository);
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(data_state)
    })
    .await
}

/// Same as [`start_auth_gateway_with_state`] but with a seeded usage reader.
#[allow(clippy::type_complexity)]
pub async fn start_auth_gateway_with_usage_state<T>(
    user: StoredUserAuthRecord,
    wallet: StoredWalletSnapshot,
    sessions: impl IntoIterator<Item = StoredUserSessionRecord>,
    usage_repository: Arc<T>,
) -> (String, Arc<Mutex<usize>>, SpawnedServer, SpawnedServer)
where
    T: UsageRepository + 'static,
{
    start_auth_gateway_with_builder(|| {
        let user_repository = Arc::new(
            InMemoryUserReadRepository::seed_auth_users([user]).with_user_sessions(sessions),
        );
        let wallet_repository = Arc::new(InMemoryWalletRepository::seed([wallet]));
        let data_state = GatewayDataState::with_user_wallet_and_usage_for_tests(
            user_repository,
            wallet_repository,
            usage_repository,
        );
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(data_state)
    })
    .await
}

/// Same as [`start_auth_gateway_with_state`] but with seeded user preferences.
#[allow(clippy::type_complexity)]
pub async fn start_auth_gateway_with_preferences_state(
    user: StoredUserAuthRecord,
    wallet: StoredWalletSnapshot,
    sessions: impl IntoIterator<Item = StoredUserSessionRecord>,
    preferences: impl IntoIterator<Item = aether_gateway_data::state::StoredUserPreferenceRecord>,
) -> (String, Arc<Mutex<usize>>, SpawnedServer, SpawnedServer) {
    start_auth_gateway_with_builder(|| {
        let user_repository = Arc::new(
            InMemoryUserReadRepository::seed_auth_users([user]).with_user_sessions(sessions),
        );
        let wallet_repository = Arc::new(InMemoryWalletRepository::seed([wallet]));
        let data_state =
            GatewayDataState::with_user_and_wallet_for_tests(user_repository, wallet_repository)
                .with_user_preferences_for_tests(preferences);
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(data_state)
    })
    .await
}

/// Generic builder for scenarios that must assemble their own repositories.
#[allow(clippy::type_complexity)]
pub async fn start_auth_gateway_with_builder<F>(
    build_state: F,
) -> (String, Arc<Mutex<usize>>, SpawnedServer, SpawnedServer)
where
    F: FnOnce() -> AppState,
{
    let (upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = spawn_gateway(build_state()).await;
    (
        gateway.base_url().to_string(),
        upstream_hits,
        gateway,
        upstream,
    )
}

/// The local 404 shape every support route falls through to.
pub async fn assert_local_route_not_found_response(response: reqwest::Response) {
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["error"]["type"], "http_error");
    assert_eq!(payload["error"]["message"], "Route not found");
}

pub struct TestEnvVarGuard {
    key: &'static str,
    previous: Option<String>,
}

impl Drop for TestEnvVarGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.as_deref() {
            std::env::set_var(self.key, previous);
        } else {
            std::env::remove_var(self.key);
        }
    }
}

/// Set an environment variable for one scenario and restore it on drop.
///
/// Reads happen inside the gateway state, so this must be paired with state
/// construction (and kept alive for the whole request) rather than used as a
/// global test setup.
pub fn set_test_env_var(key: &'static str, value: &str) -> TestEnvVarGuard {
    let previous = std::env::var(key).ok();
    std::env::set_var(key, value);
    TestEnvVarGuard { key, previous }
}

/// The instant the ccswitch/wallet "today" assertions use (Asia/Shanghai noon).
pub fn wallet_today_usage_test_time() -> chrono::DateTime<chrono::Utc> {
    let offset =
        chrono::FixedOffset::east_opt(8 * 3600).expect("Asia/Shanghai test offset should be valid");
    let local_today = Utc::now().with_timezone(&offset).date_naive();
    let local_noon = local_today
        .and_hms_opt(12, 0, 0)
        .expect("wallet today test noon should be valid");
    offset
        .from_local_datetime(&local_noon)
        .single()
        .expect("fixed offset local noon should be unambiguous")
        .with_timezone(&Utc)
}

pub fn sample_standalone_auth_wallet(
    api_key_id: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> StoredWalletSnapshot {
    StoredWalletSnapshot::new(
        "wallet-standalone-1".to_string(),
        None,
        Some(api_key_id.to_string()),
        2.0,
        0.5,
        "finite".to_string(),
        "USD".to_string(),
        "active".to_string(),
        5.0,
        2.5,
        0.0,
        0.0,
        now,
    )
    .expect("standalone wallet should build")
}

/// Auth snapshot used by the ccswitch / users-me usage fixtures.
pub fn sample_usage_auth_snapshot(
    api_key_id: &str,
    user_id: &str,
    api_key_name: &str,
) -> StoredAuthApiKeySnapshot {
    StoredAuthApiKeySnapshot::new(
        user_id.to_string(),
        "alice".to_string(),
        Some("alice@example.com".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        Some(json!(["openai"])),
        Some(json!(["openai:chat"])),
        Some(json!(["gpt-5"])),
        api_key_id.to_string(),
        Some(api_key_name.to_string()),
        true,
        false,
        false,
        Some(60),
        Some(5),
        None,
        Some(json!(["openai"])),
        Some(json!(["openai:chat"])),
        Some(json!(["gpt-5"])),
    )
    .expect("auth api key snapshot should build")
}

/// One stored usage audit row as the users-me/ccswitch routes read it.
pub fn sample_user_usage_audit(
    id: &str,
    request_id: &str,
    user_id: &str,
    model: &str,
    provider_name: &str,
    status: &str,
    created_at: chrono::DateTime<chrono::Utc>,
) -> StoredRequestUsageAudit {
    let mut usage = StoredRequestUsageAudit::new(
        id.to_string(),
        request_id.to_string(),
        Some(user_id.to_string()),
        Some("api-key-user-1".to_string()),
        Some("alice".to_string()),
        Some("default".to_string()),
        provider_name.to_string(),
        model.to_string(),
        Some(format!("{model}-target")),
        Some("provider-1".to_string()),
        Some("endpoint-1".to_string()),
        Some("provider-key-1".to_string()),
        Some("chat".to_string()),
        Some("openai:chat".to_string()),
        Some("openai".to_string()),
        Some("chat".to_string()),
        Some("openai:chat".to_string()),
        Some("openai".to_string()),
        Some("chat".to_string()),
        false,
        status == "streaming",
        120,
        30,
        150,
        1.25,
        1.25,
        Some(if status == "failed" { 500 } else { 200 }),
        if status == "failed" {
            Some("upstream failed".to_string())
        } else {
            None
        },
        None,
        Some(420),
        Some(120),
        status.to_string(),
        if matches!(status, "completed" | "failed" | "cancelled") {
            "settled".to_string()
        } else {
            "pending".to_string()
        },
        ts(created_at.timestamp()),
        ts(created_at.timestamp() + 1),
        Some(ts(created_at.timestamp() + 2)),
    )
    .expect("usage should build");
    usage.cache_creation_input_tokens = 10;
    usage.cache_creation_ephemeral_5m_input_tokens = 4;
    usage.cache_creation_ephemeral_1h_input_tokens = 6;
    usage.cache_read_input_tokens = 15;
    usage.cache_creation_cost_usd = 0.05;
    usage.cache_read_cost_usd = 0.02;
    usage
}

/// System config that enables Turnstile with the fixture keys.
pub fn turnstile_enabled_system_config() -> Vec<(String, serde_json::Value)> {
    vec![
        ("enable_registration".to_string(), json!(true)),
        ("require_email_verification".to_string(), json!(true)),
        ("smtp_host".to_string(), json!("smtp.example.com")),
        ("smtp_from_email".to_string(), json!("ops@example.com")),
        ("default_user_initial_gift_usd".to_string(), json!(12.5)),
        ("turnstile_enabled".to_string(), json!(true)),
        ("turnstile_site_key".to_string(), json!("site-public-key")),
        (
            "turnstile_secret_key".to_string(),
            turnstile_secret_value("secret-private-key"),
        ),
        (
            "turnstile_allowed_hostnames".to_string(),
            json!(["gateway.example.com"]),
        ),
    ]
}

/// Seal a Turnstile secret the way the admin settings save path stores it.
pub fn turnstile_secret_value(plaintext: &str) -> serde_json::Value {
    serde_json::Value::String(
        aether_system_config::encrypt_system_config_secret(
            &FixtureKeyRing,
            "turnstile_secret_key",
            plaintext,
        )
        .expect("turnstile secret should seal"),
    )
}

/// Disabled data state carrying the Turnstile fixture config.
pub fn turnstile_enabled_data_state() -> GatewayDataState {
    GatewayDataState::disabled()
        .with_encryption_key_for_tests(aether_gateway_fixtures::DEV_ENCRYPTION_KEY)
        .with_system_config_values_for_tests(turnstile_enabled_system_config())
}

/// In-process Cloudflare Turnstile siteverify stand-in.
#[allow(clippy::type_complexity)]
pub async fn start_turnstile_siteverify_server(
    response_payload: serde_json::Value,
    status: StatusCode,
) -> (
    String,
    Arc<Mutex<Vec<HashMap<String, String>>>>,
    SpawnedServer,
) {
    start_turnstile_siteverify_server_with_delay(response_payload, status, None).await
}

/// [`start_turnstile_siteverify_server`] with an optional response delay.
#[allow(clippy::type_complexity)]
pub async fn start_turnstile_siteverify_server_with_delay(
    response_payload: serde_json::Value,
    status: StatusCode,
    delay: Option<Duration>,
) -> (
    String,
    Arc<Mutex<Vec<HashMap<String, String>>>>,
    SpawnedServer,
) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let requests_clone = Arc::clone(&requests);
    let upstream = Router::new().route(
        "/turnstile/siteverify",
        any(
            move |axum::extract::Form(form): axum::extract::Form<
                HashMap<String, String>,
            >| {
                let requests_inner = Arc::clone(&requests_clone);
                let response_payload = response_payload.clone();
                async move {
                    if let Some(delay) = delay {
                        tokio::time::sleep(delay).await;
                    }
                    requests_inner
                        .lock()
                        .expect("turnstile requests should lock")
                        .push(form);
                    (status, axum::Json(response_payload))
                }
            },
        ),
    );
    let server = spawn_router(upstream).await;
    let url = format!("{}/turnstile/siteverify", server.base_url());
    (url, requests, server)
}

/// One message the in-process SMTP sink received.
#[derive(Debug, Clone)]
pub struct CapturedSmtpEmail {
    pub to_email: String,
    pub text_body: String,
}

/// Plaintext SMTP sink for the email-verification scenarios.
///
/// `record_auth_email_delivery` only short-circuits SMTP under `cfg(test)`, so
/// an integration build drives the production `send_smtp_email` path. This
/// listener speaks just enough SMTP (EHLO/MAIL/RCPT/DATA/QUIT, no TLS, no
/// AUTH) for that path, and decodes the base64 text part so a scenario can
/// read the generated verification code.
pub struct CapturedSmtpServer {
    port: u16,
    messages: Arc<Mutex<Vec<CapturedSmtpEmail>>>,
}

impl CapturedSmtpServer {
    pub fn start() -> Self {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
            .expect("SMTP capture listener should bind");
        let port = listener
            .local_addr()
            .expect("SMTP capture listener should have an address")
            .port();
        let messages = Arc::new(Mutex::new(Vec::new()));
        let messages_for_thread = Arc::clone(&messages);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let messages = Arc::clone(&messages_for_thread);
                std::thread::spawn(move || handle_smtp_connection(stream, messages));
            }
        });
        Self { port, messages }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn messages(&self) -> Arc<Mutex<Vec<CapturedSmtpEmail>>> {
        Arc::clone(&self.messages)
    }

    /// System config entries that point the gateway's SMTP client at this sink.
    pub fn system_config_entries(&self) -> Vec<(String, serde_json::Value)> {
        vec![
            ("smtp_host".to_string(), json!("127.0.0.1")),
            ("smtp_port".to_string(), json!(self.port)),
            ("smtp_from_email".to_string(), json!("ops@example.com")),
            ("smtp_from_name".to_string(), json!("Aether Mail")),
            ("smtp_use_tls".to_string(), json!(false)),
            ("smtp_use_ssl".to_string(), json!(false)),
        ]
    }

    /// The verification code parsed from the most recent captured email.
    pub fn verification_code(&self) -> String {
        let messages = self.messages.lock().expect("SMTP messages should lock");
        let message = messages
            .last()
            .expect("gateway should have delivered one verification email");
        verification_code_from_text_body(&message.text_body)
    }
}

fn verification_code_from_text_body(text_body: &str) -> String {
    let marker = "验证码是：";
    let offset = text_body
        .find(marker)
        .unwrap_or_else(|| panic!("verification email should contain {marker}: {text_body}"))
        + marker.len();
    let code = text_body[offset..]
        .chars()
        .filter(char::is_ascii_digit)
        .take(6)
        .collect::<String>();
    assert_eq!(code.len(), 6, "verification code should be six digits");
    code
}

fn handle_smtp_connection(stream: std::net::TcpStream, messages: Arc<Mutex<Vec<CapturedSmtpEmail>>>) {
    use std::io::{BufRead, BufReader};

    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let mut to_email = None;
    if write_smtp_line(&mut writer, "220 aether-test ESMTP").is_err() {
        return;
    }
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let command = line.trim_end_matches(['\r', '\n']);
        if command.starts_with("EHLO") || command.starts_with("HELO") {
            let _ = write_smtp_line(&mut writer, "250 aether-test");
        } else if command.starts_with("MAIL FROM") {
            let _ = write_smtp_line(&mut writer, "250 OK");
        } else if let Some(recipient) = command.strip_prefix("RCPT TO:") {
            to_email = Some(
                recipient
                    .trim()
                    .trim_matches(|character| character == '<' || character == '>')
                    .to_string(),
            );
            let _ = write_smtp_line(&mut writer, "250 OK");
        } else if command == "DATA" {
            let _ = write_smtp_line(&mut writer, "354 End data with <CR><LF>.<CR><LF>");
            let mut message = String::new();
            loop {
                let mut data_line = String::new();
                match reader.read_line(&mut data_line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if data_line.trim_end_matches(['\r', '\n']) == "." {
                    break;
                }
                message.push_str(&data_line);
            }
            let _ = write_smtp_line(&mut writer, "250 OK");
            let text_body = smtp_text_body(&message);
            messages
                .lock()
                .expect("SMTP messages should lock")
                .push(CapturedSmtpEmail {
                    to_email: to_email.clone().unwrap_or_default(),
                    text_body,
                });
        } else if command == "QUIT" {
            let _ = write_smtp_line(&mut writer, "221 Bye");
            break;
        } else {
            let _ = write_smtp_line(&mut writer, "250 OK");
        }
    }
}

fn write_smtp_line(writer: &mut std::net::TcpStream, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    writer.write_all(format!("{line}\r\n").as_bytes())?;
    writer.flush()
}

/// Decode the base64 `text/plain` part of the multipart message the gateway
/// sends. Falls back to the raw message so a fixture bug is visible in the
/// assertion instead of panicking on a decoder error.
fn smtp_text_body(message: &str) -> String {
    let plain_header = "Content-Type: text/plain";
    let Some(header_offset) = message.find(plain_header) else {
        return message.to_string();
    };
    let body_start = message[header_offset..]
        .find("\r\n\r\n")
        .map(|offset| header_offset + offset + 4)
        .unwrap_or(header_offset);
    let body = &message[body_start..];
    let encoded = body
        .lines()
        .take_while(|line| !line.starts_with("--"))
        .collect::<String>();
    match base64::engine::general_purpose::STANDARD.decode(encoded.trim()) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => message.to_string(),
    }
}
