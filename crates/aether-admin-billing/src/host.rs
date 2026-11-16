//! What the billing handler family needs from the process it runs in.
//!
//! # The rule, applied
//!
//! "Anything a handler can reach through [`AdminHostCore::data`] or
//! [`AdminHostCore::runtime`] does not go on this trait." The family called 27
//! distinct `state.*` methods plus 16 distinct `state.app().<x>()` ones. The rule
//! sends 13 of them to `data()` and one (`runtime_state()`) to `runtime()`;
//! `find_payment_gateway_config` was already on [`PaymentDirectHost`], which is
//! this trait's second supertrait. They are listed in the crate docs rather than
//! here, because a trait method that forwards to `data()` is a method every host
//! has to answer for nothing.
//!
//! # What is left, and why
//!
//! 34 methods, in three groups:
//!
//! 1. **Reads and writes the host answers with `cfg(test)` behaviour (28).**
//!    `AppState` keeps in-memory wallet / payment-order / refund / callback /
//!    billing-rule / billing-collector stores for its own test builds and
//!    short-circuits 28 operations to them. `cfg(test)` is invisible across a
//!    crate boundary, so routing any of those through `data()` would point them
//!    at an empty data layer and flip the app's own wallet, payment and billing
//!    test suites — the same boundary `ObservabilityHost` and `UsersHost` drew,
//!    for the same reason.
//! 2. **Host transactions and process caches (4).**
//!    `list_provider_catalog_providers` and `read_provider_catalog_providers_by_ids`
//!    read the catalog and then *rewrite* every row whose credential envelope is
//!    stale, so they are writes wearing a read's name. `find_user_daily_quota_availability`
//!    joins the data layer's quota row with the user-preference store.
//!    `update_billing_plan` drops the auth-context cache when the plan actually
//!    changed, which is what makes a new plan visible to a live session.
//! 3. **Two synchronous capabilities (2).** [`BillingHost::attach_admin_audit_response`]
//!    inserts the app's own `AdminAuditEvent` into the response extensions — the
//!    type never leaves the binary — and
//!    [`BillingHost::has_referral_risk_data_backend`] is the referral-risk 503
//!    gate, which has to stay a host answer because its `cfg(test)` escape is
//!    the *app's* test build, not this crate's.
//!
//! # Two shapes that had to change
//!
//! * `find_wallet_refund` and friends used to be reached as
//!   `state.app().find_wallet_refund(..)`. `AdminAppState` derefs to the host, so
//!   they are now plain `state.<method>(..)`.
//! * `seal_runtime_secret_payload` / `open_runtime_secret_payload` /
//!   `{open,seal}_payment_gateway_secret` take `&dyn SecretKeyRing`. They are
//!   leaf functions in `aether-system-config` and the ring arrives through
//!   [`PaymentDirectHost`]'s own `SecretKeyRing` supertrait, so `state.app()`
//!   coerces to `&dyn SecretKeyRing` with no extra method here.
//!
//! # Cost
//!
//! 34 methods: none of them testkit-only seams, because every `cfg(test)`
//! behaviour stays on the app side of the boundary. Each method is one more thing
//! a host — including a crate-side test host — must answer.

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
use axum::body::Body;
use axum::response::Response;

use crate::values::{AdminWalletMutationOutcome, GatewayAdminPaymentCallbackView};

/// A data-layer failure, in the contract's vocabulary.
///
/// Re-exported from `aether-admin-observability` rather than restated: two copies
/// of "a data error is a 500 with the same text" is two opinions waiting to
/// disagree. Every `state.data().<x>()` call in this family maps through it,
/// which reproduces the `ContractError::Internal(err.to_string())` the app wrote
/// at each of those call sites.
pub use aether_admin_observability::host::data_layer_error;

/// What a billing handler may ask of the process it runs in.
///
/// Two supertraits, both already answered by the gateway:
///
/// * [`AdminHostCore`] gives `state.data()` and `state.runtime()`;
/// * [`PaymentDirectHost`] gives `find_payment_gateway_config`, the stored-order
///   read the direct gateways need, and — through its own `SecretKeyRing`
///   supertrait — the key ring every seal/open in this family takes.
///
/// `PaymentDirectHost` is `Sized` (its two methods return `impl Future` without
/// a lifetime parameter, and `close_direct_gateway_order<H: PaymentDirectHost>`
/// is an implicitly-`Sized` free function), so this trait cannot be `?Sized`.
/// Every entry point here therefore spells `H: BillingHost`.
///
/// Errors are [`ContractError`]. The app converts once, at its `impl`, with
/// `GatewayError::into_contract_error` — the variant is preserved, so a
/// `Client { status }` the app produced never comes back as a 500.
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
    /// Not `data().find_user_auth_by_id`: a test build's users live in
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
    /// `None` (rather than an outcome variant) is the app's "no writer or no
    /// wallet" answer; the handler turns it into a `404` when the wallet writer
    /// exists and a `503` when it does not.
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

    /// The provider catalog, with every stale credential envelope migrated.
    ///
    /// Not `data().list_provider_catalog_providers(..)`: the rows come back with
    /// their credential still sealed, and this family renders provider names and
    /// quota, so a second copy of the decrypt-and-migrate pass would be a second
    /// opinion about when a row is current.
    fn list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    /// As above, narrowed to a set of provider ids.
    fn read_provider_catalog_providers_by_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    /// A user's current daily-quota availability, joined with their
    /// `allow_wallet_overage` preference.
    ///
    /// The join is the point: the quota row alone cannot say whether the wallet
    /// may be charged past the package, and that flag is what the wallet summary
    /// renders as `deduction_order`.
    fn find_user_daily_quota_availability<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<UserDailyQuotaAvailabilityRecord>, ContractError>> + Send + 'a;

    /// Replace a plan and drop the auth-context cache when it changed.
    ///
    /// Not `data().update_billing_plan(..)`: a plan's entitlements are baked into
    /// a live session's cached auth context, so the app clears that cache on
    /// `Applied`. Losing that step would keep a disabled plan's rights alive for
    /// the cache's lifetime.
    fn update_billing_plan<'a>(
        &'a self,
        plan_id: &'a str,
        input: &'a BillingPlanWriteInput,
    ) -> impl Future<Output = Result<LocalMutationOutcome<BillingPlanRecord>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Synchronous capabilities
    // ---------------------------------------------------------------------

    /// Tag `response` with an admin audit event the middleware drains later.
    ///
    /// The event type is the app's, so this cannot be a value the crate builds.
    /// Same name and shape as `ObservabilityHost::attach_admin_audit_response`,
    /// deliberately: both families reach the same app function.
    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body>;

    /// Whether the referral-reward data backend is present, for the refund-risk
    /// preview's fail-closed gate.
    ///
    /// # Why this is not `state.data().has_referral_data_backend()`
    ///
    /// The original gate was
    ///
    /// ```ignore
    /// if !state.app().has_referral_data_backend() {
    ///     #[cfg(not(test))]
    ///     return Err(GatewayError::Client { status: 503, .. });
    /// }
    /// ```
    ///
    /// and that `#[cfg(not(test))]` was compiled against the *app's* test
    /// build. Moving the code here changes what `test` means: the app's tests
    /// compile this crate as an ordinary dependency, so `cfg(test)` is false and
    /// the gate would fire, turning six app refund tests from "walks the data
    /// layer" into a `503`. The gate therefore has to be the host's answer; the
    /// app's `impl` restores the escape with `if cfg!(test) { return true; }`.
    fn has_referral_risk_data_backend(&self) -> bool;
}
