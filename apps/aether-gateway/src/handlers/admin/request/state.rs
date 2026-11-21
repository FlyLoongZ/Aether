//! The admin host handle and the admin route result.
//!
//! `AdminAppState` is [`aether_admin_api::AdminAppState`] pinned to this process:
//!
//! ```ignore
//! type AdminAppState<'a> = aether_admin_api::AdminAppState<'a, AppState>;
//! ```
//!
//! The crate `Deref`s the handle to `AppState`, so every `state.<method>(..)` reaches
//! `AppState`'s own method; an inherent impl through the alias would be `E0116`, a
//! foreign trait impl on it `E0117`. `AdminHostCore for AppState` is the only place
//! that says this process is the admin host.

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::wallet::{
    AdjustWalletBalanceInBatchInput, AdminUserWalletBalanceBatchUserOutcome,
    PrepareAdminUserWalletBalanceBatchInput, PrepareAdminUserWalletBalanceBatchOutcome,
};
use aether_admin_api::AdminData;
use aether_runtime_state::RuntimeState;

use crate::{AppState, GatewayError};

/// The admin host handle, pinned to this process.
pub(crate) use crate::admin_api::AdminAppState;

/// `AppState` is the admin host. Every method here is a delegation to the
/// existing inherent method, with the error narrowed to the cross-crate contract
/// once at the boundary. `cfg(test)` behaviour stays in the inherent methods:
/// none of it may cross into `aether-admin-api`.
impl aether_admin_api::AdminHostCore for AppState {
    fn data(&self) -> &AdminData {
        AdminData::from_ref(self.data.as_ref())
    }

    fn runtime(&self) -> &RuntimeState {
        self.runtime_state.as_ref()
    }

    fn get_admin_user_wallet_balance_batch<'a>(
        &'a self,
        admin_user_id: &'a str,
        idempotency_key: &'a str,
        request_fingerprint: &'a str,
    ) -> impl Future<Output = Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::get_admin_user_wallet_balance_batch(
                self,
                admin_user_id,
                idempotency_key,
                request_fingerprint,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn prepare_admin_user_wallet_balance_batch<'a>(
        &'a self,
        input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> impl Future<Output = Result<PrepareAdminUserWalletBalanceBatchOutcome, ContractError>> + Send + 'a
    {
        async move {
            AppState::prepare_admin_user_wallet_balance_batch(self, input)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn record_admin_user_wallet_balance_batch_failure<'a>(
        &'a self,
        admin_user_id: &'a str,
        idempotency_key: &'a str,
        user_id: &'a str,
        reason: &'a str,
    ) -> impl Future<Output = Result<AdminUserWalletBalanceBatchUserOutcome, ContractError>> + Send + 'a
    {
        async move {
            AppState::record_admin_user_wallet_balance_batch_failure(
                self,
                admin_user_id,
                idempotency_key,
                user_id,
                reason,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn adjust_admin_user_wallet_balance_batch_user<'a>(
        &'a self,
        input: AdjustWalletBalanceInBatchInput,
    ) -> impl Future<Output = Result<AdminUserWalletBalanceBatchUserOutcome, ContractError>> + Send + 'a
    {
        async move {
            AppState::adjust_admin_user_wallet_balance_batch_user(self, input)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }
}

pub(crate) use crate::admin_api::AdminRouteResult;
