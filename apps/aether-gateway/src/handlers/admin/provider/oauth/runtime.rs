//! OAuth runtime endpoint selection and post-write account refresh: a shim over
//! `aether_admin_provider::oauth_quota::runtime`.
//!
//! Wave 4c moved the module — which endpoint a provider's OAuth/quota work runs
//! against, and the one-key account refresh a credential write kicks off — into
//! the crate. Everything but [`spawn_provider_oauth_account_state_refresh_after_update`]
//! is a glob re-export.
//!
//! # Why the spawn helper stays here
//!
//! Its body is `spawn_fire_and_forget(task_key, async move { … })`, and the
//! future owns an `AppState` so it can outlive the request that started it. A
//! crate that cannot name `AppState` therefore cannot write that future, and the
//! alternative — a `Clone`-bounded `ProviderHost` — would have pushed a bound onto
//! every caller of `provision_provider_oauth_token_payload_for_provider`, which
//! would break the `H: ProviderHost + ?Sized` dispatch code. So the spawn stays
//! here, taking the owned handle, and the *crate* reaches it through
//! `ProviderHost::spawn_provider_oauth_account_state_refresh_after_update`.
//!
//! Keeping the free function as well is deliberate: `oauth/dispatch/device/xai.rs`
//! already calls it with `state.cloned_app()`, and this wave may not edit that
//! file.

use aether_admin_api::AdminAppState;

pub(crate) use aether_admin_provider::oauth_quota::runtime::*;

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
    crate::task_runtime::spawn_fire_and_forget(
        crate::task_runtime::TASK_KEY_PROVIDER_OAUTH_ACCOUNT_REFRESH,
        async move {
            let _ = aether_admin_provider::oauth_quota::runtime::refresh_provider_oauth_account_state_after_update(
                &AdminAppState::new(&app),
                &provider,
                &key_id,
                proxy_override.as_ref(),
            )
            .await;
        },
    );
}
