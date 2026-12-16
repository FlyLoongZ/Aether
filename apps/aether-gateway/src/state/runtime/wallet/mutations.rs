use aether_data_contracts::repository::wallet::{
    AdjustWalletBalanceInput, CreateManualWalletRechargeInput, CreditAdminPaymentOrderInput,
    WalletMutationOutcome,
};

use crate::{AppState, GatewayError};

impl AppState {
    pub(crate) async fn adjust_wallet_balance(
        &self,
        input: AdjustWalletBalanceInput,
    ) -> Result<
        Option<(
            aether_data_contracts::repository::wallet::StoredWalletSnapshot,
            Option<aether_data_contracts::repository::wallet::StoredAdminWalletTransaction>,
        )>,
        GatewayError,
    > {
        let result = self
            .data
            .adjust_wallet_balance(input)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if result.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(result)
    }

    pub(crate) async fn create_manual_wallet_recharge(
        &self,
        input: CreateManualWalletRechargeInput,
    ) -> Result<
        Option<(
            aether_data_contracts::repository::wallet::StoredWalletSnapshot,
            aether_data_contracts::repository::wallet::StoredAdminPaymentOrder,
        )>,
        GatewayError,
    > {
        let result = self
            .data
            .create_manual_wallet_recharge(input)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if result.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(result)
    }
    pub(crate) async fn credit_admin_payment_order(
        &self,
        input: CreditAdminPaymentOrderInput,
    ) -> Result<
        Option<
            WalletMutationOutcome<(
                aether_data_contracts::repository::wallet::StoredAdminPaymentOrder,
                bool,
            )>,
        >,
        GatewayError,
    > {
        let outcome = self
            .data
            .credit_admin_payment_order(input)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if matches!(outcome, Some(WalletMutationOutcome::Applied((_, true)))) {
            self.invalidate_auth_context_cache();
        }
        Ok(outcome)
    }
}
