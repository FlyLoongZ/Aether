//! The capabilities this family needs from the process it runs in.
//!
//! `H` is deliberately a generic: the only implementor is the gateway's
//! `AppState`, and that impl lives in
//! `apps/aether-gateway/src/handlers/public/support/catalog/host.rs` because only
//! the binary knows what a process is.
//!
//! # The rule, applied
//!
//! "Anything a handler can reach through [`aether_admin_api::AdminHostCore::data`],
//! [`aether_admin_api::AdminHostCore::runtime`] or a supertrait of this one does
//! not go on this trait."
//!
//! The supertraits were chosen to make that true:
//!
//! * [`PublicWalletHost`] is a supertrait because the dashboard's fourth card is
//!   `build_wallet_balance_payload_for_user`, whose only bound is that host. It
//!   brings `PublicAuthHost` (the four dashboard entry points all start from
//!   `auth_session::resolve_authenticated_local_user`), `UsersHost`
//!   (`resolve_auth_user_summaries_by_ids`, the recent-requests username join)
//!   and `BillingHost` (two reads that are already its contract, worded for the
//!   admin billing surfaces and answered by the same `AppState` methods:
//!   `find_wallet` — the dashboard's wallet card — and
//!   `list_provider_catalog_providers` — the provider-status strip, whose app
//!   body opens each provider's credential envelope, so it is not a `data()`
//!   call).
//! * [`CodexCatalogRuntime`] is a supertrait because the Codex remote catalogue
//!   *is* that trait's contract: `load_codex_catalogs` takes
//!   `&(impl CodexCatalogRuntime + ?Sized)`, and the app already implements the
//!   trait for `AppState` in `state/integrations.rs`. Its cache timings are the
//!   process's (`codex_catalog_timings` is `#[cfg(test)]`-compressed in the app's
//!   own test build) and its credential-scope read decrypts a provider key, so
//!   neither can be re-derived here. Naming the existing trait is cheaper and
//!   more honest than forwarding its seven methods one by one.
//!
//! `BillingHost` and `UsersHost` both declare `find_wallet`; this crate names the
//! `BillingHost` one explicitly at its call site — the same disambiguation
//! `aether-public-wallet` documents, and both are the same `AppState::find_wallet`.
//! `list_provider_catalog_providers` is declared by `BillingHost` only in this
//! supertrait set (`ProviderHost` has it too, but that trait is not a supertrait
//! here), so the call site names `BillingHost` for the same reason.
//!
//! # What is left, and why
//!
//! Three methods.
//!
//! 1. **`has_auth_user_data_reader`.** `AppState` short-circuits its own test
//!    build to `auth_user_store`:
//!
//!    ```ignore
//!    pub fn has_auth_user_data_reader(&self) -> bool {
//!        #[cfg(test)]
//!        if self.auth_user_store.is_some() {
//!            return true;
//!        }
//!        self.data.has_user_reader()
//!    }
//!    ```
//!
//!    The recent-requests handler uses the predicate to decide whether to fall
//!    back to the audit row's stale `username`, and
//!    `tests/frontdoor/public_support/dashboard.rs::…_with_auth_user_fallback`
//!    asserts the *other* branch. `cfg(test)` is invisible across a crate
//!    boundary, so `data().has_user_reader()` here would flip that test.
//! 2. **`dashboard_response_cache`.** The three serialized-payload caches are
//!    `AppState`-local process memory (`Arc<DashboardResponseCache>`), keyed by
//!    endpoint plus query. The type is `aether-gateway-cache`'s, so the crate can
//!    name it and take a reference — the same shape `ObservabilityHost::
//!    overview_total_cache` uses.
//! 3. **`spawn_codex_catalog_refresh`.** The one `tokio::spawn` in this family.
//!    `refresh_codex_catalog_target` is generic over `R: CodexCatalogRuntime +
//!    ?Sized` and takes `&R`; `tokio::spawn` needs `'static`, and a handler only
//!    holds `&H`. The future therefore has to own the host, which means the
//!    *clone* has to happen on the side that knows the concrete type. See the
//!    method for the full argument — in particular why this is not
//!    `data_state()`-shaped: the refresh reads the transport snapshot, the
//!    strong credential scope (which decrypts a key) and executes a real
//!    upstream plan, none of which is data-layer state.

use aether_gateway_cache::DashboardResponseCache;
use aether_model_fetch::{CodexCatalogRuntime, CodexCatalogTarget, NormalizedCodexClientVersion};
use aether_public_wallet::PublicWalletHost;

/// What a public catalogue or dashboard handler may ask of the process it runs
/// in.
///
/// [`PublicWalletHost`] is a supertrait because the dashboard renders the wallet
/// balance payload, and [`CodexCatalogRuntime`] because the Codex model listing
/// is that runtime's own contract. Both have impls for `AppState` already, so
/// this trait costs the app three methods.
///
/// Handlers take the host itself (`state: &H where H: CatalogHost`) rather than
/// an `AdminAppState<'_, H>` wrapper: every method this family calls is on `H` or
/// on a supertrait of it.
pub trait CatalogHost: PublicWalletHost + CodexCatalogRuntime {
    /// Whether an auth-user read backend is present.
    ///
    /// The recent-requests handler falls back to the audit row's stale
    /// `username` when this is `false`. `AppState`'s answer is `cfg(test)`-aware
    /// (its own test build also counts the in-memory `auth_user_store`), so the
    /// predicate has to be the host's; `data().has_user_reader()` would answer
    /// `false` inside the app's own test build and flip
    /// `…_with_auth_user_fallback`.
    fn has_auth_user_data_reader(&self) -> bool;

    /// The serialized dashboard payload caches.
    ///
    /// Three windows live in one map — the aggregate stats panel, the daily
    /// series and the provider status strip — keyed by endpoint plus query. The
    /// payloads are stored as `Bytes` so a hit hands the response body the same
    /// allocation.
    fn dashboard_response_cache(&self) -> &DashboardResponseCache;

    /// Refresh one stale Codex source catalogue in the background.
    ///
    /// # Why this is a port and not an in-crate `tokio::spawn`
    ///
    /// `aether_model_fetch::refresh_codex_catalog_target` is
    /// `async fn refresh<R: CodexCatalogRuntime + ?Sized>(runtime: &R, …)`, and
    /// the route handler holds `state: &H`. `tokio::spawn` requires `'static`, so
    /// the spawned future must *own* the host — which means cloning it — and only
    /// the app knows the concrete type to clone.
    ///
    /// It is also not `data_state()`-shaped (the pattern
    /// `ObservabilityHost::data_state` established for tasks that outlive the
    /// request): the refresh reads the provider transport snapshot
    /// (`read_codex_catalog_transport_snapshot`), the strong credential scope
    /// (`read_codex_catalog_credential_scope_strong`, which decrypts a provider
    /// key) and executes a real upstream request
    /// (`execute_model_fetch_execution_plan`), then writes through the runtime KV
    /// lane. A `GatewayDataState` handle would answer none of that; the refresh
    /// would need the `AppState`-local caches, the key ring and the process's
    /// catalog timings too.
    ///
    /// This is the family's only `tokio::spawn`. The stale targets are already
    /// bounded upstream (`CODEX_CATALOG_MAX_STALE_REFRESHES_PER_LOAD`), and the
    /// caller ignores the result exactly as before.
    fn spawn_codex_catalog_refresh(
        &self,
        target: CodexCatalogTarget,
        client_version: NormalizedCodexClientVersion,
    );
}
