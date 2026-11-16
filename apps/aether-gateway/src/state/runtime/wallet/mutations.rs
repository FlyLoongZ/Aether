use aether_data_contracts::repository::wallet::{
    AdjustWalletBalanceInput, CompleteAdminWalletRefundInput, CreateManualWalletRechargeInput,
    CreditAdminPaymentOrderInput, FailAdminWalletRefundInput, ProcessAdminWalletRefundInput,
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

    pub(crate) async fn process_admin_wallet_refund(
        &self,
        input: ProcessAdminWalletRefundInput,
    ) -> Result<
        Option<
            WalletMutationOutcome<(
                aether_data_contracts::repository::wallet::StoredWalletSnapshot,
                aether_data_contracts::repository::wallet::StoredAdminWalletRefund,
                aether_data_contracts::repository::wallet::StoredAdminWalletTransaction,
            )>,
        >,
        GatewayError,
    > {
        let outcome = self
            .data
            .process_admin_wallet_refund(input)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if matches!(outcome, Some(WalletMutationOutcome::Applied(_))) {
            self.invalidate_auth_context_cache();
        }
        Ok(outcome)
    }

    pub(crate) async fn complete_admin_wallet_refund(
        &self,
        input: CompleteAdminWalletRefundInput,
    ) -> Result<
        Option<
            WalletMutationOutcome<
                aether_data_contracts::repository::wallet::StoredAdminWalletRefund,
            >,
        >,
        GatewayError,
    > {
        self.data
            .complete_admin_wallet_refund(input)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn fail_admin_wallet_refund(
        &self,
        input: FailAdminWalletRefundInput,
    ) -> Result<
        Option<
            WalletMutationOutcome<(
                aether_data_contracts::repository::wallet::StoredWalletSnapshot,
                aether_data_contracts::repository::wallet::StoredAdminWalletRefund,
                Option<aether_data_contracts::repository::wallet::StoredAdminWalletTransaction>,
            )>,
        >,
        GatewayError,
    > {
        let outcome = self
            .data
            .fail_admin_wallet_refund(input)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if matches!(
            outcome,
            Some(WalletMutationOutcome::Applied((_, _, Some(_))))
        ) {
            self.invalidate_auth_context_cache();
        }
        Ok(outcome)
    }

    pub(crate) async fn expire_admin_payment_order(
        &self,
        order_id: &str,
    ) -> Result<
        Option<
            WalletMutationOutcome<(
                aether_data_contracts::repository::wallet::StoredAdminPaymentOrder,
                bool,
            )>,
        >,
        GatewayError,
    > {
        self.data
            .expire_admin_payment_order(order_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn fail_admin_payment_order(
        &self,
        order_id: &str,
    ) -> Result<
        Option<
            WalletMutationOutcome<
                aether_data_contracts::repository::wallet::StoredAdminPaymentOrder,
            >,
        >,
        GatewayError,
    > {
        self.data
            .fail_admin_payment_order(order_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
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
