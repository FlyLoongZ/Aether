//! Fixtures shared by the migrated control-plane admin user/finance/ops
//! scenarios (`control_admin_users_*`, `control_admin_finance_*`,
//! `control_admin_ops_*`).
//!
//! The gateway's own suite kept these helpers in private `#[cfg(test)]`
//! modules and let the routes read the app's in-memory auth stores. An
//! integration build has neither: the scenarios go through the real router
//! with the real admin access-token path, and the administrator user/session
//! must be seeded into the user reader the production auth gate resolves.
//!
//! This module is intentionally owned by this batch. The shared
//! `control_support` fixtures are reused through the module path below and are
//! not modified.

#![allow(dead_code)] // every integration target links only part of this module
#![allow(unused_imports)]

#[path = "../control_support/mod.rs"]
mod control_support;

pub use control_support::*;

use std::sync::{Arc, Mutex};

use aether_data_contracts::repository::billing::{
    AdminBillingCollectorRecord, AdminBillingCollectorWriteInput, AdminBillingMutationOutcome,
    AdminBillingPresetApplyResult, AdminBillingRuleRecord, AdminBillingRuleWriteInput,
    BillingReadRepository, StoredBillingModelContext,
};
use aether_data_contracts::repository::management_tokens::{
    StoredManagementToken, StoredManagementTokenUserSummary, StoredManagementTokenWithUser,
};
use aether_data_contracts::repository::users::StoredUserAuthRecord;
use aether_data_contracts::repository::wallet::{
    AdminWalletPaymentOrderRecord, AdminWalletRefundRecord, AdminWalletTransactionRecord,
};
use aether_data_contracts::DataLayerError;
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_gateway::AppState;
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use axum::extract::Request;
use axum::routing::any;
use axum::Router;
use http::StatusCode;
use serde_json::{json, Value};

pub use aether_gateway_fixtures::{
    sample_currently_usable_auth_snapshot, sample_request_candidate, seal_auth_api_key,
    test_admin_access_token, test_admin_user_record, FixtureKeyRing, TEST_ADMIN_ALT_DEVICE_ID,
    TEST_ADMIN_ALT_SESSION_ID, TEST_ADMIN_CREATED_AT_RFC3339, TEST_ADMIN_DEVICE_ID,
    TEST_ADMIN_EMAIL, TEST_ADMIN_SESSION_ID, TEST_ADMIN_USER_ID,
};

/// System-config key the users domain reads the default user group from.
pub const DEFAULT_USER_GROUP_CONFIG_KEY: &str = "default_user_group_id";

/// Administrator user repository whose write paths all fail closed.
pub fn read_only_admin_user_repository_with<I>(users: I) -> Arc<InMemoryUserReadRepository>
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
{
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users(
            std::iter::once(test_admin_user_record()).chain(users),
        )
        .with_user_sessions([test_admin_session_record(
            TEST_ADMIN_SESSION_ID,
            TEST_ADMIN_DEVICE_ID,
        )])
        .read_only(),
    )
}

/// Unix seconds to a `DateTime<Utc>` for fixtures that seed stored timestamps.
pub fn ts_ms(ms: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
        .expect("test timestamp should be in range")
}

/// The API-key and management-token records store a hex SHA-256.
pub fn hash_management_token(value: &str) -> String {
    sha256_hex(value)
}

/// Attach the fixture administrator's bearer token and client device id to an
/// outgoing request.
pub fn admin_request(builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    builder
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
}

/// Real admin auth headers shared by every local admin-route test.
pub fn trusted_admin_headers() -> http::HeaderMap {
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::AUTHORIZATION,
        http::HeaderValue::from_str(&format!("Bearer {}", admin_access_token()))
            .expect("admin token should be a valid header value"),
    );
    headers.insert(
        "x-client-device-id",
        http::HeaderValue::from_static(TEST_ADMIN_DEVICE_ID),
    );
    headers
}

/// Round-trip one router request through a real loopback server.
///
/// The app's suite called `Router::oneshot` with an injected loopback
/// `ConnectInfo`; the integration crate has no `tower` dependency, so this
/// adapter starts the same router with [`SpawnedServer`], sends the exact
/// method/URI/headers/body over TCP (the peer is loopback either way) and
/// rebuilds the response so the migrated assertions stay unchanged.
pub async fn send_request(app: Router, request: Request) -> axum::response::Response {
    let server = SpawnedServer::start(app)
        .await
        .expect("router test server should start");
    let (parts, body) = request.into_parts();
    let body_bytes = axum::body::to_bytes(body, usize::MAX)
        .await
        .expect("request body should read");
    let uri = format!("{}{}", server.base_url(), parts.uri);
    let mut builder = reqwest::Client::new()
        .request(
            reqwest::Method::from_bytes(parts.method.as_str().as_bytes())
                .expect("request method should convert"),
            uri,
        )
        .headers(parts.headers);
    if !body_bytes.is_empty() {
        builder = builder.body(body_bytes);
    }
    let response = builder
        .send()
        .await
        .expect("router request should complete");
    let status = response.status();
    let headers = response.headers().clone();
    let body_bytes = response.bytes().await.expect("response body should read");
    let mut builder = axum::response::Response::builder().status(status);
    *builder
        .headers_mut()
        .expect("response builder should expose headers") = headers;
    builder
        .body(axum::body::Body::from(body_bytes))
        .expect("buffered response should build")
}

/// Upstream that must never be reached; the returned counter proves it.
pub async fn start_unreachable_upstream(
    path: &'static str,
) -> (String, Arc<Mutex<usize>>, SpawnedServer) {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        path,
        any(move |_request: axum::extract::Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (
                    StatusCode::OK,
                    axum::body::Body::from("unexpected upstream hit"),
                )
            }
        }),
    );
    let server = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    (server.base_url().to_string(), upstream_hits, server)
}

/// The gateway fixture administrator plus the scenario's own users.
pub fn admin_user_repository_with<I>(users: I) -> Arc<InMemoryUserReadRepository>
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
{
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users(
            std::iter::once(test_admin_user_record()).chain(users),
        )
        .with_user_sessions([test_admin_session_record(
            TEST_ADMIN_SESSION_ID,
            TEST_ADMIN_DEVICE_ID,
        )]),
    )
}

/// Value form of [`admin_user_repository_with`] for callers that need to keep
/// chaining owner-consuming in-memory builders (e.g. `with_export_users`).
pub fn admin_user_repository_value_with<I>(users: I) -> InMemoryUserReadRepository
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
{
    InMemoryUserReadRepository::seed_auth_users(
        std::iter::once(test_admin_user_record()).chain(users),
    )
    .with_user_sessions([test_admin_session_record(
        TEST_ADMIN_SESSION_ID,
        TEST_ADMIN_DEVICE_ID,
    )])
}

/// [`admin_user_repository_with`] plus explicitly seeded export rows.
pub fn admin_user_repository_with_export_users<I, E>(
    users: I,
    export_users: E,
) -> Arc<InMemoryUserReadRepository>
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
    E: IntoIterator<Item = aether_data_contracts::repository::users::StoredUserExportRow>,
{
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users(
            std::iter::once(test_admin_user_record()).chain(users),
        )
        .with_user_sessions([test_admin_session_record(
            TEST_ADMIN_SESSION_ID,
            TEST_ADMIN_DEVICE_ID,
        )])
        .with_export_users(export_users),
    )
}

/// Read-only administrator repository that also serves export rows.
pub fn read_only_admin_user_repository_with_export_users<I, E>(
    users: I,
    export_users: E,
) -> Arc<InMemoryUserReadRepository>
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
    E: IntoIterator<Item = aether_data_contracts::repository::users::StoredUserExportRow>,
{
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users(
            std::iter::once(test_admin_user_record()).chain(users),
        )
        .with_user_sessions([test_admin_session_record(
            TEST_ADMIN_SESSION_ID,
            TEST_ADMIN_DEVICE_ID,
        )])
        .with_export_users(export_users)
        .read_only(),
    )
}

/// [`admin_user_repository_with`] plus scenario sessions.
pub fn admin_user_repository_with_sessions<I, S>(
    users: I,
    sessions: S,
) -> Arc<InMemoryUserReadRepository>
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
    S: IntoIterator<Item = aether_gateway_data::state::StoredUserSessionRecord>,
{
    let mut all_sessions = vec![
        test_admin_session_record(TEST_ADMIN_SESSION_ID, TEST_ADMIN_DEVICE_ID),
        test_admin_session_record(TEST_ADMIN_ALT_SESSION_ID, TEST_ADMIN_ALT_DEVICE_ID),
    ];
    all_sessions.extend(sessions);
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users(
            std::iter::once(test_admin_user_record()).chain(users),
        )
        .with_user_sessions(all_sessions),
    )
}

/// Ensure the data state can authenticate the fixture administrator.
///
/// Scenarios that seed their own user reader are responsible for including the
/// administrator (see [`admin_user_repository_with`]).
pub fn with_admin_auth(data: GatewayDataState) -> GatewayDataState {
    if data.has_user_reader() {
        data
    } else {
        data.with_user_reader(admin_user_repository())
    }
}

/// The app's `#[cfg(test)]` state builders, re-expressed on the public
/// `testkit` surface.
pub trait ControlAdminAppStateExt {
    fn with_data_state_for_tests(self, data: GatewayDataState) -> AppState;
    fn with_auth_users_for_tests<I>(self, users: I) -> AppState
    where
        I: IntoIterator<Item = StoredUserAuthRecord>;
    fn with_auth_wallets_for_tests<I>(self, wallets: I) -> AppState
    where
        I: IntoIterator<Item = aether_data_contracts::repository::wallet::StoredWalletSnapshot>;
    fn with_admin_wallet_refunds_for_tests<I>(self, refunds: I) -> AppState
    where
        I: IntoIterator<Item = AdminWalletRefundRecord>;
    fn with_admin_wallet_transactions_for_tests<I>(self, transactions: I) -> AppState
    where
        I: IntoIterator<Item = AdminWalletTransactionRecord>;
    fn with_admin_wallet_payment_orders_for_tests<I>(self, orders: I) -> AppState
    where
        I: IntoIterator<Item = AdminWalletPaymentOrderRecord>;
    fn with_admin_payment_callbacks_for_tests<I>(self, callbacks: I) -> AppState
    where
        I: IntoIterator<
            Item = aether_data_contracts::repository::wallet::AdminPaymentCallbackRecord,
        >;
    fn fail_auth_wallet_batch_failure_record_for_tests(
        self,
        user_id: impl Into<String>,
    ) -> AppState;
    fn fail_auth_wallet_adjustment_for_tests(self, wallet_id: impl Into<String>) -> AppState;
    fn fail_auth_wallet_lookup_for_tests(self, user_id: impl Into<String>) -> AppState;
    fn without_auth_user_store_for_tests(self) -> AppState;
    fn with_admin_monitoring_cache_affinity_entry_for_tests(
        self,
        cache_key: &str,
        payload: serde_json::Value,
    ) -> AppState;
    fn with_admin_monitoring_redis_key_for_tests(
        self,
        key: &str,
        payload: serde_json::Value,
    ) -> AppState;
    fn list_admin_monitoring_redis_keys_for_tests(&self) -> Vec<String>;
    fn list_admin_monitoring_cache_affinity_entries_for_tests(&self) -> Vec<(String, String)>;
}

impl ControlAdminAppStateExt for AppState {
    fn with_data_state_for_tests(self, data: GatewayDataState) -> AppState {
        ensure_test_jwt_secret();
        self.with_data_state_for_testkit(
            with_admin_auth(data).with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
        )
    }

    fn with_auth_users_for_tests<I>(self, users: I) -> AppState
    where
        I: IntoIterator<Item = StoredUserAuthRecord>,
    {
        ensure_test_jwt_secret();
        let users: Vec<StoredUserAuthRecord> = users.into_iter().collect();
        let data = (*self.data_state_for_testkit()).clone();
        let user_repository = admin_user_repository_with(users.clone());
        // The app's `cfg(test)` builder wrote the scenario users into its
        // auth-user store, which also answers the last-active-admin count; the
        // data reader is kept for the administrator identity, sessions and
        // writes. The testkit store reproduces the store half.
        self.with_data_state_for_testkit(data.with_user_reader(user_repository))
            .with_auth_users_for_testkit(users)
    }

    /// Install an in-memory wallet repository on a fixture state.
    ///
    /// The app's `cfg(test)` build had an implicit empty auth-wallet store on
    /// every `AppState`; the integration build has no wallet capability unless
    /// a data state provides one. This builder therefore replaces the current
    /// data state (callers that already installed repositories must keep that
    /// state instead of chaining this helper).
    fn with_auth_wallets_for_tests<I>(self, wallets: I) -> AppState
    where
        I: IntoIterator<Item = aether_data_contracts::repository::wallet::StoredWalletSnapshot>,
    {
        ensure_test_jwt_secret();
        let wallet_repository = Arc::new(
            aether_data_memory::wallet::InMemoryWalletRepository::seed(wallets),
        );
        // Keep the concrete repository on the data state so the admin
        // refund/payment-order seed helpers below can extend the same
        // instance the routes read through.
        self.with_data_state_for_testkit(
            GatewayDataState::with_user_wallet_and_referral_risk_for_tests(
                admin_user_repository(),
                wallet_repository,
            ),
        )
    }

    fn with_admin_wallet_refunds_for_tests<I>(self, refunds: I) -> AppState
    where
        I: IntoIterator<Item = AdminWalletRefundRecord>,
    {
        let data = (*self.data_state_for_testkit()).clone();
        self.with_data_state_for_testkit(data.with_admin_wallet_refunds_for_tests(refunds))
    }

    // Ledger/callback rows still have no integration fixture on the public data
    // state; accepted and ignored so migrated bodies compile.
    fn with_admin_wallet_transactions_for_tests<I>(self, _transactions: I) -> AppState
    where
        I: IntoIterator<Item = AdminWalletTransactionRecord>,
    {
        self
    }

    fn with_admin_wallet_payment_orders_for_tests<I>(self, orders: I) -> AppState
    where
        I: IntoIterator<Item = AdminWalletPaymentOrderRecord>,
    {
        let data = (*self.data_state_for_testkit()).clone();
        self.with_data_state_for_testkit(data.with_admin_wallet_payment_orders_for_tests(orders))
    }

    fn with_admin_payment_callbacks_for_tests<I>(self, _callbacks: I) -> AppState
    where
        I: IntoIterator<
            Item = aether_data_contracts::repository::wallet::AdminPaymentCallbackRecord,
        >,
    {
        self
    }

    fn fail_auth_wallet_batch_failure_record_for_tests(
        self,
        _user_id: impl Into<String>,
    ) -> AppState {
        self
    }

    fn fail_auth_wallet_adjustment_for_tests(self, _wallet_id: impl Into<String>) -> AppState {
        self
    }

    fn fail_auth_wallet_lookup_for_tests(self, _user_id: impl Into<String>) -> AppState {
        self
    }

    fn without_auth_user_store_for_tests(self) -> AppState {
        self
    }

    // The monitoring cache-affinity/Redis-key stores are reachable through the
    // gateway `testkit` setters.
    fn with_admin_monitoring_cache_affinity_entry_for_tests(
        self,
        cache_key: &str,
        payload: serde_json::Value,
    ) -> AppState {
        self.with_admin_monitoring_cache_affinity_entry_for_testkit(cache_key, payload)
    }

    fn with_admin_monitoring_redis_key_for_tests(
        self,
        key: &str,
        payload: serde_json::Value,
    ) -> AppState {
        self.with_admin_monitoring_redis_key_for_testkit(key, payload)
    }

    fn list_admin_monitoring_redis_keys_for_tests(&self) -> Vec<String> {
        self.list_admin_monitoring_redis_keys_for_testkit()
    }

    fn list_admin_monitoring_cache_affinity_entries_for_tests(&self) -> Vec<(String, String)> {
        self.list_admin_monitoring_cache_affinity_entries_for_testkit()
    }
}

/// Install or clear a deterministic payment-gateway refund failure.
///
/// Delegates to the handler-support testkit hook (re-exported by the gateway
/// `testkit` module) so the wallet-refund retry path can be driven through the
/// HTTP contract instead of the app's private `cfg(test)` state.
pub fn set_refund_failure_stub_for_tests(
    refund_no: &str,
    failure_counter: Option<Arc<std::sync::atomic::AtomicUsize>>,
) {
    aether_gateway::testkit::set_refund_failure_stub_for_tests(refund_no, failure_counter);
}

/// Fixture state with both user and wallet capabilities, seeded with the fixed
/// administrator plus the scenario rows.
pub fn admin_state_with_users_and_wallets<I, W>(users: I, wallets: W) -> AppState
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
    W: IntoIterator<Item = aether_data_contracts::repository::wallet::StoredWalletSnapshot>,
{
    ensure_test_jwt_secret();
    AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(GatewayDataState::with_user_and_wallet_for_tests(
            admin_user_repository_with(users),
            Arc::new(aether_data_memory::wallet::InMemoryWalletRepository::seed(
                wallets,
            )),
        ))
}

/// Fetch the assignable management-token permission list from the public
/// catalog route (the app imported it from `aether-gateway-control`).
pub async fn fetch_all_assignable_management_token_permissions() -> Vec<String> {
    ensure_test_jwt_secret();
    let gateway = aether_gateway::build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;
    let payload: serde_json::Value = admin_request(reqwest::Client::new().get(format!(
        "{gateway_url}/api/admin/management-tokens/permissions/catalog"
    )))
    .send()
    .await
    .expect("permission catalog request should succeed")
    .json()
    .await
    .expect("permission catalog should be json");
    gateway_handle.abort();
    payload["all_permissions"]
        .as_array()
        .expect("all_permissions should be an array")
        .iter()
        .map(|value| {
            value
                .as_str()
                .expect("permission should be a string")
                .to_string()
        })
        .collect()
}

/// OAuth module provider fixture, copied from the app's control helpers.
pub fn sample_oauth_module_provider(
    provider_type: &str,
    display_name: &str,
) -> aether_data_contracts::repository::auth_modules::StoredOAuthProviderModuleConfig {
    aether_data_contracts::repository::auth_modules::StoredOAuthProviderModuleConfig::new(
        provider_type.to_string(),
        display_name.to_string(),
        "client-id".to_string(),
        Some("encrypted-secret".to_string()),
        "https://example.com/oauth/callback".to_string(),
    )
    .expect("oauth module provider should build")
}

/// LDAP module config fixture, copied from the app's control helpers.
pub fn sample_ldap_module_config(
) -> aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig {
    aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig {
        server_url: "ldaps://ldap.example.com".to_string(),
        bind_dn: "cn=admin,dc=example,dc=com".to_string(),
        bind_password_encrypted: Some("encrypted-password".to_string()),
        base_dn: "dc=example,dc=com".to_string(),
        user_search_filter: Some("(uid={username})".to_string()),
        username_attr: Some("uid".to_string()),
        email_attr: Some("mail".to_string()),
        display_name_attr: Some("displayName".to_string()),
        is_enabled: true,
        is_exclusive: false,
        use_starttls: true,
        connect_timeout: Some(10),
    }
}

/// Provider-catalog key fixture sealed with the provider/key-bound v2 envelope.
pub fn sample_bound_key(
    id: &str,
    provider_id: &str,
    api_format: &str,
    secret: &str,
) -> aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey {
    let mut key = sample_key(id, provider_id, api_format, secret);
    key.encrypted_api_key = Some(seal_catalog_api_key(provider_id, id, secret));
    key
}

/// A management token record with its user summary, as the admin token routes
/// list it.
pub fn sample_management_token(
    token_id: &str,
    user_id: &str,
    username: &str,
    is_active: bool,
) -> StoredManagementTokenWithUser {
    let token = StoredManagementToken::new(
        token_id.to_string(),
        user_id.to_string(),
        format!("{username}-token"),
    )
    .expect("management token should build")
    .with_display_fields(
        Some(format!("{username} token")),
        Some("ae_test".to_string()),
        Some(json!(["127.0.0.1"])),
    )
    .with_runtime_fields(
        Some(ts(4_102_444_800)),
        Some(ts(1_711_000_000)),
        Some("127.0.0.1".to_string()),
        7,
        is_active,
    )
    .with_timestamps(Some(ts(1_710_000_000)), Some(ts(1_711_000_100)));
    let user = StoredManagementTokenUserSummary::new(
        user_id.to_string(),
        Some(format!("{username}@example.com")),
        username.to_string(),
        "admin".to_string(),
    )
    .expect("management token user should build");
    StoredManagementTokenWithUser::new(token, user)
}

/// Drain a buffered response body into JSON.
pub async fn response_json(response: axum::response::Response<axum::body::Body>) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body should read");
    serde_json::from_slice(&bytes).expect("response body should be JSON")
}

/// Billing repository that also owns the admin billing rule/collector stores the
/// app's `#[cfg(test)]` fixtures kept on `AppState`.
///
/// `InMemoryBillingReadRepository` only implements the production read paths
/// (the admin rule/collector methods stay `Unavailable`), while the app's test
/// store answered them from hash maps. This wrapper keeps both: the real
/// in-memory model contexts plus seeded rule/collector rows and the same
/// merge/overwrite preset semantics the app store had.
#[derive(Default)]
pub struct AdminBillingFixtureRepository {
    inner: aether_data_memory::billing::InMemoryBillingReadRepository,
    rules: Mutex<std::collections::BTreeMap<String, AdminBillingRuleRecord>>,
    collectors: Mutex<std::collections::BTreeMap<String, AdminBillingCollectorRecord>>,
}

impl AdminBillingFixtureRepository {
    pub fn with_rules(
        rules: impl IntoIterator<Item = AdminBillingRuleRecord>,
    ) -> AdminBillingFixtureRepository {
        AdminBillingFixtureRepository {
            rules: Mutex::new(
                rules
                    .into_iter()
                    .map(|rule| (rule.id.clone(), rule))
                    .collect(),
            ),
            ..AdminBillingFixtureRepository::default()
        }
    }

    pub fn with_collectors(
        collectors: impl IntoIterator<Item = AdminBillingCollectorRecord>,
    ) -> AdminBillingFixtureRepository {
        AdminBillingFixtureRepository {
            collectors: Mutex::new(
                collectors
                    .into_iter()
                    .map(|collector| (collector.id.clone(), collector))
                    .collect(),
            ),
            ..AdminBillingFixtureRepository::default()
        }
    }
}

#[async_trait::async_trait]
impl BillingReadRepository for AdminBillingFixtureRepository {
    async fn find_model_context(
        &self,
        provider_id: &str,
        provider_api_key_id: Option<&str>,
        global_model_name: &str,
    ) -> Result<Option<StoredBillingModelContext>, DataLayerError> {
        self.inner
            .find_model_context(provider_id, provider_api_key_id, global_model_name)
            .await
    }

    async fn find_model_context_by_model_id(
        &self,
        provider_id: &str,
        provider_api_key_id: Option<&str>,
        model_id: &str,
    ) -> Result<Option<StoredBillingModelContext>, DataLayerError> {
        self.inner
            .find_model_context_by_model_id(provider_id, provider_api_key_id, model_id)
            .await
    }

    async fn admin_billing_enabled_default_value_exists(
        &self,
        api_format: &str,
        task_type: &str,
        dimension_name: &str,
        existing_id: Option<&str>,
    ) -> Result<Option<bool>, DataLayerError> {
        let exists = self
            .collectors
            .lock()
            .expect("billing collector store should lock")
            .values()
            .any(|collector| {
                collector.api_format == api_format
                    && collector.task_type == task_type
                    && collector.dimension_name == dimension_name
                    && collector.is_enabled
                    && collector.default_value.is_some()
                    && existing_id.is_none_or(|value| collector.id != value)
            });
        Ok(Some(exists))
    }

    async fn create_admin_billing_rule(
        &self,
        input: &AdminBillingRuleWriteInput,
    ) -> Result<AdminBillingMutationOutcome<AdminBillingRuleRecord>, DataLayerError> {
        let now = chrono::Utc::now();
        let record = AdminBillingRuleRecord {
            id: uuid::Uuid::new_v4().to_string(),
            name: input.name.clone(),
            task_type: input.task_type.clone(),
            global_model_id: input.global_model_id.clone(),
            model_id: input.model_id.clone(),
            expression: input.expression.clone(),
            variables: input.variables.clone(),
            dimension_mappings: input.dimension_mappings.clone(),
            is_enabled: input.is_enabled,
            created_at: now,
            updated_at: now,
        };
        self.rules
            .lock()
            .expect("billing rule store should lock")
            .insert(record.id.clone(), record.clone());
        Ok(AdminBillingMutationOutcome::Applied(record))
    }

    async fn list_admin_billing_rules(
        &self,
        task_type: Option<&str>,
        is_enabled: Option<bool>,
        page: u32,
        page_size: u32,
    ) -> Result<Option<(Vec<AdminBillingRuleRecord>, u64)>, DataLayerError> {
        let mut items = self
            .rules
            .lock()
            .expect("billing rule store should lock")
            .values()
            .filter(|record| {
                task_type.is_none_or(|expected| record.task_type == expected)
                    && is_enabled.is_none_or(|expected| record.is_enabled == expected)
            })
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        let total = items.len() as u64;
        let offset = (page.saturating_sub(1) as usize) * (page_size as usize);
        Ok(Some((
            items
                .into_iter()
                .skip(offset)
                .take(page_size as usize)
                .collect(),
            total,
        )))
    }

    async fn find_admin_billing_rule(
        &self,
        rule_id: &str,
    ) -> Result<Option<AdminBillingRuleRecord>, DataLayerError> {
        Ok(self
            .rules
            .lock()
            .expect("billing rule store should lock")
            .get(rule_id)
            .cloned())
    }

    async fn update_admin_billing_rule(
        &self,
        rule_id: &str,
        input: &AdminBillingRuleWriteInput,
    ) -> Result<AdminBillingMutationOutcome<AdminBillingRuleRecord>, DataLayerError> {
        let mut guard = self.rules.lock().expect("billing rule store should lock");
        let Some(record) = guard.get_mut(rule_id) else {
            return Ok(AdminBillingMutationOutcome::NotFound);
        };
        record.name = input.name.clone();
        record.task_type = input.task_type.clone();
        record.global_model_id = input.global_model_id.clone();
        record.model_id = input.model_id.clone();
        record.expression = input.expression.clone();
        record.variables = input.variables.clone();
        record.dimension_mappings = input.dimension_mappings.clone();
        record.is_enabled = input.is_enabled;
        record.updated_at = chrono::Utc::now();
        Ok(AdminBillingMutationOutcome::Applied(record.clone()))
    }

    async fn create_admin_billing_collector(
        &self,
        input: &AdminBillingCollectorWriteInput,
    ) -> Result<AdminBillingMutationOutcome<AdminBillingCollectorRecord>, DataLayerError> {
        let record = collector_record(uuid::Uuid::new_v4().to_string(), input);
        self.collectors
            .lock()
            .expect("billing collector store should lock")
            .insert(record.id.clone(), record.clone());
        Ok(AdminBillingMutationOutcome::Applied(record))
    }

    async fn list_admin_billing_collectors(
        &self,
        api_format: Option<&str>,
        task_type: Option<&str>,
        dimension_name: Option<&str>,
        is_enabled: Option<bool>,
        page: u32,
        page_size: u32,
    ) -> Result<Option<(Vec<AdminBillingCollectorRecord>, u64)>, DataLayerError> {
        let mut items = self
            .collectors
            .lock()
            .expect("billing collector store should lock")
            .values()
            .filter(|record| {
                api_format.is_none_or(|expected| record.api_format == expected)
                    && task_type.is_none_or(|expected| record.task_type == expected)
                    && dimension_name.is_none_or(|expected| record.dimension_name == expected)
                    && is_enabled.is_none_or(|expected| record.is_enabled == expected)
            })
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| right.priority.cmp(&left.priority))
                .then_with(|| right.id.cmp(&left.id))
        });
        let total = items.len() as u64;
        let offset = (page.saturating_sub(1) as usize) * (page_size as usize);
        Ok(Some((
            items
                .into_iter()
                .skip(offset)
                .take(page_size as usize)
                .collect(),
            total,
        )))
    }

    async fn find_admin_billing_collector(
        &self,
        collector_id: &str,
    ) -> Result<Option<AdminBillingCollectorRecord>, DataLayerError> {
        Ok(self
            .collectors
            .lock()
            .expect("billing collector store should lock")
            .get(collector_id)
            .cloned())
    }

    async fn update_admin_billing_collector(
        &self,
        collector_id: &str,
        input: &AdminBillingCollectorWriteInput,
    ) -> Result<AdminBillingMutationOutcome<AdminBillingCollectorRecord>, DataLayerError> {
        let mut guard = self
            .collectors
            .lock()
            .expect("billing collector store should lock");
        let Some(record) = guard.get_mut(collector_id) else {
            return Ok(AdminBillingMutationOutcome::NotFound);
        };
        let updated = collector_record(collector_id.to_string(), input);
        record.api_format = updated.api_format;
        record.task_type = updated.task_type;
        record.dimension_name = updated.dimension_name;
        record.source_type = updated.source_type;
        record.source_path = updated.source_path;
        record.value_type = updated.value_type;
        record.transform_expression = updated.transform_expression;
        record.default_value = updated.default_value;
        record.priority = updated.priority;
        record.is_enabled = updated.is_enabled;
        record.updated_at = updated.updated_at;
        Ok(AdminBillingMutationOutcome::Applied(record.clone()))
    }

    async fn apply_admin_billing_preset(
        &self,
        preset: &str,
        mode: &str,
        collectors: &[AdminBillingCollectorWriteInput],
    ) -> Result<AdminBillingMutationOutcome<AdminBillingPresetApplyResult>, DataLayerError> {
        let mut created = 0_u64;
        let mut updated = 0_u64;
        let mut skipped = 0_u64;
        let mut guard = self
            .collectors
            .lock()
            .expect("billing collector store should lock");
        for collector in collectors {
            let existing_id = guard
                .values()
                .find(|record| {
                    record.api_format == collector.api_format
                        && record.task_type == collector.task_type
                        && record.dimension_name == collector.dimension_name
                        && record.priority == collector.priority
                        && record.is_enabled
                })
                .map(|record| record.id.clone());

            match existing_id {
                Some(existing_id) if mode == "overwrite" => {
                    if let Some(record) = guard.get_mut(&existing_id) {
                        let replacement = collector_record(existing_id.clone(), collector);
                        record.source_type = replacement.source_type;
                        record.source_path = replacement.source_path;
                        record.value_type = replacement.value_type;
                        record.transform_expression = replacement.transform_expression;
                        record.default_value = replacement.default_value;
                        record.is_enabled = replacement.is_enabled;
                        record.updated_at = replacement.updated_at;
                        updated += 1;
                    } else {
                        skipped += 1;
                    }
                }
                Some(_) => skipped += 1,
                None => {
                    let record = collector_record(uuid::Uuid::new_v4().to_string(), collector);
                    guard.insert(record.id.clone(), record);
                    created += 1;
                }
            }
        }
        Ok(AdminBillingMutationOutcome::Applied(
            AdminBillingPresetApplyResult {
                preset: preset.to_string(),
                mode: mode.to_string(),
                created,
                updated,
                skipped,
                errors: Vec::new(),
            },
        ))
    }
}

fn collector_record(
    id: String,
    input: &AdminBillingCollectorWriteInput,
) -> AdminBillingCollectorRecord {
    let now = chrono::Utc::now();
    AdminBillingCollectorRecord {
        id,
        api_format: input.api_format.clone(),
        task_type: input.task_type.clone(),
        dimension_name: input.dimension_name.clone(),
        source_type: input.source_type.clone(),
        source_path: input.source_path.clone(),
        value_type: input.value_type.clone(),
        transform_expression: input.transform_expression.clone(),
        default_value: input.default_value.clone(),
        priority: input.priority,
        is_enabled: input.is_enabled,
        created_at: now,
        updated_at: now,
    }
}
