//! `impl CatalogHost for AppState`.
//!
//! The single place that says "this process is the public catalogue host". Three
//! methods, because everything else the family reaches is already answered:
//!
//! * `PublicWalletHost` (a supertrait) has its impl in `support/wallet/host.rs`,
//!   and it brings `PublicAuthHost` → `UsersHost` → `AdminHostCore` and
//!   `BillingHost` with it.
//! * `CodexCatalogRuntime` (a supertrait) has its impl in
//!   `state/integrations.rs`, together with the `#[cfg(test)]`-compressed cache
//!   timings and the credential-scope decrypt.
//!
//! # `has_auth_user_data_reader`
//!
//! Forwards to the inherent `AppState::has_auth_user_data_reader`, which is
//! `cfg(test)`-aware: its own test build also counts the in-memory
//! `auth_user_store`. That escape has to stay on this side of the boundary —
//! `cfg(test)` is invisible in the crate — and the recent-requests handler's
//! stale-`username` fallback plus
//! `tests/frontdoor/public_support/dashboard.rs::gateway_handles_dashboard_recent_requests_with_auth_user_fallback`
//! both read it.
//!
//! # `dashboard_response_cache`
//!
//! The field is `Arc<DashboardResponseCache>`; the trait hands out `&DashboardResponseCache`,
//! so the impl is one `.as_ref()`. Same shape as
//! `ObservabilityHost::overview_total_cache`.
//!
//! # `spawn_codex_catalog_refresh`
//!
//! The family's one `tokio::spawn`. `aether_model_fetch::refresh_codex_catalog_target`
//! takes `&R` and `tokio::spawn` needs `'static`, so the future must own the
//! host: the clone happens here, where `AppState` is nameable, and the crate
//! never sees the concrete type. The refused alternative was
//! `data_state()`-shaped — the refresh reads the transport snapshot, the strong
//! credential scope (which decrypts a provider key) and executes a real upstream
//! plan, so a `GatewayDataState` handle answers none of it.

use aether_gateway_cache::DashboardResponseCache;
use aether_model_fetch::{CodexCatalogTarget, NormalizedCodexClientVersion};
use aether_public_catalog::CatalogHost;

use crate::AppState;

impl CatalogHost for AppState {
    fn has_auth_user_data_reader(&self) -> bool {
        AppState::has_auth_user_data_reader(self)
    }

    fn dashboard_response_cache(&self) -> &DashboardResponseCache {
        self.dashboard_response_cache.as_ref()
    }

    fn spawn_codex_catalog_refresh(
        &self,
        target: CodexCatalogTarget,
        client_version: NormalizedCodexClientVersion,
    ) {
        let state = self.clone();
        tokio::spawn(async move {
            aether_model_fetch::refresh_codex_catalog_target(&state, &target, &client_version)
                .await;
        });
    }
}
