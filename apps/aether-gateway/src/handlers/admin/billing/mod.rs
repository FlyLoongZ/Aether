//! The billing family: a thin shim over `aether-admin-billing`.
//!
//! Everything this module used to own — 7,709 lines of route dispatch, payload
//! shaping, gateway-secret rotation, refund orchestration and report generation —
//! now lives in [`aether_admin_billing`]. What is left here is the only part that
//! has to know about this process:
//!
//! * the re-exports, so `crate::handlers::admin::billing::…` call sites did not
//!   move;
//! * `impl BillingHost for AppState`, the single place that says "this process is
//!   the billing host";
//! * the one family test that needs both an `AppState` host and the app's own
//!   `aether_crypto::DEVELOPMENT_ENCRYPTION_KEY` fixture. The rest of the family's
//!   tests live where they always did — `src/tests/control/admin/{wallets,
//!   payments,billing}.rs` — and drive `AppState` through its in-memory stores;
//!   they never named this module.
//!
//! # Why every method's body is one `map_err`
//!
//! The crate returns [`aether_contracts::ContractError`]; the app returns its own
//! `GatewayError`. [`GatewayError::into_contract_error`] is the only conversion
//! that preserves `Client { status }`, so each delegation narrows the error there
//! and nowhere else. Reach for `AppState::x(self, …)` rather than `self.x(…)` on
//! purpose: the fully-qualified form keeps each delegation one readable line and
//! stops a future inherent method from being mistaken for the trait's.

use std::future::Future;

use aether_admin_billing::{BillingHost, GatewayAdminPaymentCallbackView};
use aether_contracts::ContractError;
use aether_data_contracts::repository::billing::{
    AdminBillingCollectorRecord, AdminBillingCollectorWriteInput, AdminBillingPresetApplyResult,
    AdminBillingRuleRecord, AdminBillingRuleWriteInput, BillingPlanRecord, BillingPlanWriteInput,
    UserDailyQuotaAvailabilityRecord,
};
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogProvider;
use aether_data_contracts::repository::users::StoredUserAuthRecord;
use aether_data_contracts::repository::wallet::{
    AdminWalletPaymentOrderRecord, AdminWalletRefundRecord, AdminWalletTransactionRecord,
    StoredAdminWalletRefund, StoredAdminWalletRefundRequestItem, StoredAdminWalletTransaction,
    StoredWalletSnapshot, WalletLookupKey,
};
use aether_gateway_data::LocalMutationOutcome;
use axum::body::Body;
use axum::response::Response;

use crate::{AdminWalletMutationOutcome, AppState, GatewayError};

// The values the rest of the app reaches through this path. Everything else the
// family exports was internal to it and stayed internal.
pub(crate) use aether_admin_billing::maybe_build_local_admin_billing_routes_response;

#[cfg(test)]
mod tests;

/// `AppState` is the billing host.
impl BillingHost for AppState {
    // --- reads and writes with in-memory test stores ----------------------

    fn find_wallet<'a>(
        &'a self,
        lookup: WalletLookupKey<'a>,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a {
        async move {
            AppState::find_wallet(self, lookup)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn find_wallet_refund<'a>(
        &'a self,
        wallet_id: &'a str,
        refund_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminWalletRefund>, ContractError>> + Send + 'a
    {
        async move {
            AppState::find_wallet_refund(self, wallet_id, refund_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn find_user_auth_by_id<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::find_user_auth_by_id(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn find_admin_wallet_transaction<'a>(
        &'a self,
        wallet_id: &'a str,
        transaction_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminWalletTransaction>, ContractError>> + Send + 'a
    {
        async move {
            AppState::find_admin_wallet_transaction(self, wallet_id, transaction_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_wallet_transactions<'a>(
        &'a self,
        wallet_id: &'a str,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<StoredAdminWalletTransaction>, u64), ContractError>> + Send + 'a
    {
        async move {
            AppState::list_admin_wallet_transactions(self, wallet_id, limit, offset)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_wallet_refunds<'a>(
        &'a self,
        wallet_id: &'a str,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<AdminWalletRefundRecord>, u64), ContractError>> + Send + 'a
    {
        async move {
            AppState::list_admin_wallet_refunds(self, wallet_id, limit, offset)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_wallet_refund_requests<'a>(
        &'a self,
        status: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<StoredAdminWalletRefundRequestItem>, u64), ContractError>>
           + Send
           + 'a {
        async move {
            AppState::list_admin_wallet_refund_requests(self, status, limit, offset)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_payment_orders<'a>(
        &'a self,
        status: Option<&'a str>,
        payment_method: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<Option<(Vec<AdminWalletPaymentOrderRecord>, u64)>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::list_admin_payment_orders(self, status, payment_method, limit, offset)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_payment_callbacks<'a>(
        &'a self,
        payment_method: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<
        Output = Result<Option<(Vec<GatewayAdminPaymentCallbackView>, u64)>, ContractError>,
    > + Send
           + 'a {
        async move {
            AppState::list_admin_payment_callbacks(self, payment_method, limit, offset)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn read_admin_payment_order<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<
        Output = Result<AdminWalletMutationOutcome<AdminWalletPaymentOrderRecord>, ContractError>,
    > + Send
           + 'a {
        async move {
            AppState::read_admin_payment_order(self, order_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_expire_payment_order<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<
        Output = Result<
            AdminWalletMutationOutcome<(AdminWalletPaymentOrderRecord, bool)>,
            ContractError,
        >,
    > + Send
           + 'a {
        async move {
            AppState::admin_expire_payment_order(self, order_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_fail_payment_order<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<
        Output = Result<AdminWalletMutationOutcome<AdminWalletPaymentOrderRecord>, ContractError>,
    > + Send
           + 'a {
        async move {
            AppState::admin_fail_payment_order(self, order_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn admin_credit_payment_order<'a>(
        &'a self,
        order_id: &'a str,
        gateway_order_id: Option<&'a str>,
        pay_amount: Option<f64>,
        pay_currency: Option<&'a str>,
        exchange_rate: Option<f64>,
        gateway_response_patch: Option<serde_json::Value>,
        operator_id: Option<&'a str>,
    ) -> impl Future<
        Output = Result<
            AdminWalletMutationOutcome<(AdminWalletPaymentOrderRecord, bool)>,
            ContractError,
        >,
    > + Send
           + 'a {
        async move {
            AppState::admin_credit_payment_order(
                self,
                order_id,
                gateway_order_id,
                pay_amount,
                pay_currency,
                exchange_rate,
                gateway_response_patch,
                operator_id,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn admin_adjust_wallet_balance<'a>(
        &'a self,
        wallet_id: &'a str,
        amount_usd: f64,
        balance_type: &'a str,
        operator_id: Option<&'a str>,
        description: Option<&'a str>,
        clamp_deduction_to_available_balance: bool,
    ) -> impl Future<
        Output = Result<
            Option<(StoredWalletSnapshot, Option<AdminWalletTransactionRecord>)>,
            ContractError,
        >,
    > + Send
           + 'a {
        async move {
            AppState::admin_adjust_wallet_balance(
                self,
                wallet_id,
                amount_usd,
                balance_type,
                operator_id,
                description,
                clamp_deduction_to_available_balance,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_complete_wallet_refund<'a>(
        &'a self,
        wallet_id: &'a str,
        refund_id: &'a str,
        gateway_refund_id: Option<&'a str>,
        payout_reference: Option<&'a str>,
        payout_proof: Option<serde_json::Value>,
    ) -> impl Future<
        Output = Result<AdminWalletMutationOutcome<AdminWalletRefundRecord>, ContractError>,
    > + Send
           + 'a {
        async move {
            AppState::admin_complete_wallet_refund(
                self,
                wallet_id,
                refund_id,
                gateway_refund_id,
                payout_reference,
                payout_proof,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_fail_wallet_refund<'a>(
        &'a self,
        wallet_id: &'a str,
        refund_id: &'a str,
        reason: &'a str,
        operator_id: Option<&'a str>,
    ) -> impl Future<
        Output = Result<
            AdminWalletMutationOutcome<(
                StoredWalletSnapshot,
                AdminWalletRefundRecord,
                Option<AdminWalletTransactionRecord>,
            )>,
            ContractError,
        >,
    > + Send
           + 'a {
        async move {
            AppState::admin_fail_wallet_refund(self, wallet_id, refund_id, reason, operator_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_process_wallet_refund<'a>(
        &'a self,
        wallet_id: &'a str,
        refund_id: &'a str,
        operator_id: Option<&'a str>,
    ) -> impl Future<
        Output = Result<
            AdminWalletMutationOutcome<(
                StoredWalletSnapshot,
                AdminWalletRefundRecord,
                AdminWalletTransactionRecord,
            )>,
            ContractError,
        >,
    > + Send
           + 'a {
        async move {
            AppState::admin_process_wallet_refund(self, wallet_id, refund_id, operator_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_create_manual_wallet_recharge<'a>(
        &'a self,
        wallet_id: &'a str,
        amount_usd: f64,
        payment_method: &'a str,
        operator_id: Option<&'a str>,
        description: Option<&'a str>,
    ) -> impl Future<
        Output = Result<
            Option<(StoredWalletSnapshot, AdminWalletPaymentOrderRecord)>,
            ContractError,
        >,
    > + Send
           + 'a {
        async move {
            AppState::admin_create_manual_wallet_recharge(
                self,
                wallet_id,
                amount_usd,
                payment_method,
                operator_id,
                description,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_billing_rules<'a>(
        &'a self,
        task_type: Option<&'a str>,
        is_enabled: Option<bool>,
        page: u32,
        page_size: u32,
    ) -> impl Future<Output = Result<Option<(Vec<AdminBillingRuleRecord>, u64)>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::list_admin_billing_rules(self, task_type, is_enabled, page, page_size)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn read_admin_billing_rule<'a>(
        &'a self,
        rule_id: &'a str,
    ) -> impl Future<Output = Result<Option<AdminBillingRuleRecord>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_admin_billing_rule(self, rule_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn create_admin_billing_rule<'a>(
        &'a self,
        input: &'a AdminBillingRuleWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<AdminBillingRuleRecord>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::create_admin_billing_rule(self, input)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_admin_billing_rule<'a>(
        &'a self,
        rule_id: &'a str,
        input: &'a AdminBillingRuleWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<AdminBillingRuleRecord>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::update_admin_billing_rule(self, rule_id, input)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_admin_billing_collectors<'a>(
        &'a self,
        api_format: Option<&'a str>,
        task_type: Option<&'a str>,
        dimension_name: Option<&'a str>,
        is_enabled: Option<bool>,
        page: u32,
        page_size: u32,
    ) -> impl Future<Output = Result<Option<(Vec<AdminBillingCollectorRecord>, u64)>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::list_admin_billing_collectors(
                self,
                api_format,
                task_type,
                dimension_name,
                is_enabled,
                page,
                page_size,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn read_admin_billing_collector<'a>(
        &'a self,
        collector_id: &'a str,
    ) -> impl Future<Output = Result<Option<AdminBillingCollectorRecord>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_admin_billing_collector(self, collector_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn create_admin_billing_collector<'a>(
        &'a self,
        input: &'a AdminBillingCollectorWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<AdminBillingCollectorRecord>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::create_admin_billing_collector(self, input)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_admin_billing_collector<'a>(
        &'a self,
        collector_id: &'a str,
        input: &'a AdminBillingCollectorWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<AdminBillingCollectorRecord>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::update_admin_billing_collector(self, collector_id, input)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn apply_admin_billing_preset<'a>(
        &'a self,
        preset: &'a str,
        mode: &'a str,
        collectors: &'a [AdminBillingCollectorWriteInput],
    ) -> impl Future<
        Output = Result<LocalMutationOutcome<AdminBillingPresetApplyResult>, ContractError>,
    > + Send
           + 'a {
        async move {
            AppState::apply_admin_billing_preset(self, preset, mode, collectors)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_billing_enabled_default_value_exists<'a>(
        &'a self,
        api_format: &'a str,
        task_type: &'a str,
        dimension_name: &'a str,
        existing_id: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::admin_billing_enabled_default_value_exists(
                self,
                api_format,
                task_type,
                dimension_name,
                existing_id,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    // --- host transactions and process caches -----------------------------

    fn list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_provider_catalog_providers(self, active_only)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn read_provider_catalog_providers_by_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_catalog_providers_by_ids(self, provider_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn find_user_daily_quota_availability<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<UserDailyQuotaAvailabilityRecord>, ContractError>> + Send + 'a
    {
        async move {
            AppState::find_user_daily_quota_availability(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_billing_plan<'a>(
        &'a self,
        plan_id: &'a str,
        input: &'a BillingPlanWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<BillingPlanRecord>, ContractError>> + Send + 'a
    {
        async move {
            AppState::update_billing_plan(self, plan_id, input)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- synchronous capabilities -----------------------------------------

    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body> {
        crate::handlers::shared::attach_admin_audit_response(
            response,
            event_name,
            action,
            target_type,
            target_id,
        )
    }

    fn has_referral_risk_data_backend(&self) -> bool {
        // The crate used to gate on `#[cfg(not(test))] has_referral_data_backend()`.
        // That `cfg(test)` meant *this* binary's test build; inside the crate it
        // would mean the crate's own, which the app's tests never enable — so the
        // `503` would fire in the app's refund tests and turn six of them from
        // "walks the data layer" into "data unavailable". Keeping the escape here
        // is what makes the move behaviour-preserving.
        if cfg!(test) {
            return true;
        }
        AppState::has_referral_data_backend(self)
    }
}
