//! The host capabilities the admin handler surface needs.

use std::future::Future;
use std::ops::Deref;

use aether_contracts::ContractError;
use aether_data_contracts::repository::wallet::{
    AdjustWalletBalanceInBatchInput, AdminUserWalletBalanceBatchUserOutcome,
    PrepareAdminUserWalletBalanceBatchInput, PrepareAdminUserWalletBalanceBatchOutcome,
};
use aether_gateway_data::GatewayDataState;
use aether_runtime_state::RuntimeState;

/// The data-layer facade as seen by admin handlers.
///
/// The concrete `GatewayDataState` stays behind this transparent wrapper so the
/// host trait does not make the data-layer type part of its public surface.
#[repr(transparent)]
pub struct AdminData(GatewayDataState);

impl AdminData {
    /// Reinterpret a shared data-layer reference as the admin view.
    ///
    /// `AdminData` is `repr(transparent)` over `GatewayDataState` and carries no
    /// extra state, so the cast preserves layout and provenance.
    pub fn from_ref(state: &GatewayDataState) -> &Self {
        // SAFETY: `AdminData` is a transparent single-field wrapper.
        unsafe { &*(state as *const GatewayDataState as *const Self) }
    }
}

impl Deref for AdminData {
    type Target = GatewayDataState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What an admin handler may ask of the process it runs in. Kept narrow: adding a method
/// obliges every host in every test to answer it, and family capabilities get their own
/// traits. Errors are [`ContractError`]; the wallet methods spell `impl Future + Send`
/// because `async fn` in a trait does not promise `Send`.
pub trait AdminHostCore: Send + Sync {
    /// The data-layer facade: repositories, caches, and request-scoped data.
    fn data(&self) -> &AdminData;

    /// The runtime-state backends (cache / queue / epoch).
    fn runtime(&self) -> &RuntimeState;

    /// Look up an admin wallet-batch idempotency record.
    fn get_admin_user_wallet_balance_batch<'a>(
        &'a self,
        admin_user_id: &'a str,
        idempotency_key: &'a str,
        request_fingerprint: &'a str,
    ) -> impl Future<Output = Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, ContractError>>
           + Send
           + 'a;

    /// Prepare (or replay) an admin wallet-batch idempotency record.
    fn prepare_admin_user_wallet_balance_batch<'a>(
        &'a self,
        input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> impl Future<Output = Result<PrepareAdminUserWalletBalanceBatchOutcome, ContractError>> + Send + 'a;

    /// Record that one user of an admin wallet batch failed.
    fn record_admin_user_wallet_balance_batch_failure<'a>(
        &'a self,
        admin_user_id: &'a str,
        idempotency_key: &'a str,
        user_id: &'a str,
        reason: &'a str,
    ) -> impl Future<Output = Result<AdminUserWalletBalanceBatchUserOutcome, ContractError>> + Send + 'a;

    /// Apply one user's adjustment inside a prepared admin wallet batch.
    fn adjust_admin_user_wallet_balance_batch_user<'a>(
        &'a self,
        input: AdjustWalletBalanceInBatchInput,
    ) -> impl Future<Output = Result<AdminUserWalletBalanceBatchUserOutcome, ContractError>> + Send + 'a;
}
