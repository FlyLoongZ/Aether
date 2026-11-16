//! The borrowed host handle every admin handler carries.

use aether_contracts::ContractError;
use aether_data_contracts::repository::wallet::{
    AdjustWalletBalanceInBatchInput, AdminUserWalletBalanceBatchUserOutcome,
    PrepareAdminUserWalletBalanceBatchInput, PrepareAdminUserWalletBalanceBatchOutcome,
};
use axum::body::Body;

use crate::AdminHostCore;

/// A borrowed handle to the admin host. `H` is the process the handler runs in;
/// the gateway pins it to `AppState` with a type alias, so call sites keep
/// spelling `AdminAppState<'_>`. `Copy` and `Clone` are hand-written because a
/// derived impl would require `H: Copy`.
pub struct AdminAppState<'a, H: AdminHostCore + ?Sized> {
    host: &'a H,
}

impl<'a, H: AdminHostCore + ?Sized> Clone for AdminAppState<'a, H> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, H: AdminHostCore + ?Sized> Copy for AdminAppState<'a, H> {}

impl<'a, H: AdminHostCore + ?Sized> AdminAppState<'a, H> {
    pub fn new(host: &'a H) -> Self {
        Self { host }
    }

    /// The host behind this handle.
    ///
    /// Named `app` because that is the field name call sites read it as.
    pub fn app(&self) -> &H {
        self.host
    }

    /// An owned host handle, for tasks that outlive the request.
    ///
    /// Only callable when `H: Sized + Clone`; the trait itself is `?Sized` so
    /// `&dyn AdminHostCore` hosts stay expressible.
    pub fn cloned_app(&self) -> H
    where
        H: Sized + Clone,
    {
        self.host.clone()
    }

    pub async fn get_admin_user_wallet_balance_batch(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        request_fingerprint: &str,
    ) -> Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, ContractError> {
        self.host
            .get_admin_user_wallet_balance_batch(
                admin_user_id,
                idempotency_key,
                request_fingerprint,
            )
            .await
    }

    pub async fn prepare_admin_user_wallet_balance_batch(
        &self,
        input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> Result<PrepareAdminUserWalletBalanceBatchOutcome, ContractError> {
        self.host
            .prepare_admin_user_wallet_balance_batch(input)
            .await
    }

    pub async fn record_admin_user_wallet_balance_batch_failure(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        user_id: &str,
        reason: &str,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, ContractError> {
        self.host
            .record_admin_user_wallet_balance_batch_failure(
                admin_user_id,
                idempotency_key,
                user_id,
                reason,
            )
            .await
    }

    pub async fn adjust_admin_user_wallet_balance_batch_user(
        &self,
        input: AdjustWalletBalanceInBatchInput,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, ContractError> {
        self.host
            .adjust_admin_user_wallet_balance_batch_user(input)
            .await
    }
}

impl<'a, H: AdminHostCore + ?Sized> AsRef<H> for AdminAppState<'a, H> {
    fn as_ref(&self) -> &H {
        self.host
    }
}

/// The handle is transparent over the host: `state.<method>(..)` resolves to the
/// host's own methods, and the app's admin-only extensions live on `AppState` and
/// are reached through here, since an inherent impl across the alias is `E0116`.
/// `DerefMut` is deliberately absent; every admin operation takes `&self`.
impl<'a, H: AdminHostCore + ?Sized> std::ops::Deref for AdminAppState<'a, H> {
    type Target = H;

    fn deref(&self) -> &Self::Target {
        self.host
    }
}

/// The response body an admin route may hand back.
pub type AdminRouteResponse = axum::http::Response<Body>;

/// The result type every admin route returns.
///
/// Parameterised on the error: this crate returns [`ContractError`], the app its own
/// `GatewayError`, and the default keeps the crate-side spelling unchanged.
pub type AdminRouteResult<E = ContractError> = Result<Option<AdminRouteResponse>, E>;
