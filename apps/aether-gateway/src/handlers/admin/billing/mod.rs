//! The billing family: a thin shim over `aether-domain-billing`.
//!
//! The re-exports keep the `crate::handlers::admin::billing::…` call sites.
//! `impl BillingHost for AppState` is the single place that says this process is the
//! billing host, and the one family test needs both that host and the app's own
//! `aether_crypto::DEVELOPMENT_ENCRYPTION_KEY` fixture.
//!
//! The crate returns [`aether_contracts::ContractError`]; the app returns its own
//! `GatewayError`. [`GatewayError::into_contract_error`] is the only conversion that
//! preserves `Client { status }`, so each delegation narrows the error there and
//! nowhere else. The fully-qualified `AppState::x(self, …)` form stops a future
//! inherent method from being mistaken for the trait's.

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::billing::{
    AdminBillingCollectorRecord, AdminBillingCollectorWriteInput, AdminBillingPresetApplyResult,
    AdminBillingRuleRecord, AdminBillingRuleWriteInput, BillingPlanRecord, BillingPlanWriteInput,
    UserDailyQuotaAvailabilityRecord,
};
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogProvider;
use aether_data_contracts::repository::users::StoredUserAuthRecord;
use aether_data_contracts::repository::wallet::{
    AdminWalletPaymentOrderRecord, AdminWalletTransactionRecord, StoredAdminWalletTransaction,
    StoredWalletSnapshot, WalletLookupKey,
};
use aether_domain_billing::BillingHost;
use aether_gateway_data::LocalMutationOutcome;

use crate::{AdminWalletMutationOutcome, AppState, GatewayError};

// The values the rest of the app reaches through this path; the rest of the family's
// exports are internal.
pub(crate) use aether_domain_billing::maybe_build_local_admin_billing_routes_response;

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
}
