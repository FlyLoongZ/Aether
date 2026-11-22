//! The capabilities this family needs from the process it runs in.
//!
//! `H` is a generic: the only implementor is the gateway's `AppState`, whose impl
//! lives in the app. Anything reachable through `AdminDataAccess` (`state.data()`),
//! `runtime` or a supertrait stays off this trait.
//!
//! One method must see `AppState`'s own test build:
//!
//! ```ignore
//! pub fn has_auth_user_data_reader(&self) -> bool {
//!     #[cfg(test)]
//!     if self.auth_user_store.is_some() {
//!         return true;
//!     }
//!     self.data.has_user_reader()
//! }
//! ```
//!
//! `dashboard_response_cache` is `AppState`-local memory keyed by endpoint and
//! query, and `spawn_codex_catalog_refresh` needs `'static` for `tokio::spawn`, so
//! the clone happens where the concrete type is known.

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
};
use aether_gateway_cache::DashboardResponseCache;
use aether_gateway_control::GatewayControlDecision;
use aether_model_fetch::{CodexCatalogRuntime, CodexCatalogTarget, NormalizedCodexClientVersion};
use aether_public_wallet::PublicWalletHost;

use crate::models::ModelsRouteTimings;
use axum::body::Body;
use axum::http::Response;

/// What a public catalogue or dashboard handler may ask of the process it runs in.
/// [`PublicWalletHost`] brings the dashboard's wallet balance payload and
/// [`CodexCatalogRuntime`] the Codex model listing; handlers take `&H`.
pub trait CatalogHost: PublicWalletHost + CodexCatalogRuntime {
    /// Deadlines for the reads behind the local `/v1/models` route.
    ///
    /// `Default` is the production value. Test hosts return
    /// [`ModelsRouteTimings::for_tests`] — the deadline must be injected because this
    /// crate is compiled without `cfg(test)` when its consumers run their tests.
    fn models_route_timings(&self) -> ModelsRouteTimings {
        ModelsRouteTimings::default()
    }

    /// Whether an auth-user read backend is present. The recent-requests handler
    /// falls back to the audit row's stale `username` when this is `false`.
    /// `AppState` answers `cfg(test)`-aware, so `data().has_user_reader()` would
    /// answer `false` inside its own test build.
    fn has_auth_user_data_reader(&self) -> bool;

    /// The serialized dashboard payload caches.
    /// Three windows share one map (aggregate stats, daily series, provider
    /// strip), keyed by endpoint plus query; payloads are `Bytes`, so a hit hands
    /// the body the same allocation.
    fn dashboard_response_cache(&self) -> &DashboardResponseCache;

    /// Refresh one stale Codex source catalogue in the background.
    /// `refresh_codex_catalog_target` takes `&R` but `tokio::spawn` needs `'static`,
    /// so the future must own the host, which only the app can clone. It is not
    /// `data_state()`-shaped: the refresh reads the transport snapshot and a key.
    fn spawn_codex_catalog_refresh(
        &self,
        target: CodexCatalogTarget,
        client_version: NormalizedCodexClientVersion,
    );

    // ---------------------------------------------------------------------
    // The catalogue reads that migrate credentials
    // ---------------------------------------------------------------------

    /// The provider's active endpoints, every stale credential envelope migrated.
    /// Not the `data()` read, which leaves each row's `proxy` sealed: both readers
    /// here open the rows through the app, so a failed migration drops the read
    /// instead of publishing a half-projected row.
    fn list_provider_catalog_endpoints_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    /// As above, for the provider's keys.
    ///
    /// The console reads `auth_type`, the masked label (which needs the opened
    /// `auth_config`) and the per-format health, so a sealed row is not enough.
    fn list_provider_catalog_keys_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // Two app-owned leaves, injected
    // ---------------------------------------------------------------------

    /// The local URL the public API serves one api format on, or `"/"`.
    /// The table belongs to the app's route registry, which also mounts the routes it
    /// describes: a second table would advertise a path the router does not serve.
    fn api_format_local_path(&self, api_format: &str) -> &'static str;

    /// The app's local HTTP error envelope: trace header, control-route-class
    /// header, browser-security headers and, for Claude requests, Claude framing.
    /// Only the stateless-policy rejection uses it here; re-deriving it would copy
    /// the app's header boundary. `None` means "could not build it".
    fn local_http_error_response(
        &self,
        trace_id: &str,
        control_decision: Option<&GatewayControlDecision>,
        status_code: http::StatusCode,
        message: &str,
    ) -> Option<Response<Body>>;
}
