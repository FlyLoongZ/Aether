//! What the billing handler family needs from the process it runs in.
//!
//! The rule: anything reachable through [`AdminHostCore`] or
//! [`AdminHostCore::runtime`] does not go on this trait; those calls are the data-layer
//! forwards. What remains are operations the host must answer itself: reads
//! and writes it short-circuits to in-memory stores under `cfg(test)`, which does
//! not cross a crate boundary; transactions that also touch process caches (the
//! provider catalog re-seals stale credentials, a plan update drops the
//! auth-context cache, quota availability joins the overage preference); and the
//! referral-risk gate, whose `cfg(test)` escape belongs to the app's build.
//! [`PaymentDirectHost`] is `Sized`, so this trait cannot be `?Sized`.

use std::future::Future;

use aether_admin_api::AdminHostCore;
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
use aether_gateway_handler_support::ports::PaymentDirectHost;

use crate::values::{AdminWalletMutationOutcome, GatewayAdminPaymentCallbackView};

/// A data-layer failure, in the contract's vocabulary.
///
/// Re-exported from `aether-admin-observability` rather than restated, so the rule
/// lives once: `ContractError::Internal(err.to_string())`, which is a 500.
pub use aether_admin_observability::host::data_layer_error;

/// What a billing handler may ask of the process it runs in.
///
/// [`AdminHostCore`] gives the data-layer forwards and `runtime()`; [`PaymentDirectHost`] gives
/// `find_payment_gateway_config`, the stored-order read and the key ring.
pub trait BillingHost: AdminHostCore + PaymentDirectHost {
    // ---------------------------------------------------------------------
    // 1. Reads and writes the host answers with `cfg(test)` behaviour
    // ---------------------------------------------------------------------

    fn find_wallet<'a>(
        &'a self,
        lookup: WalletLookupKey<'a>,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a;

    fn find_wallet_refund<'a>(
        &'a self,
        wallet_id: &'a str,
        refund_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminWalletRefund>, ContractError>> + Send + 'a;

    /// One user row. Used to render an operator or wallet owner's display name.
    ///
    /// Not `find_user_auth_by_id(..)`: a test build's users live in
    /// `auth_user_store`, and `crate::tests::TEST_ADMIN_USER_ID` is synthesized.
    fn find_user_auth_by_id<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a;

    fn find_admin_wallet_transaction<'a>(
        &'a self,
        wallet_id: &'a str,
        transaction_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminWalletTransaction>, ContractError>> + Send + 'a;

    fn list_admin_wallet_transactions<'a>(
        &'a self,
        wallet_id: &'a str,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<StoredAdminWalletTransaction>, u64), ContractError>> + Send + 'a;

    fn list_admin_wallet_refunds<'a>(
        &'a self,
        wallet_id: &'a str,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<AdminWalletRefundRecord>, u64), ContractError>> + Send + 'a;

    fn list_admin_wallet_refund_requests<'a>(
        &'a self,
        status: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<StoredAdminWalletRefundRequestItem>, u64), ContractError>>
           + Send
           + 'a;

    /// `None` means "no payment-order reader", which the list route renders as
    /// an empty page rather than a `503`.
    fn list_admin_payment_orders<'a>(
        &'a self,
        status: Option<&'a str>,
        payment_method: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<Option<(Vec<AdminWalletPaymentOrderRecord>, u64)>, ContractError>>
           + Send
           + 'a;

    /// `None` means "no cursor", which the list route renders as an empty page.
    fn list_admin_payment_callbacks<'a>(
        &'a self,
        payment_method: Option<&'a str>,
        limit: usize,
        offset: usize,
    ) -> impl Future<
        Output = Result<Option<(Vec<GatewayAdminPaymentCallbackView>, u64)>, ContractError>,
    > + Send
           + 'a;

    fn read_admin_payment_order<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<
        Output = Result<AdminWalletMutationOutcome<AdminWalletPaymentOrderRecord>, ContractError>,
    > + Send
           + 'a;

    fn admin_expire_payment_order<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<
        Output = Result<
            AdminWalletMutationOutcome<(AdminWalletPaymentOrderRecord, bool)>,
            ContractError,
        >,
    > + Send
           + 'a;

    fn admin_fail_payment_order<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<
        Output = Result<AdminWalletMutationOutcome<AdminWalletPaymentOrderRecord>, ContractError>,
    > + Send
           + 'a;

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
           + 'a;

    /// Adjust one wallet's balance and record the transaction.
    ///
    /// `None` is the app's "no writer or no wallet" answer; the handler turns it
    /// into a `404` when a wallet writer exists and a `503` when it does not.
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
           + 'a;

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
           + 'a;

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
           + 'a;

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
           + 'a;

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
           + 'a;

    /// `None` means "no billing reader", which the list route renders as an
    /// empty page.
    fn list_admin_billing_rules<'a>(
        &'a self,
        task_type: Option<&'a str>,
        is_enabled: Option<bool>,
        page: u32,
        page_size: u32,
    ) -> impl Future<Output = Result<Option<(Vec<AdminBillingRuleRecord>, u64)>, ContractError>>
           + Send
           + 'a;

    fn read_admin_billing_rule<'a>(
        &'a self,
        rule_id: &'a str,
    ) -> impl Future<Output = Result<Option<AdminBillingRuleRecord>, ContractError>> + Send + 'a;

    fn create_admin_billing_rule<'a>(
        &'a self,
        input: &'a AdminBillingRuleWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<AdminBillingRuleRecord>, ContractError>>
           + Send
           + 'a;

    fn update_admin_billing_rule<'a>(
        &'a self,
        rule_id: &'a str,
        input: &'a AdminBillingRuleWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<AdminBillingRuleRecord>, ContractError>>
           + Send
           + 'a;

    /// `None` means "no billing reader", which the list route renders as an
    /// empty page.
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
           + 'a;

    fn read_admin_billing_collector<'a>(
        &'a self,
        collector_id: &'a str,
    ) -> impl Future<Output = Result<Option<AdminBillingCollectorRecord>, ContractError>> + Send + 'a;

    fn create_admin_billing_collector<'a>(
        &'a self,
        input: &'a AdminBillingCollectorWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<AdminBillingCollectorRecord>, ContractError>>
           + Send
           + 'a;

    fn update_admin_billing_collector<'a>(
        &'a self,
        collector_id: &'a str,
        input: &'a AdminBillingCollectorWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<AdminBillingCollectorRecord>, ContractError>>
           + Send
           + 'a;

    fn apply_admin_billing_preset<'a>(
        &'a self,
        preset: &'a str,
        mode: &'a str,
        collectors: &'a [AdminBillingCollectorWriteInput],
    ) -> impl Future<
        Output = Result<LocalMutationOutcome<AdminBillingPresetApplyResult>, ContractError>,
    > + Send
           + 'a;

    /// Whether an enabled collector already claims this
    /// `(api_format, task_type, dimension_name)` as its default.
    fn admin_billing_enabled_default_value_exists<'a>(
        &'a self,
        api_format: &'a str,
        task_type: &'a str,
        dimension_name: &'a str,
        existing_id: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. Host transactions and process caches
    // ---------------------------------------------------------------------

    /// The provider catalog, with every stale credential envelope migrated. Not
    /// `state.data_list_provider_catalog_providers(..)`, whose rows come back still sealed: a
    /// second decrypt-and-migrate pass would be a second opinion about a stale row.
    fn list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    /// As above, narrowed to a set of provider ids.
    fn read_provider_catalog_providers_by_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    /// A user's daily-quota availability, joined with their `allow_wallet_overage`
    /// preference. The join is the point: the quota row alone cannot say whether the wallet
    /// may be charged past the package.
    fn find_user_daily_quota_availability<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<UserDailyQuotaAvailabilityRecord>, ContractError>> + Send + 'a;

    /// Replace a plan and drop the auth-context cache when it changed. Not
    /// a plain data-layer write: entitlements are baked into a live session's cached
    /// auth context, so a missed drop keeps a disabled plan's rights alive.
    fn update_billing_plan<'a>(
        &'a self,
        plan_id: &'a str,
        input: &'a BillingPlanWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<BillingPlanRecord>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Synchronous capabilities
    // ---------------------------------------------------------------------

    /// Whether the referral-reward data backend is present, for the refund-risk
    /// preview's fail-closed gate.
    /// ```ignore
    /// if !state.app().has_referral_data_backend() {
    ///     #[cfg(not(test))]
    ///     return Err(GatewayError::Client { status: 503, .. });
    /// }
    /// ```
    /// Not `has_referral_data_backend()`, because this gate's `cfg(test)` is the app's:
    /// here the crate is an ordinary dependency, so `test` is false and the gate would fire. The
    /// escape stays in the app's `impl` as `if cfg!(test) { return true; }`.
    fn has_referral_risk_data_backend(&self) -> bool;
}
