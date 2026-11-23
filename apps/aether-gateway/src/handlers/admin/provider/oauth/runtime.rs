//! OAuth runtime endpoint selection and post-write account refresh: a shim over
//! `aether_domain_provider::oauth_quota::runtime`, all glob re-export but
//! [`spawn_provider_oauth_account_state_refresh_after_update`].
//!
//! Its body is `spawn_fire_and_forget(task_key, async move { … })` and the future owns an
//! `AppState`, so it must outlive the request that started it. A crate that cannot name
//! `AppState` cannot write that future; the alternative, a `Clone`-bounded `ProviderHost`,
//! would push a bound onto every caller of
//! `provision_provider_oauth_token_payload_for_provider`. The crate reaches the spawn
//! through `ProviderHost::spawn_provider_oauth_account_state_refresh_after_update`, and
//! `oauth/dispatch/device/xai.rs` still calls the free function.

use aether_admin_api::AdminAppState;

use aether_contracts::ProxySnapshot;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogProvider;

/// Fire-and-forget: refresh one account's quota state after a credential write.
///
/// `app` is the owned handle the caller got from `AdminAppState::cloned_app()`.
pub(crate) fn spawn_provider_oauth_account_state_refresh_after_update(
    app: crate::AppState,
    provider: StoredProviderCatalogProvider,
    key_id: String,
    proxy_override: Option<ProxySnapshot>,
) {
    aether_task_runtime::spawn_fire_and_forget(
        aether_task_runtime::registry::TASK_KEY_PROVIDER_OAUTH_ACCOUNT_REFRESH,
        async move {
            let _ = aether_domain_provider::oauth_quota::runtime::refresh_provider_oauth_account_state_after_update(
                &AdminAppState::new(&app),
                &provider,
                &key_id,
                proxy_override.as_ref(),
            )
            .await;
        },
    );
}
