//! Fixtures shared by the migrated admin key-pool and usage integration
//! scenarios.
//!
//! The gateway's own `tests::control::admin::{pool,usage}` suites lived inside
//! the app, so they could call the local admin handlers directly and rely on the
//! `#[cfg(test)]` administrator identity. An integration build has neither: the
//! scenarios go through the real router with the real admin access-token path,
//! and the administrator user/session must be seeded into the user reader the
//! production auth gate resolves.
//!
//! This module keeps the adapters for that surface — `SpawnedServer`,
//! `build_router_with_state`, `with_data_state_for_testkit` — plus the app's
//! fixture helpers re-expressed on top of the public `testkit`/fixtures APIs.
//!
//! It is intentionally separate from `control_support` (owned by the other
//! control migration batches); only the helpers this batch needs live here.

#![allow(dead_code)] // every integration target links only part of this module
#![allow(unused_imports)] // each target links only the fixtures it needs

use std::sync::{Arc, Mutex};

use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint;
use aether_data_contracts::repository::users::*;
use aether_data_contracts::DataLayerError;
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_gateway::{build_router_with_state, AppState};
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use axum::body::{to_bytes, Body};
use axum::routing::any;
use axum::Router;
use chrono::{DateTime, Utc};
use http::StatusCode;
use serde_json::Value;

pub use aether_gateway_fixtures::{
    sample_key, sample_provider, seal_catalog_auth_config, DEV_ENCRYPTION_KEY,
    TEST_ADMIN_DEVICE_ID, TEST_ADMIN_SESSION_ID,
};
pub use aether_pool_core::{provider_key_pool_score_id, provider_key_pool_score_scope};

/// Install a deterministic JWT secret for scenarios that authenticate through
/// the local admin access-token path.
///
/// The gateway only falls back to its built-in test secret in its own
/// `cfg(test)` build; an integration target must provide one. The literal is
/// neither the built-in test secret nor a known insecure default, because the
/// production validator rejects both.
pub fn ensure_test_jwt_secret() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        if std::env::var("JWT_SECRET_KEY").is_err() {
            std::env::set_var(
                "JWT_SECRET_KEY",
                "aether-integration-control-pool-usage-jwt-secret-0123456789abcdef",
            );
        }
    });
}

/// Stable access token for the seeded test administrator.
pub fn admin_access_token() -> &'static str {
    ensure_test_jwt_secret();
    aether_gateway_fixtures::test_admin_access_token()
}

/// Attach the admin bearer token and client device id to a request.
pub fn admin_request(builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    builder
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
}

/// The fixed administrator identity plus any scenario users, with the admin
/// session the access token names.
pub fn admin_user_repository_with<I>(users: I) -> Arc<InMemoryUserReadRepository>
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
{
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users(
            std::iter::once(aether_gateway_fixtures::test_admin_user_record()).chain(users),
        )
        .with_user_sessions([aether_gateway_fixtures::test_admin_session_record(
            TEST_ADMIN_SESSION_ID,
            TEST_ADMIN_DEVICE_ID,
        )]),
    )
}

/// Administrator-only user reader for scenarios that need no other user.
pub fn admin_user_repository() -> Arc<InMemoryUserReadRepository> {
    admin_user_repository_with(std::iter::empty::<StoredUserAuthRecord>())
}

/// Ensure the data state can authenticate the fixture administrator.
///
/// Scenarios that already install a user reader are responsible for seeding the
/// administrator into it (see [`admin_user_repository_with`]); this only fills
/// the gap for the repositories-only fixtures.
pub fn with_admin_auth(data_state: GatewayDataState) -> GatewayDataState {
    if data_state.has_user_reader() {
        data_state
    } else {
        data_state.with_user_reader(admin_user_repository())
    }
}

/// Adapter that keeps the migrated bodies' `with_data_state_for_tests` spelling
/// while routing through the public `testkit` builder.
///
/// The app's `AppState::with_data_state_for_tests` is `#[cfg(test)]`; an
/// integration build only has `with_data_state_for_testkit`, and every scenario
/// here also needs the fixture administrator seeded so the admin token the
/// request carries resolves.
pub trait AppStateTestkitFixtureExt {
    fn with_data_state_for_tests(self, data_state: GatewayDataState) -> Self;
}

impl AppStateTestkitFixtureExt for AppState {
    fn with_data_state_for_tests(self, data_state: GatewayDataState) -> Self {
        self.with_data_state_for_testkit(
            with_admin_auth(data_state).with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
        )
    }
}

/// Spawn the real gateway router on a loopback port.
pub async fn start_server(router: Router) -> (String, SpawnedServer) {
    let server = SpawnedServer::start(router)
        .await
        .expect("test server should start");
    (server.base_url().to_string(), server)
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
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );
    let server = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    (server.base_url().to_string(), upstream_hits, server)
}

/// Run one admin request through the real router and return its buffered
/// response.
///
/// The app's suites called `maybe_build_local_admin_*_response` directly and
/// inspected the returned `Response<Body>`. This adapter sends the same method,
/// URI and JSON body through the full gateway router with the fixture admin
/// session, then rebuilds a response with the same status, headers and body so
/// the migrated assertions stay about the contract rather than transport
/// details.
async fn local_admin_response(
    state: &AppState,
    method: http::Method,
    uri: &str,
    body: Option<Value>,
) -> axum::response::Response<Body> {
    // Rebuild from a clone so the scenario's own state (repositories, runtime
    // maps, caches) is the one the router sees.
    let data_state = (*state.data_state_for_testkit()).clone();
    let state = state
        .clone()
        .with_data_state_for_testkit(with_admin_auth(data_state));
    let server = SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start");
    let url = format!("{}{}", server.base_url(), uri);
    let mut request = admin_request(reqwest::Client::new().request(method, url));
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("admin request should succeed");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .bytes()
        .await
        .expect("admin response body should read");
    let mut builder = axum::response::Response::builder().status(status);
    *builder
        .headers_mut()
        .expect("response builder should expose headers") = headers;
    builder
        .body(Body::from(bytes))
        .expect("buffered response should build")
}

/// App-facing name used by the migrated key-pool bodies.
pub async fn local_admin_pool_response(
    state: &AppState,
    method: http::Method,
    uri: &str,
    body: Option<Value>,
) -> axum::response::Response<Body> {
    local_admin_response(state, method, uri, body).await
}

/// App-facing name used by the migrated usage bodies.
pub async fn local_admin_usage_response(
    state: &AppState,
    method: http::Method,
    uri: &str,
    body: Option<Value>,
) -> axum::response::Response<Body> {
    local_admin_response(state, method, uri, body).await
}

/// Provider catalog endpoint fixture with the health score the app's control
/// suite used (the plain fixtures helper leaves it unset).
pub fn sample_endpoint(
    id: &str,
    provider_id: &str,
    api_format: &str,
    base_url: &str,
) -> StoredProviderCatalogEndpoint {
    aether_gateway_fixtures::sample_endpoint_with_health_score(
        id,
        provider_id,
        api_format,
        base_url,
        Some(0.9),
    )
}

/// Seal an OAuth/auth-config fixture with the provider/key-bound v2 envelope.
pub fn sample_bound_auth_config(provider_id: &str, key_id: &str, plaintext: &str) -> String {
    seal_catalog_auth_config(provider_id, key_id, plaintext)
}

/// Drain a buffered response body into JSON.
pub async fn response_json(response: axum::response::Response<Body>) -> Value {
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body should read");
    serde_json::from_slice(&bytes).expect("response body should be JSON")
}

/// User reader whose bulk summary lookup fails while auth/session lookups
/// delegate to the seeded in-memory reader.
///
/// The app's own cache-affinity scenario used the `#[cfg(test)]` auth-user store
/// and injected a malformed user record to make the auth lookup path fail. An
/// integration build has no such store; failing `list_users_by_ids` exercises the
/// same route branch (`resolve_auth_user_summaries_by_ids` returns an error, so
/// the legacy username fallback runs) without weakening the assertion.
pub struct FailingUserListRepository {
    inner: Arc<InMemoryUserReadRepository>,
}

impl FailingUserListRepository {
    pub fn new(inner: Arc<InMemoryUserReadRepository>) -> Self {
        Self { inner }
    }
}

#[async_trait::async_trait]
impl UserReadRepository for FailingUserListRepository {
    async fn list_users_by_ids(
        &self,
        _user_ids: &[String],
    ) -> Result<Vec<StoredUserSummary>, DataLayerError> {
        Err(DataLayerError::InvalidInput(
            "simulated user reader failure".to_string(),
        ))
    }

    async fn list_users_by_username_search(
        &self,
        username_search: &str,
    ) -> Result<Vec<StoredUserSummary>, aether_data_contracts::DataLayerError> {
        self.inner
            .list_users_by_username_search(username_search)
            .await
    }
    async fn list_export_users(
        &self,
    ) -> Result<Vec<StoredUserExportRow>, aether_data_contracts::DataLayerError> {
        self.inner.list_export_users().await
    }
    async fn list_export_users_page(
        &self,
        query: &UserExportListQuery,
    ) -> Result<Vec<StoredUserExportRow>, aether_data_contracts::DataLayerError> {
        self.inner.list_export_users_page(query).await
    }
    async fn count_export_users(
        &self,
        query: &UserExportListQuery,
    ) -> Result<u64, aether_data_contracts::DataLayerError> {
        self.inner.count_export_users(query).await
    }
    async fn summarize_export_users(
        &self,
    ) -> Result<UserExportSummary, aether_data_contracts::DataLayerError> {
        self.inner.summarize_export_users().await
    }
    async fn find_export_user_by_id(
        &self,
        user_id: &str,
    ) -> Result<Option<StoredUserExportRow>, aether_data_contracts::DataLayerError> {
        self.inner.find_export_user_by_id(user_id).await
    }
    async fn list_user_groups(
        &self,
    ) -> Result<Vec<StoredUserGroup>, aether_data_contracts::DataLayerError> {
        self.inner.list_user_groups().await
    }
    async fn find_user_group_by_id(
        &self,
        group_id: &str,
    ) -> Result<Option<StoredUserGroup>, aether_data_contracts::DataLayerError> {
        self.inner.find_user_group_by_id(group_id).await
    }
    async fn list_user_groups_by_ids(
        &self,
        group_ids: &[String],
    ) -> Result<Vec<StoredUserGroup>, aether_data_contracts::DataLayerError> {
        self.inner.list_user_groups_by_ids(group_ids).await
    }
    async fn create_user_group(
        &self,
        record: UpsertUserGroupRecord,
    ) -> Result<Option<StoredUserGroup>, aether_data_contracts::DataLayerError> {
        self.inner.create_user_group(record).await
    }
    async fn update_user_group(
        &self,
        group_id: &str,
        record: UpsertUserGroupRecord,
    ) -> Result<Option<StoredUserGroup>, aether_data_contracts::DataLayerError> {
        self.inner.update_user_group(group_id, record).await
    }
    async fn delete_user_group(
        &self,
        group_id: &str,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner.delete_user_group(group_id).await
    }
    async fn list_user_group_members(
        &self,
        group_id: &str,
    ) -> Result<Vec<StoredUserGroupMember>, aether_data_contracts::DataLayerError> {
        self.inner.list_user_group_members(group_id).await
    }
    async fn replace_user_group_members(
        &self,
        group_id: &str,
        user_ids: &[String],
    ) -> Result<Vec<StoredUserGroupMember>, aether_data_contracts::DataLayerError> {
        self.inner
            .replace_user_group_members(group_id, user_ids)
            .await
    }
    async fn list_user_groups_for_user(
        &self,
        user_id: &str,
    ) -> Result<Vec<StoredUserGroup>, aether_data_contracts::DataLayerError> {
        self.inner.list_user_groups_for_user(user_id).await
    }
    async fn list_user_group_memberships_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredUserGroupMembership>, aether_data_contracts::DataLayerError> {
        self.inner
            .list_user_group_memberships_by_user_ids(user_ids)
            .await
    }
    async fn replace_user_groups_for_user(
        &self,
        user_id: &str,
        group_ids: &[String],
    ) -> Result<Vec<StoredUserGroup>, aether_data_contracts::DataLayerError> {
        self.inner
            .replace_user_groups_for_user(user_id, group_ids)
            .await
    }
    async fn add_user_to_group(
        &self,
        group_id: &str,
        user_id: &str,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner.add_user_to_group(group_id, user_id).await
    }
    async fn list_non_admin_export_users(
        &self,
    ) -> Result<Vec<StoredUserExportRow>, aether_data_contracts::DataLayerError> {
        self.inner.list_non_admin_export_users().await
    }
    async fn find_user_auth_by_id(
        &self,
        user_id: &str,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner.find_user_auth_by_id(user_id).await
    }
    async fn list_user_auth_by_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner.list_user_auth_by_ids(user_ids).await
    }
    async fn find_user_auth_by_identifier(
        &self,
        identifier: &str,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner.find_user_auth_by_identifier(identifier).await
    }
    async fn find_user_auth_by_email(
        &self,
        email: &str,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner.find_user_auth_by_email(email).await
    }
    async fn find_active_user_auth_by_email_ci(
        &self,
        email: &str,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner.find_active_user_auth_by_email_ci(email).await
    }
    async fn find_user_auth_by_username(
        &self,
        username: &str,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner.find_user_auth_by_username(username).await
    }
    async fn list_user_oauth_links(
        &self,
        user_id: &str,
    ) -> Result<Vec<StoredUserOAuthLinkSummary>, aether_data_contracts::DataLayerError> {
        self.inner.list_user_oauth_links(user_id).await
    }
    async fn find_oauth_linked_user(
        &self,
        provider_type: &str,
        provider_user_id: &str,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner
            .find_oauth_linked_user(provider_type, provider_user_id)
            .await
    }
    async fn resolve_enabled_oauth_linked_user(
        &self,
        provider_type: &str,
        provider_user_id: &str,
        provider_username: Option<&str>,
        provider_email: Option<&str>,
        extra_data: Option<Value>,
        verified_email: Option<&str>,
        touched_at: DateTime<Utc>,
        provider_enabled_snapshot: bool,
    ) -> Result<ResolveOAuthLinkedUserOutcome, aether_data_contracts::DataLayerError> {
        self.inner
            .resolve_enabled_oauth_linked_user(
                provider_type,
                provider_user_id,
                provider_username,
                provider_email,
                extra_data,
                verified_email,
                touched_at,
                provider_enabled_snapshot,
            )
            .await
    }
    async fn touch_oauth_link(
        &self,
        provider_type: &str,
        provider_user_id: &str,
        provider_username: Option<&str>,
        provider_email: Option<&str>,
        extra_data: Option<Value>,
        touched_at: DateTime<Utc>,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .touch_oauth_link(
                provider_type,
                provider_user_id,
                provider_username,
                provider_email,
                extra_data,
                touched_at,
            )
            .await
    }
    async fn create_oauth_auth_user(
        &self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        created_at: DateTime<Utc>,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner
            .create_oauth_auth_user(email, email_verified, username, created_at)
            .await
    }
    async fn find_oauth_link_owner(
        &self,
        provider_type: &str,
        provider_user_id: &str,
    ) -> Result<Option<String>, aether_data_contracts::DataLayerError> {
        self.inner
            .find_oauth_link_owner(provider_type, provider_user_id)
            .await
    }
    async fn has_user_oauth_provider_link(
        &self,
        user_id: &str,
        provider_type: &str,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .has_user_oauth_provider_link(user_id, provider_type)
            .await
    }
    async fn count_user_oauth_links(
        &self,
        user_id: &str,
    ) -> Result<u64, aether_data_contracts::DataLayerError> {
        self.inner.count_user_oauth_links(user_id).await
    }
    async fn has_oauth_links_for_provider(
        &self,
        provider_type: &str,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner.has_oauth_links_for_provider(provider_type).await
    }
    async fn bind_user_oauth_link_if_provider_enabled(
        &self,
        user_id: &str,
        provider_type: &str,
        provider_user_id: &str,
        provider_username: Option<&str>,
        provider_email: Option<&str>,
        extra_data: Option<Value>,
        linked_at: DateTime<Utc>,
        provider_enabled_snapshot: bool,
        session_expectation: Option<&BindUserOAuthLinkSessionExpectation>,
    ) -> Result<BindUserOAuthLinkOutcome, aether_data_contracts::DataLayerError> {
        self.inner
            .bind_user_oauth_link_if_provider_enabled(
                user_id,
                provider_type,
                provider_user_id,
                provider_username,
                provider_email,
                extra_data,
                linked_at,
                provider_enabled_snapshot,
                session_expectation,
            )
            .await
    }
    async fn upgrade_oauth_email_verification_if_matches(
        &self,
        user_id: &str,
        verified_email: &str,
        verified_at: DateTime<Utc>,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .upgrade_oauth_email_verification_if_matches(user_id, verified_email, verified_at)
            .await
    }
    async fn delete_user_oauth_link(
        &self,
        user_id: &str,
        provider_type: &str,
        local_password_login_allowed: bool,
        enabled_provider_types_snapshot: &[String],
    ) -> Result<DeleteUserOAuthLinkOutcome, aether_data_contracts::DataLayerError> {
        self.inner
            .delete_user_oauth_link(
                user_id,
                provider_type,
                local_password_login_allowed,
                enabled_provider_types_snapshot,
            )
            .await
    }
    async fn get_or_create_ldap_auth_user(
        &self,
        email: String,
        username: String,
        ldap_dn: Option<String>,
        ldap_username: Option<String>,
        logged_in_at: DateTime<Utc>,
    ) -> Result<Option<LdapAuthUserProvisioningOutcome>, aether_data_contracts::DataLayerError>
    {
        self.inner
            .get_or_create_ldap_auth_user(email, username, ldap_dn, ldap_username, logged_in_at)
            .await
    }
    async fn touch_auth_user_last_login(
        &self,
        user_id: &str,
        logged_in_at: DateTime<Utc>,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .touch_auth_user_last_login(user_id, logged_in_at)
            .await
    }
    async fn update_local_auth_user_profile(
        &self,
        user_id: &str,
        email_present: bool,
        email: Option<String>,
        email_verified: Option<bool>,
        username: Option<String>,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner
            .update_local_auth_user_profile(user_id, email_present, email, email_verified, username)
            .await
    }
    async fn update_local_auth_user_password_hash(
        &self,
        user_id: &str,
        password_hash: String,
        updated_at: DateTime<Utc>,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner
            .update_local_auth_user_password_hash(user_id, password_hash, updated_at)
            .await
    }
    async fn reset_local_auth_user_password_and_revoke_sessions(
        &self,
        user_id: &str,
        password_hash: String,
        changed_at: DateTime<Utc>,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .reset_local_auth_user_password_and_revoke_sessions(user_id, password_hash, changed_at)
            .await
    }
    async fn change_local_auth_password_and_revoke_sessions(
        &self,
        user_id: &str,
        current_session_id: &str,
        expected_password_hash: Option<&str>,
        next_password_hash: String,
        changed_at: DateTime<Utc>,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .change_local_auth_password_and_revoke_sessions(
                user_id,
                current_session_id,
                expected_password_hash,
                next_password_hash,
                changed_at,
            )
            .await
    }
    async fn update_local_auth_user_admin_fields(
        &self,
        user_id: &str,
        role: Option<String>,
        is_active: Option<bool>,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner
            .update_local_auth_user_admin_fields(user_id, role, is_active)
            .await
    }
    async fn update_user_model_capability_settings(
        &self,
        user_id: &str,
        settings: Option<Value>,
    ) -> Result<Option<Value>, aether_data_contracts::DataLayerError> {
        self.inner
            .update_user_model_capability_settings(user_id, settings)
            .await
    }
    async fn update_user_feature_settings(
        &self,
        user_id: &str,
        settings: Option<Value>,
    ) -> Result<Option<Value>, aether_data_contracts::DataLayerError> {
        self.inner
            .update_user_feature_settings(user_id, settings)
            .await
    }
    async fn create_local_auth_user(
        &self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        password_hash: String,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner
            .create_local_auth_user(email, email_verified, username, password_hash)
            .await
    }
    async fn create_local_auth_user_with_settings(
        &self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        password_hash: String,
        role: String,
    ) -> Result<Option<StoredUserAuthRecord>, aether_data_contracts::DataLayerError> {
        self.inner
            .create_local_auth_user_with_settings(
                email,
                email_verified,
                username,
                password_hash,
                role,
            )
            .await
    }
    async fn delete_local_auth_user(
        &self,
        user_id: &str,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner.delete_local_auth_user(user_id).await
    }
    async fn read_user_preferences(
        &self,
        user_id: &str,
    ) -> Result<Option<StoredUserPreferenceRecord>, aether_data_contracts::DataLayerError> {
        self.inner.read_user_preferences(user_id).await
    }
    async fn write_user_preferences(
        &self,
        preferences: &StoredUserPreferenceRecord,
    ) -> Result<Option<StoredUserPreferenceRecord>, aether_data_contracts::DataLayerError> {
        self.inner.write_user_preferences(preferences).await
    }
    async fn find_user_session(
        &self,
        user_id: &str,
        session_id: &str,
    ) -> Result<Option<StoredUserSessionRecord>, aether_data_contracts::DataLayerError> {
        self.inner.find_user_session(user_id, session_id).await
    }
    async fn list_user_sessions(
        &self,
        user_id: &str,
    ) -> Result<Vec<StoredUserSessionRecord>, aether_data_contracts::DataLayerError> {
        self.inner.list_user_sessions(user_id).await
    }
    async fn create_user_session(
        &self,
        session: &StoredUserSessionRecord,
    ) -> Result<Option<StoredUserSessionRecord>, aether_data_contracts::DataLayerError> {
        self.inner.create_user_session(session).await
    }
    async fn create_user_session_if_password_matches(
        &self,
        session: &StoredUserSessionRecord,
        expected_password_hash: &str,
    ) -> Result<Option<StoredUserSessionRecord>, aether_data_contracts::DataLayerError> {
        self.inner
            .create_user_session_if_password_matches(session, expected_password_hash)
            .await
    }
    async fn touch_user_session(
        &self,
        user_id: &str,
        session_id: &str,
        touched_at: DateTime<Utc>,
        ip_address: Option<&str>,
        user_agent: Option<&str>,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .touch_user_session(user_id, session_id, touched_at, ip_address, user_agent)
            .await
    }
    async fn update_user_session_device_label(
        &self,
        user_id: &str,
        session_id: &str,
        device_label: &str,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .update_user_session_device_label(user_id, session_id, device_label, updated_at)
            .await
    }
    async fn rotate_user_session_refresh_token(
        &self,
        user_id: &str,
        session_id: &str,
        expected_refresh_token_hash: &str,
        next_refresh_token_hash: &str,
        rotated_at: DateTime<Utc>,
        expires_at: DateTime<Utc>,
        ip_address: Option<&str>,
        user_agent: Option<&str>,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .rotate_user_session_refresh_token(
                user_id,
                session_id,
                expected_refresh_token_hash,
                next_refresh_token_hash,
                rotated_at,
                expires_at,
                ip_address,
                user_agent,
            )
            .await
    }
    async fn revoke_user_session(
        &self,
        user_id: &str,
        session_id: &str,
        revoked_at: DateTime<Utc>,
        reason: &str,
    ) -> Result<bool, aether_data_contracts::DataLayerError> {
        self.inner
            .revoke_user_session(user_id, session_id, revoked_at, reason)
            .await
    }
    async fn revoke_all_user_sessions(
        &self,
        user_id: &str,
        revoked_at: DateTime<Utc>,
        reason: &str,
    ) -> Result<u64, aether_data_contracts::DataLayerError> {
        self.inner
            .revoke_all_user_sessions(user_id, revoked_at, reason)
            .await
    }
    async fn count_active_admin_users(&self) -> Result<u64, aether_data_contracts::DataLayerError> {
        self.inner.count_active_admin_users().await
    }
    async fn count_active_local_admin_users_with_valid_password(
        &self,
    ) -> Result<u64, aether_data_contracts::DataLayerError> {
        self.inner
            .count_active_local_admin_users_with_valid_password()
            .await
    }
}
