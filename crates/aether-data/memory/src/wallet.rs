use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};

use async_trait::async_trait;
use chrono::Utc;

use aether_contracts::rfc3339_utc;
use aether_contracts::unix_time::{current_unix_secs, instant_from_unix_secs};
#[cfg(test)]
use aether_data_contracts::repository::wallet::WalletReadSeed;
use aether_data_contracts::repository::wallet::{
    canonicalize_payment_method, canonicalize_wallet_refund_fields,
    payment_order_refund_amounts_are_consistent,
    payment_order_stripe_client_secret_cas_replacement, project_wallet_gateway_response,
    project_wallet_recharge_gateway_response, redeem_code_payment_method,
    redeem_code_refundable_amount, validate_admin_redeem_code_batch_input,
    validate_plan_purchase_order_input, validate_plan_wallet_credit_entitlements,
    validate_manual_wallet_recharge, validate_payment_order_credit_amounts,
    validate_redeem_wallet_credit, validate_wallet_recharge_order_input,
    wallet_recharge_checkout_claim_response, wallet_recharge_checkout_claim_token,
    wallet_recharge_checkout_failed_response, wallet_recharge_checkout_uncertain_response,
    wallet_recharge_order_is_checkout_placeholder,
    wallet_recharge_order_is_reclaimable_placeholder, wallet_recharge_replay_matches,
    wallet_recharge_response_is_checkout_placeholder, wallet_refund_proof_is_success,
    wallet_refund_release_guard, AdjustWalletBalanceInBatchInput, AdjustWalletBalanceInput,
    AdminPaymentCallbackRecord, AdminPaymentOrderListQuery, AdminRedeemCodeBatchListQuery,
    AdminRedeemCodeListQuery, AdminUserWalletBalanceBatchContext,
    AdminUserWalletBalanceBatchUserOutcome, AdminWalletLedgerQuery, AdminWalletListQuery,
    AdminWalletPaymentOrderRecord, AdminWalletRefundRecord, AdminWalletRefundRequestListQuery,
    AdminWalletTransactionRecord, CompareAndSwapPaymentOrderStripeClientSecretInput,
    CompleteAdminWalletRefundInput, CreateAdminRedeemCodeBatchInput,
    CreateAdminRedeemCodeBatchResult, CreateManualWalletRechargeInput,
    CreatePlanPurchaseOrderInput, CreatePlanPurchaseOrderOutcome, CreateWalletRechargeOrderInput,
    CreateWalletRechargeOrderOutcome, CreateWalletRefundRequestInput,
    CreateWalletRefundRequestOutcome, CreatedAdminRedeemCodePlaintext,
    CreditAdminPaymentOrderInput, DeleteAdminRedeemCodeBatchInput,
    DisableAdminRedeemCodeBatchInput, DisableAdminRedeemCodeInput, FailAdminWalletRefundInput,
    FailWalletRechargeCheckoutInput, InitializeAuthWalletOutcome,
    PrepareAdminUserWalletBalanceBatchInput, PrepareAdminUserWalletBalanceBatchOutcome,
    ProcessAdminWalletRefundInput, ProcessPaymentCallbackInput, ProcessPaymentCallbackOutcome,
    ReclaimWalletRechargeCheckoutInput, RedeemWalletCodeInput, RedeemWalletCodeOutcome,
    StoredAdminPaymentCallback, StoredAdminPaymentCallbackPage, StoredAdminPaymentOrder,
    StoredAdminPaymentOrderPage, StoredAdminRedeemCode, StoredAdminRedeemCodeBatch,
    StoredAdminRedeemCodeBatchPage, StoredAdminRedeemCodePage, StoredAdminUserWalletBalanceBatch,
    StoredAdminWalletLedgerPage, StoredAdminWalletListItem, StoredAdminWalletListPage,
    StoredAdminWalletRefund, StoredAdminWalletRefundPage, StoredAdminWalletRefundRequestItem,
    StoredAdminWalletRefundRequestPage, StoredAdminWalletTransaction,
    StoredAdminWalletTransactionPage, StoredWalletDailyUsageLedger, StoredWalletDailyUsageLedgerPage,
    StoredWalletSnapshot, UpdateAdminWalletRefundGatewayInput, UpdateWalletRechargeCheckoutInput,
    WalletLookupKey, WalletMutationOutcome, WalletReadRepository, WalletWriteRepository,
};
use aether_data_contracts::DataLayerError;

#[derive(Debug, Default)]
pub struct InMemoryWalletRepository {
    wallets_by_id: RwLock<BTreeMap<String, StoredWalletSnapshot>>,
    payment_orders_by_id: RwLock<BTreeMap<String, StoredAdminPaymentOrder>>,
    payment_callbacks_by_id: RwLock<BTreeMap<String, StoredAdminPaymentCallback>>,
    wallet_transactions_by_id: RwLock<BTreeMap<String, StoredAdminWalletTransaction>>,
    refunds_by_id: RwLock<BTreeMap<String, StoredAdminWalletRefund>>,
    redeem_batches_by_id: RwLock<BTreeMap<String, StoredAdminRedeemCodeBatch>>,
    redeem_codes_by_id: RwLock<BTreeMap<String, StoredAdminRedeemCode>>,
    redeem_code_hash_to_id: RwLock<BTreeMap<String, String>>,
    refund_idempotency_to_id: RwLock<BTreeMap<(String, String), String>>,
    /// Idempotent admin wallet-balance batches keyed by
    /// `(admin_user_id, idempotency_key)`, mirroring the SQL table.
    wallet_balance_batches_by_id:
        RwLock<BTreeMap<(String, String), StoredAdminUserWalletBalanceBatch>>,
    refund_creation_lock: Mutex<()>,
    // Wallet creation, order attachment, and compensation cleanup must be
    // serialized together.  Separate map locks cannot make the
    // "check references, then delete" sequence atomic.
    wallet_lifecycle_lock: Mutex<()>,
}

fn wallet_recharge_metadata_value<'a>(
    record: &'a StoredAdminPaymentOrder,
    key: &str,
) -> Option<&'a str> {
    record
        .gateway_response
        .as_ref()
        .and_then(serde_json::Value::as_object)
        .and_then(|object| object.get(key))
        .and_then(serde_json::Value::as_str)
}

/// A compensation path may remove only a freshly initialized wallet that has
/// never carried funds or a financial reference.  Keep this predicate in one
/// place so the initial check and the final compare use exactly the same
/// definition even when another in-memory writer updates the row between
/// those checks.
fn wallet_is_untouched_for_compensation(wallet: &StoredWalletSnapshot) -> bool {
    wallet.balance == 0.0
        && wallet.gift_balance == 0.0
        && wallet.total_recharged == 0.0
        && wallet.total_consumed == 0.0
        && wallet.total_refunded == 0.0
        && wallet.total_adjusted == 0.0
        && matches!(wallet.limit_mode.as_str(), "finite" | "unlimited")
        && wallet.currency == "USD"
        && wallet.status == "active"
}

fn provisional_auth_wallet_transactions_match(
    transactions: &BTreeMap<String, StoredAdminWalletTransaction>,
    wallet: &StoredWalletSnapshot,
    user_id: &str,
) -> bool {
    let wallet_transactions = transactions
        .values()
        .filter(|transaction| transaction.wallet_id == wallet.id)
        .collect::<Vec<_>>();
    if wallet.gift_balance == 0.0 {
        return wallet_transactions.is_empty();
    }
    if wallet_transactions.len() != 1 {
        return false;
    }
    let transaction = wallet_transactions[0];
    transaction.category == "gift"
        && transaction.reason_code == "gift_initial"
        && transaction.amount == wallet.gift_balance
        && transaction.balance_before == 0.0
        && transaction.balance_after == wallet.gift_balance
        && transaction.recharge_balance_before == 0.0
        && transaction.recharge_balance_after == 0.0
        && transaction.gift_balance_before == 0.0
        && transaction.gift_balance_after == wallet.gift_balance
        && transaction.link_type.as_deref() == Some("system_task")
        && transaction.link_id.as_deref() == Some(user_id)
        && transaction.operator_id.is_none()
}

/// Testkit conversion: the gateway `AdminWalletPaymentOrderRecord` view drops
/// the storage-only `order_kind`/`payment_provider` columns. Seeded orders are
/// wallet recharges unless the gateway response itself names another kind.
fn stored_payment_order_from_admin_record(
    record: AdminWalletPaymentOrderRecord,
) -> StoredAdminPaymentOrder {
    let order_kind = record
        .gateway_response
        .as_ref()
        .and_then(|value| value.get("order_kind"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("wallet_recharge")
        .to_string();
    let payment_provider = record
        .gateway_response
        .as_ref()
        .and_then(|value| value.get("payment_provider"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);
    StoredAdminPaymentOrder {
        id: record.id,
        order_no: record.order_no,
        wallet_id: record.wallet_id,
        user_id: record.user_id,
        amount_usd: record.amount_usd,
        pay_amount: record.pay_amount,
        pay_currency: record.pay_currency,
        exchange_rate: record.exchange_rate,
        refunded_amount_usd: record.refunded_amount_usd,
        refundable_amount_usd: record.refundable_amount_usd,
        payment_method: record.payment_method,
        payment_provider,
        order_kind,
        gateway_order_id: record.gateway_order_id,
        gateway_response: record.gateway_response,
        status: record.status,
        created_at: record.created_at,
        paid_at: record.paid_at,
        credited_at: record.credited_at,
        expires_at: record.expires_at,
    }
}

fn stored_refund_from_admin_record(record: AdminWalletRefundRecord) -> StoredAdminWalletRefund {
    StoredAdminWalletRefund {
        id: record.id,
        refund_no: record.refund_no,
        wallet_id: record.wallet_id,
        user_id: record.user_id,
        payment_order_id: record.payment_order_id,
        source_type: record.source_type,
        source_id: record.source_id,
        refund_mode: record.refund_mode,
        amount_usd: record.amount_usd,
        status: record.status,
        reason: record.reason,
        failure_reason: record.failure_reason,
        gateway_refund_id: record.gateway_refund_id,
        payout_method: record.payout_method,
        payout_reference: record.payout_reference,
        payout_proof: record.payout_proof,
        requested_by: record.requested_by,
        approved_by: record.approved_by,
        processed_by: record.processed_by,
        created_at: record.created_at,
        updated_at: record.updated_at,
        processed_at: record.processed_at,
        completed_at: record.completed_at,
    }
}

fn stored_transaction_from_admin_record(
    record: AdminWalletTransactionRecord,
) -> StoredAdminWalletTransaction {
    StoredAdminWalletTransaction {
        id: record.id,
        wallet_id: record.wallet_id,
        category: record.category,
        reason_code: record.reason_code,
        amount: record.amount,
        balance_before: record.balance_before,
        balance_after: record.balance_after,
        recharge_balance_before: record.recharge_balance_before,
        recharge_balance_after: record.recharge_balance_after,
        gift_balance_before: record.gift_balance_before,
        gift_balance_after: record.gift_balance_after,
        link_type: record.link_type,
        link_id: record.link_id,
        operator_id: record.operator_id,
        operator_name: None,
        operator_email: None,
        description: record.description,
        created_at: Some(record.created_at),
    }
}

fn stored_payment_callback_from_admin_record(
    record: AdminPaymentCallbackRecord,
) -> StoredAdminPaymentCallback {
    StoredAdminPaymentCallback {
        id: record.id,
        payment_order_id: record.payment_order_id,
        payment_method: record.payment_method,
        callback_key: record.callback_key,
        order_no: record.order_no,
        gateway_order_id: record.gateway_order_id,
        payload_hash: record.payload_hash,
        signature_valid: record.signature_valid,
        status: record.status,
        payload: record.payload,
        error_message: record.error_message,
        created_at: record.created_at,
        processed_at: record.processed_at,
    }
}

impl InMemoryWalletRepository {
    fn insert_payment_order_unique(
        &self,
        order: StoredAdminPaymentOrder,
    ) -> Result<(), DataLayerError> {
        let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
        if orders.contains_key(&order.id)
            || orders
                .values()
                .any(|existing| existing.order_no == order.order_no)
        {
            return Err(DataLayerError::InvalidInput(
                "payment order number already belongs to another order".to_string(),
            ));
        }
        if let Some(gateway_order_id) = order.gateway_order_id.as_deref() {
            if orders.values().any(|existing| {
                existing.payment_method == order.payment_method
                    && existing.gateway_order_id.as_deref() == Some(gateway_order_id)
            }) {
                return Err(DataLayerError::InvalidInput(
                    "payment gateway order already belongs to another order".to_string(),
                ));
            }
        }
        orders.insert(order.id.clone(), order);
        Ok(())
    }

    fn insert_wallet_recharge_order_unique(
        &self,
        order: StoredAdminPaymentOrder,
        now_unix_secs: u64,
        input: &CreateWalletRechargeOrderInput,
    ) -> Result<(Option<StoredAdminPaymentOrder>, bool), DataLayerError> {
        let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
        if let Some(existing) = orders
            .values()
            .find(|existing| existing.order_no == order.order_no)
        {
            let existing_kind = existing
                .gateway_response
                .as_ref()
                .and_then(serde_json::Value::as_object)
                .and_then(|object| object.get("order_kind"))
                .and_then(serde_json::Value::as_str);
            if existing.user_id == order.user_id && existing_kind == Some("wallet_recharge") {
                let existing_provider =
                    wallet_recharge_metadata_value(existing, "payment_provider")
                        .or_else(|| wallet_recharge_metadata_value(existing, "gateway"));
                // A seeded legacy order can outlive a deleted/provisioning
                // wallet. In that read-model-only case the incoming wallet
                // id is provisional and cannot be treated as an immutable
                // field; a real wallet remains strictly bound below.
                let replay_wallet_id = if self
                    .wallets_by_id
                    .read()
                    .expect("wallet repo lock")
                    .contains_key(&existing.wallet_id)
                {
                    order.wallet_id.as_str()
                } else {
                    existing.wallet_id.as_str()
                };
                if !wallet_recharge_replay_matches(
                    &existing.wallet_id,
                    existing.amount_usd,
                    existing.pay_amount,
                    existing.pay_currency.as_deref(),
                    existing.exchange_rate,
                    &existing.payment_method,
                    existing_provider,
                    wallet_recharge_metadata_value(existing, "payment_channel"),
                    replay_wallet_id,
                    input,
                ) {
                    return Err(DataLayerError::InvalidInput(
                        "wallet recharge replay changes immutable order fields".to_string(),
                    ));
                }
                if wallet_recharge_order_is_reclaimable_placeholder(existing, now_unix_secs) {
                    let Some(candidate_token) = order
                        .gateway_response
                        .as_ref()
                        .and_then(wallet_recharge_checkout_claim_token)
                    else {
                        return Ok((Some(existing.clone()), false));
                    };
                    let claimed = wallet_recharge_checkout_claim_response(
                        order.gateway_response.as_ref().expect("gateway response"),
                        candidate_token,
                        now_unix_secs,
                    )
                    .map_err(DataLayerError::InvalidInput)?;
                    let existing_id = existing.id.clone();
                    let existing = orders
                        .get_mut(&existing_id)
                        .expect("recharge order should remain present");
                    existing.gateway_response = Some(claimed);
                    existing.gateway_order_id = Some(existing.order_no.clone());
                    existing.status = "pending".to_string();
                    existing.expires_at = order.expires_at;
                    return Ok((Some(existing.clone()), true));
                }
                return Ok((Some(existing.clone()), false));
            }
            return Err(DataLayerError::InvalidInput(
                "payment order number already belongs to another user".to_string(),
            ));
        }
        if let Some(gateway_order_id) = order.gateway_order_id.as_deref() {
            if orders.values().any(|existing| {
                existing.payment_method == order.payment_method
                    && existing.gateway_order_id.as_deref() == Some(gateway_order_id)
            }) {
                return Err(DataLayerError::InvalidInput(
                    "payment gateway order already belongs to another order".to_string(),
                ));
            }
        }
        orders.insert(order.id.clone(), order);
        Ok((None, false))
    }

    fn remove_created_wallet_if_unreferenced(&self, wallet_id: &str) {
        // The caller holds wallet_lifecycle_lock, as do all in-memory paths
        // that attach a payment order.  The reference check and compensation
        // delete are therefore atomic with respect to a new order attachment.
        let wallet_is_referenced = self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .any(|existing| existing.wallet_id == wallet_id);
        if !wallet_is_referenced {
            let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
            // A regular wallet snapshot update does not need the lifecycle
            // lock. Re-check the complete pristine shape while holding the
            // write lock so a concurrent credit cannot be deleted as part of
            // compensation.
            if wallets
                .get(wallet_id)
                .is_some_and(wallet_is_untouched_for_compensation)
            {
                wallets.remove(wallet_id);
            }
        }
    }

    pub fn seed<I>(items: I) -> Self
    where
        I: IntoIterator<Item = StoredWalletSnapshot>,
    {
        let mut wallets_by_id = BTreeMap::new();
        for item in items {
            wallets_by_id.insert(item.id.clone(), item);
        }
        Self {
            wallets_by_id: RwLock::new(wallets_by_id),
            payment_orders_by_id: RwLock::new(BTreeMap::new()),
            payment_callbacks_by_id: RwLock::new(BTreeMap::new()),
            wallet_transactions_by_id: RwLock::new(BTreeMap::new()),
            refunds_by_id: RwLock::new(BTreeMap::new()),
            redeem_batches_by_id: RwLock::new(BTreeMap::new()),
            redeem_codes_by_id: RwLock::new(BTreeMap::new()),
            redeem_code_hash_to_id: RwLock::new(BTreeMap::new()),
            refund_idempotency_to_id: RwLock::new(BTreeMap::new()),
            wallet_balance_batches_by_id: RwLock::new(BTreeMap::new()),
            refund_creation_lock: Mutex::new(()),
            wallet_lifecycle_lock: Mutex::new(()),
        }
    }

    #[cfg(test)]
    pub(crate) fn seed_read_model(seed: WalletReadSeed) -> Self {
        let mut wallets_by_id = BTreeMap::new();
        for item in seed.wallets {
            wallets_by_id.insert(item.id.clone(), item);
        }
        let mut payment_orders_by_id = BTreeMap::new();
        for item in seed.payment_orders {
            payment_orders_by_id.insert(item.id.clone(), item);
        }
        let mut payment_callbacks_by_id = BTreeMap::new();
        for item in seed.payment_callbacks {
            payment_callbacks_by_id.insert(item.id.clone(), item);
        }
        let mut wallet_transactions_by_id = BTreeMap::new();
        for item in seed.wallet_transactions {
            wallet_transactions_by_id.insert(item.id.clone(), item);
        }
        let mut refunds_by_id = BTreeMap::new();
        for item in seed.refunds {
            refunds_by_id.insert(item.id.clone(), item);
        }
        let refund_idempotency_to_id = seed
            .refund_idempotency
            .into_iter()
            .map(|(user_id, idempotency_key, refund_id)| ((user_id, idempotency_key), refund_id))
            .collect();
        let mut redeem_batches_by_id = BTreeMap::new();
        for item in seed.redeem_batches {
            redeem_batches_by_id.insert(item.id.clone(), item);
        }
        let mut redeem_codes_by_id = BTreeMap::new();
        for item in seed.redeem_codes {
            redeem_codes_by_id.insert(item.id.clone(), item);
        }

        Self {
            wallets_by_id: RwLock::new(wallets_by_id),
            payment_orders_by_id: RwLock::new(payment_orders_by_id),
            payment_callbacks_by_id: RwLock::new(payment_callbacks_by_id),
            wallet_transactions_by_id: RwLock::new(wallet_transactions_by_id),
            refunds_by_id: RwLock::new(refunds_by_id),
            redeem_batches_by_id: RwLock::new(redeem_batches_by_id),
            redeem_codes_by_id: RwLock::new(redeem_codes_by_id),
            redeem_code_hash_to_id: RwLock::new(BTreeMap::new()),
            refund_idempotency_to_id: RwLock::new(refund_idempotency_to_id),
            wallet_balance_batches_by_id: RwLock::new(BTreeMap::new()),
            refund_creation_lock: Mutex::new(()),
            wallet_lifecycle_lock: Mutex::new(()),
        }
    }

    pub(crate) fn with_wallets_mut<R>(
        &self,
        f: impl FnOnce(&mut BTreeMap<String, StoredWalletSnapshot>) -> R,
    ) -> R {
        let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
        f(&mut wallets)
    }

    /// Testkit seed: insert admin wallet-refund rows the way the SQL
    /// `refund_requests` table holds them.
    ///
    /// This is a fixture surface for integration tests, not a production write
    /// path; the production refund write path is
    /// [`WalletWriteRepository::create_wallet_refund_request`] plus the
    /// process/complete/fail mutations.
    #[doc(hidden)]
    pub fn with_admin_wallet_refunds_for_tests<I>(self, refunds: I) -> Self
    where
        I: IntoIterator<Item = AdminWalletRefundRecord>,
    {
        self.seed_admin_wallet_refunds_for_tests(refunds);
        self
    }

    /// Testkit seed into an already shared repository handle.
    ///
    /// Fixtures that install one repository on both the data state and a
    /// builder slot cannot move it back out; seeding through `&self` keeps a
    /// single instance authoritative instead of rebuilding split copies.
    #[doc(hidden)]
    pub fn seed_admin_wallet_refunds_for_tests<I>(&self, refunds: I)
    where
        I: IntoIterator<Item = AdminWalletRefundRecord>,
    {
        let mut guard = self.refunds_by_id.write().expect("wallet repo lock");
        for refund in refunds {
            let refund = stored_refund_from_admin_record(refund);
            guard.insert(refund.id.clone(), refund);
        }
    }

    /// Testkit seed: insert admin wallet-ledger rows.
    #[doc(hidden)]
    pub fn with_admin_wallet_transactions_for_tests<I>(self, transactions: I) -> Self
    where
        I: IntoIterator<Item = AdminWalletTransactionRecord>,
    {
        let mut guard = self
            .wallet_transactions_by_id
            .write()
            .expect("wallet repo lock");
        for transaction in transactions {
            let transaction = stored_transaction_from_admin_record(transaction);
            guard.insert(transaction.id.clone(), transaction);
        }
        drop(guard);
        self
    }

    /// Testkit seed: insert admin payment-order rows from the gateway view.
    #[doc(hidden)]
    pub fn with_admin_wallet_payment_orders_for_tests<I>(self, orders: I) -> Self
    where
        I: IntoIterator<Item = AdminWalletPaymentOrderRecord>,
    {
        self.seed_admin_wallet_payment_orders_for_tests(orders);
        self
    }

    /// Testkit seed into an already shared repository handle.
    #[doc(hidden)]
    pub fn seed_admin_wallet_payment_orders_for_tests<I>(&self, orders: I)
    where
        I: IntoIterator<Item = AdminWalletPaymentOrderRecord>,
    {
        let mut guard = self.payment_orders_by_id.write().expect("wallet repo lock");
        for order in orders {
            let order = stored_payment_order_from_admin_record(order);
            guard.insert(order.id.clone(), order);
        }
    }

    /// Testkit seed: insert fully shaped payment-order rows.
    #[doc(hidden)]
    pub fn with_payment_orders_for_tests<I>(self, orders: I) -> Self
    where
        I: IntoIterator<Item = StoredAdminPaymentOrder>,
    {
        let mut guard = self.payment_orders_by_id.write().expect("wallet repo lock");
        for order in orders {
            guard.insert(order.id.clone(), order);
        }
        drop(guard);
        self
    }

    /// Testkit seed: insert admin payment-callback log rows.
    #[doc(hidden)]
    pub fn with_admin_payment_callbacks_for_tests<I>(self, callbacks: I) -> Self
    where
        I: IntoIterator<Item = AdminPaymentCallbackRecord>,
    {
        let mut guard = self
            .payment_callbacks_by_id
            .write()
            .expect("wallet repo lock");
        for callback in callbacks {
            let callback = stored_payment_callback_from_admin_record(callback);
            guard.insert(callback.id.clone(), callback);
        }
        drop(guard);
        self
    }
}

struct WalletSnapshotUpdate<'a> {
    balance: f64,
    gift_balance: f64,
    limit_mode: &'a str,
    currency: &'a str,
    status: &'a str,
    total_recharged: f64,
    total_consumed: f64,
    total_refunded: f64,
    total_adjusted: f64,
    updated_at: Option<u64>,
}

fn update_wallet_by_owner(
    wallets_by_id: &RwLock<BTreeMap<String, StoredWalletSnapshot>>,
    matches_owner: impl Fn(&StoredWalletSnapshot) -> bool,
    update: impl FnOnce(&mut StoredWalletSnapshot),
) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
    let mut wallets = wallets_by_id.write().expect("wallet repo lock");
    let Some(wallet) = wallets.values_mut().find(|wallet| matches_owner(wallet)) else {
        return Ok(None);
    };
    update(wallet);
    Ok(Some(wallet.clone()))
}

fn update_wallet_snapshot_by_owner(
    wallets_by_id: &RwLock<BTreeMap<String, StoredWalletSnapshot>>,
    matches_owner: impl Fn(&StoredWalletSnapshot) -> bool,
    update: WalletSnapshotUpdate<'_>,
) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
    update_wallet_by_owner(wallets_by_id, matches_owner, |wallet| {
        wallet.balance = update.balance;
        wallet.gift_balance = update.gift_balance;
        wallet.limit_mode = update.limit_mode.to_string();
        wallet.currency = update.currency.to_string();
        wallet.status = update.status.to_string();
        wallet.total_recharged = update.total_recharged;
        wallet.total_consumed = update.total_consumed;
        wallet.total_refunded = update.total_refunded;
        wallet.total_adjusted = update.total_adjusted;
        wallet.updated_at = update
            .updated_at
            .map(instant_from_unix_secs)
            .unwrap_or_else(Utc::now);
    })
}

fn initialize_auth_wallet_in_memory(
    wallets_by_id: &RwLock<BTreeMap<String, StoredWalletSnapshot>>,
    wallet_transactions_by_id: &RwLock<BTreeMap<String, StoredAdminWalletTransaction>>,
    user_id: Option<&str>,
    api_key_id: Option<&str>,
    initial_gift_usd: f64,
    unlimited: bool,
) -> Result<Option<(StoredWalletSnapshot, bool)>, DataLayerError> {
    let owner_id = user_id
        .or(api_key_id)
        .filter(|value| !value.trim().is_empty());
    if owner_id.is_none() || (user_id.is_some() && api_key_id.is_some()) {
        return Err(DataLayerError::InvalidInput(
            "wallet owner must be exactly one non-empty user or API-key id".to_string(),
        ));
    }
    if !initial_gift_usd.is_finite() {
        return Err(DataLayerError::InvalidInput(
            "initial gift amount must be finite".to_string(),
        ));
    }

    // Initialization is intentionally idempotent. Database backends enforce this
    // with the owner unique indexes; perform the same lookup before creating the
    // in-memory row so retries cannot mint another wallet or gift transaction.
    {
        let wallets = wallets_by_id.read().expect("wallet repo lock");
        let existing = wallets.values().find(|wallet| {
            if let Some(user_id) = user_id {
                wallet.user_id.as_deref() == Some(user_id) && wallet.api_key_id.is_none()
            } else if let Some(api_key_id) = api_key_id {
                wallet.api_key_id.as_deref() == Some(api_key_id) && wallet.user_id.is_none()
            } else {
                false
            }
        });
        if let Some(wallet) = existing {
            return Ok(Some((wallet.clone(), false)));
        }
    }

    let gift_amount = if unlimited {
        0.0
    } else {
        initial_gift_usd.max(0.0)
    };
    let wallet = StoredWalletSnapshot::new(
        uuid::Uuid::new_v4().to_string(),
        user_id.map(str::to_string),
        api_key_id.map(str::to_string),
        0.0,
        gift_amount,
        if unlimited { "unlimited" } else { "finite" }.to_string(),
        "USD".to_string(),
        "active".to_string(),
        0.0,
        0.0,
        0.0,
        gift_amount,
        Utc::now(),
    )?;
    wallets_by_id
        .write()
        .expect("wallet repo lock")
        .insert(wallet.id.clone(), wallet.clone());

    if gift_amount > 0.0 {
        let link_id = user_id.or(api_key_id).unwrap_or_default().to_string();
        let description = if api_key_id.is_some() {
            "独立余额 Key 初始赠款"
        } else {
            "用户初始赠款"
        };
        let transaction = StoredAdminWalletTransaction {
            id: uuid::Uuid::new_v4().to_string(),
            wallet_id: wallet.id.clone(),
            category: "gift".to_string(),
            reason_code: "gift_initial".to_string(),
            amount: gift_amount,
            balance_before: 0.0,
            balance_after: gift_amount,
            recharge_balance_before: 0.0,
            recharge_balance_after: 0.0,
            gift_balance_before: 0.0,
            gift_balance_after: gift_amount,
            link_type: Some("system_task".to_string()),
            link_id: Some(link_id),
            operator_id: None,
            operator_name: None,
            operator_email: None,
            description: Some(description.to_string()),
            created_at: Some(Utc::now()),
        };
        wallet_transactions_by_id
            .write()
            .expect("wallet repo lock")
            .insert(transaction.id.clone(), transaction);
    }

    Ok(Some((wallet, true)))
}

fn normalize_redeem_code(value: &str) -> Option<String> {
    let normalized = value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_uppercase())
        .collect::<String>();
    if normalized.len() < 16 {
        None
    } else {
        Some(normalized)
    }
}

fn format_redeem_code(normalized: &str) -> String {
    normalized
        .as_bytes()
        .chunks(8)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("-")
}

fn hash_redeem_code(normalized: &str) -> String {
    use sha2::Digest;

    hex::encode(sha2::Sha256::digest(normalized.as_bytes()))
}

fn mask_redeem_code(prefix: &str, suffix: &str) -> String {
    format!("{prefix}****{suffix}")
}

fn generate_redeem_code() -> String {
    format_redeem_code(
        &uuid::Uuid::new_v4()
            .simple()
            .to_string()
            .to_ascii_uppercase(),
    )
}

/// Same clamp rule as the SQL backend: a clamped deduction can only consume
/// the current (possibly negative) total, and clearing legacy negative totals
/// records the actual positive ledger delta.
fn effective_wallet_adjustment_amount(input: &AdjustWalletBalanceInput, before_total: f64) -> f64 {
    if input.clamp_deduction_to_available_balance && input.amount_usd < 0.0 {
        if before_total < 0.0 {
            -before_total
        } else {
            -(-input.amount_usd).min(before_total)
        }
    } else {
        input.amount_usd
    }
}

#[async_trait]
impl WalletReadRepository for InMemoryWalletRepository {
    async fn find(
        &self,
        key: WalletLookupKey<'_>,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        let wallets = self.wallets_by_id.read().expect("wallet repo lock");
        Ok(match key {
            WalletLookupKey::WalletId(wallet_id) => wallets.get(wallet_id).cloned(),
            WalletLookupKey::UserId(user_id) => wallets
                .values()
                .find(|wallet| wallet.user_id.as_deref() == Some(user_id))
                .cloned(),
            WalletLookupKey::ApiKeyId(api_key_id) => wallets
                .values()
                .find(|wallet| wallet.api_key_id.as_deref() == Some(api_key_id))
                .cloned(),
        })
    }

    async fn update_auth_user_wallet_limit_mode(
        &self,
        user_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        update_wallet_by_owner(
            &self.wallets_by_id,
            |wallet| wallet.user_id.as_deref() == Some(user_id),
            |wallet| {
                wallet.limit_mode = limit_mode.to_string();
                wallet.updated_at = Utc::now();
            },
        )
    }

    async fn update_auth_api_key_wallet_limit_mode(
        &self,
        api_key_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        update_wallet_by_owner(
            &self.wallets_by_id,
            |wallet| wallet.api_key_id.as_deref() == Some(api_key_id),
            |wallet| {
                wallet.limit_mode = limit_mode.to_string();
                wallet.updated_at = Utc::now();
            },
        )
    }

    async fn initialize_auth_user_wallet(
        &self,
        user_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        if user_id.trim().is_empty() {
            return Err(DataLayerError::InvalidInput(
                "user id is required to initialize a wallet".to_string(),
            ));
        }
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        initialize_auth_wallet_in_memory(
            &self.wallets_by_id,
            &self.wallet_transactions_by_id,
            Some(user_id),
            None,
            initial_gift_usd,
            unlimited,
        )
        .map(|result| result.map(|(wallet, _created)| wallet))
    }

    async fn initialize_auth_user_wallet_with_outcome(
        &self,
        user_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<InitializeAuthWalletOutcome>, DataLayerError> {
        if user_id.trim().is_empty() {
            return Err(DataLayerError::InvalidInput(
                "user id is required to initialize a wallet".to_string(),
            ));
        }
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        initialize_auth_wallet_in_memory(
            &self.wallets_by_id,
            &self.wallet_transactions_by_id,
            Some(user_id),
            None,
            initial_gift_usd,
            unlimited,
        )
        .map(|result| {
            result.map(|(wallet, created)| InitializeAuthWalletOutcome { wallet, created })
        })
    }

    async fn initialize_auth_api_key_wallet(
        &self,
        api_key_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        if api_key_id.trim().is_empty() {
            return Err(DataLayerError::InvalidInput(
                "api key id is required to initialize a wallet".to_string(),
            ));
        }
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        initialize_auth_wallet_in_memory(
            &self.wallets_by_id,
            &self.wallet_transactions_by_id,
            None,
            Some(api_key_id),
            initial_gift_usd,
            unlimited,
        )
        .map(|result| result.map(|(wallet, _created)| wallet))
    }

    async fn initialize_auth_api_key_wallet_with_outcome(
        &self,
        api_key_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<InitializeAuthWalletOutcome>, DataLayerError> {
        if api_key_id.trim().is_empty() {
            return Err(DataLayerError::InvalidInput(
                "api key id is required to initialize a wallet".to_string(),
            ));
        }
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        initialize_auth_wallet_in_memory(
            &self.wallets_by_id,
            &self.wallet_transactions_by_id,
            None,
            Some(api_key_id),
            initial_gift_usd,
            unlimited,
        )
        .map(|result| {
            result.map(|(wallet, created)| InitializeAuthWalletOutcome { wallet, created })
        })
    }

    async fn update_auth_user_wallet_snapshot(
        &self,
        user_id: &str,
        balance: f64,
        gift_balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_recharged: f64,
        total_consumed: f64,
        total_refunded: f64,
        total_adjusted: f64,
        updated_at: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        update_wallet_snapshot_by_owner(
            &self.wallets_by_id,
            |wallet| wallet.user_id.as_deref() == Some(user_id),
            WalletSnapshotUpdate {
                balance,
                gift_balance,
                limit_mode,
                currency,
                status,
                total_recharged,
                total_consumed,
                total_refunded,
                total_adjusted,
                updated_at,
            },
        )
    }

    async fn update_auth_api_key_wallet_snapshot(
        &self,
        api_key_id: &str,
        balance: f64,
        gift_balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_recharged: f64,
        total_consumed: f64,
        total_refunded: f64,
        total_adjusted: f64,
        updated_at: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        update_wallet_snapshot_by_owner(
            &self.wallets_by_id,
            |wallet| wallet.api_key_id.as_deref() == Some(api_key_id),
            WalletSnapshotUpdate {
                balance,
                gift_balance,
                limit_mode,
                currency,
                status,
                total_recharged,
                total_consumed,
                total_refunded,
                total_adjusted,
                updated_at,
            },
        )
    }

    async fn list_wallets_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, DataLayerError> {
        if user_ids.is_empty() {
            return Ok(Vec::new());
        }
        let user_set: std::collections::BTreeSet<&str> =
            user_ids.iter().map(String::as_str).collect();
        let wallets = self.wallets_by_id.read().expect("wallet repo lock");
        Ok(wallets
            .values()
            .filter(|wallet| {
                wallet
                    .user_id
                    .as_deref()
                    .map(|user_id| user_set.contains(user_id))
                    .unwrap_or(false)
            })
            .cloned()
            .collect())
    }

    async fn list_wallets_by_api_key_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, DataLayerError> {
        if api_key_ids.is_empty() {
            return Ok(Vec::new());
        }
        let key_set: std::collections::BTreeSet<&str> =
            api_key_ids.iter().map(String::as_str).collect();
        let wallets = self.wallets_by_id.read().expect("wallet repo lock");
        Ok(wallets
            .values()
            .filter(|wallet| {
                wallet
                    .api_key_id
                    .as_deref()
                    .map(|api_key_id| key_set.contains(api_key_id))
                    .unwrap_or(false)
            })
            .cloned()
            .collect())
    }

    async fn list_admin_wallets(
        &self,
        query: &AdminWalletListQuery,
    ) -> Result<StoredAdminWalletListPage, DataLayerError> {
        let wallets = self.wallets_by_id.read().expect("wallet repo lock");
        let mut items = wallets
            .values()
            .filter(|wallet| {
                query
                    .status
                    .as_deref()
                    .is_none_or(|expected| wallet.status == expected)
            })
            .filter(|wallet| {
                query
                    .user_id
                    .as_deref()
                    .is_none_or(|expected| wallet.user_id.as_deref() == Some(expected))
            })
            .filter(|wallet| match query.owner_type.as_deref() {
                Some("user") => wallet.user_id.is_some(),
                Some("api_key") => wallet.api_key_id.is_some(),
                _ => true,
            })
            .map(|wallet| StoredAdminWalletListItem {
                id: wallet.id.clone(),
                user_id: wallet.user_id.clone(),
                api_key_id: wallet.api_key_id.clone(),
                balance: wallet.balance,
                gift_balance: wallet.gift_balance,
                limit_mode: wallet.limit_mode.clone(),
                currency: wallet.currency.clone(),
                status: wallet.status.clone(),
                total_recharged: wallet.total_recharged,
                total_consumed: wallet.total_consumed,
                total_refunded: wallet.total_refunded,
                total_adjusted: wallet.total_adjusted,
                user_name: None,
                api_key_name: None,
                created_at: None,
                updated_at: Some(wallet.updated_at),
            })
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        let total = items.len() as u64;
        let items = items
            .into_iter()
            .skip(query.offset)
            .take(query.limit)
            .collect::<Vec<_>>();
        Ok(StoredAdminWalletListPage { items, total })
    }

    async fn list_admin_wallet_ledger(
        &self,
        _query: &AdminWalletLedgerQuery,
    ) -> Result<StoredAdminWalletLedgerPage, DataLayerError> {
        Ok(StoredAdminWalletLedgerPage::default())
    }

    async fn list_admin_wallet_refund_requests(
        &self,
        query: &AdminWalletRefundRequestListQuery,
    ) -> Result<StoredAdminWalletRefundRequestPage, DataLayerError> {
        let wallets = self.wallets_by_id.read().expect("wallet repo lock").clone();
        let mut items = self
            .refunds_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|refund| {
                query
                    .status
                    .as_deref()
                    .is_none_or(|expected| refund.status == expected)
            })
            .filter_map(|refund| {
                let wallet = wallets.get(&refund.wallet_id)?;
                // The admin refund-request queue is user-only: the SQL query
                // joins `wallets` with `w.user_id IS NOT NULL`, so API-key
                // wallet refunds never appear in its rows or total.
                wallet.user_id.as_ref()?;
                Some(StoredAdminWalletRefundRequestItem {
                    id: refund.id.clone(),
                    refund_no: refund.refund_no.clone(),
                    wallet_id: refund.wallet_id.clone(),
                    user_id: refund.user_id.clone(),
                    payment_order_id: refund.payment_order_id.clone(),
                    source_type: refund.source_type.clone(),
                    source_id: refund.source_id.clone(),
                    refund_mode: refund.refund_mode.clone(),
                    amount_usd: refund.amount_usd,
                    status: refund.status.clone(),
                    reason: refund.reason.clone(),
                    failure_reason: refund.failure_reason.clone(),
                    gateway_refund_id: refund.gateway_refund_id.clone(),
                    payout_method: refund.payout_method.clone(),
                    payout_reference: refund.payout_reference.clone(),
                    payout_proof: refund.payout_proof.clone(),
                    requested_by: refund.requested_by.clone(),
                    approved_by: refund.approved_by.clone(),
                    processed_by: refund.processed_by.clone(),
                    wallet_user_id: wallet.user_id.clone(),
                    wallet_user_name: None,
                    wallet_api_key_id: wallet.api_key_id.clone(),
                    api_key_name: None,
                    wallet_status: wallet.status.clone(),
                    created_at: Some(refund.created_at),
                    updated_at: Some(refund.updated_at),
                    processed_at: refund.processed_at,
                    completed_at: refund.completed_at,
                })
            })
            .collect::<Vec<_>>();
        items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        let total = items.len() as u64;
        let items = items
            .into_iter()
            .skip(query.offset)
            .take(query.limit)
            .collect();
        Ok(StoredAdminWalletRefundRequestPage { items, total })
    }

    async fn find_admin_wallet_transaction(
        &self,
        wallet_id: &str,
        transaction_id: &str,
    ) -> Result<Option<StoredAdminWalletTransaction>, DataLayerError> {
        Ok(self
            .wallet_transactions_by_id
            .read()
            .expect("wallet repo lock")
            .get(transaction_id)
            .filter(|tx| tx.wallet_id == wallet_id)
            .cloned())
    }

    async fn list_admin_wallet_transactions(
        &self,
        wallet_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<StoredAdminWalletTransactionPage, DataLayerError> {
        let mut items = self
            .wallet_transactions_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|tx| tx.wallet_id == wallet_id)
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        let total = items.len() as u64;
        let items = items.into_iter().skip(offset).take(limit).collect();
        Ok(StoredAdminWalletTransactionPage { items, total })
    }

    async fn find_wallet_today_usage(
        &self,
        _wallet_id: &str,
        _billing_timezone: &str,
    ) -> Result<Option<StoredWalletDailyUsageLedger>, DataLayerError> {
        Ok(None)
    }

    async fn list_wallet_daily_usage_history(
        &self,
        _wallet_id: &str,
        _billing_timezone: &str,
        _limit: usize,
    ) -> Result<StoredWalletDailyUsageLedgerPage, DataLayerError> {
        Ok(StoredWalletDailyUsageLedgerPage::default())
    }

    async fn list_admin_wallet_refunds(
        &self,
        wallet_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<StoredAdminWalletRefundPage, DataLayerError> {
        let mut items = self
            .refunds_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|refund| refund.wallet_id == wallet_id)
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        let total = items.len() as u64;
        let items = items.into_iter().skip(offset).take(limit).collect();
        Ok(StoredAdminWalletRefundPage { items, total })
    }

    async fn list_admin_payment_orders(
        &self,
        query: &AdminPaymentOrderListQuery,
    ) -> Result<StoredAdminPaymentOrderPage, DataLayerError> {
        let now = Utc::now();
        let mut items = self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|order| {
                query.status.as_deref().is_none_or(|expected| {
                    let effective = if order.status == "pending"
                        && order.expires_at.is_some_and(|value| value <= now)
                    {
                        "expired"
                    } else {
                        order.status.as_str()
                    };
                    effective == expected
                }) && query
                    .payment_method
                    .as_deref()
                    .is_none_or(|expected| order.payment_method == expected)
            })
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        let total = items.len() as u64;
        let items = items
            .into_iter()
            .skip(query.offset)
            .take(query.limit)
            .collect();
        Ok(StoredAdminPaymentOrderPage { items, total })
    }

    async fn find_admin_payment_order(
        &self,
        order_id: &str,
    ) -> Result<Option<StoredAdminPaymentOrder>, DataLayerError> {
        Ok(self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .get(order_id)
            .cloned())
    }

    async fn list_wallet_payment_orders_by_user_id(
        &self,
        user_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<StoredAdminPaymentOrderPage, DataLayerError> {
        let mut items = self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|order| {
                order.user_id.as_deref() == Some(user_id)
                    && order
                        .gateway_response
                        .as_ref()
                        .and_then(|value| value.get("order_kind"))
                        .and_then(serde_json::Value::as_str)
                        != Some("plan_purchase")
            })
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        let total = items.len() as u64;
        let items = items.into_iter().skip(offset).take(limit).collect();
        Ok(StoredAdminPaymentOrderPage { items, total })
    }

    async fn count_pending_refunds_by_user_id(&self, user_id: &str) -> Result<u64, DataLayerError> {
        const PENDING_REFUND_STATUSES: &[&str] = &["pending_approval", "approved", "processing"];
        Ok(self
            .refunds_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|refund| {
                refund.user_id.as_deref() == Some(user_id)
                    && PENDING_REFUND_STATUSES.contains(&refund.status.as_str())
            })
            .count() as u64)
    }

    async fn count_pending_payment_orders_by_user_id(
        &self,
        user_id: &str,
    ) -> Result<u64, DataLayerError> {
        const PENDING_PAYMENT_ORDER_STATUSES: &[&str] = &["pending", "paid"];
        Ok(self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|order| {
                order.user_id.as_deref() == Some(user_id)
                    && PENDING_PAYMENT_ORDER_STATUSES.contains(&order.status.as_str())
            })
            .count() as u64)
    }

    async fn find_wallet_payment_order_by_user_id(
        &self,
        user_id: &str,
        order_id: &str,
    ) -> Result<Option<StoredAdminPaymentOrder>, DataLayerError> {
        Ok(self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .get(order_id)
            .filter(|order| {
                order.user_id.as_deref() == Some(user_id)
                    && order
                        .gateway_response
                        .as_ref()
                        .and_then(|value| value.get("order_kind"))
                        .and_then(serde_json::Value::as_str)
                        != Some("plan_purchase")
            })
            .cloned())
    }

    async fn find_wallet_recharge_order_by_order_no(
        &self,
        user_id: &str,
        order_no: &str,
    ) -> Result<Option<StoredAdminPaymentOrder>, DataLayerError> {
        Ok(self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .find(|order| {
                order.user_id.as_deref() == Some(user_id)
                    && order.order_no == order_no
                    && order
                        .gateway_response
                        .as_ref()
                        .and_then(serde_json::Value::as_object)
                        .and_then(|object| object.get("order_kind"))
                        .and_then(serde_json::Value::as_str)
                        == Some("wallet_recharge")
            })
            .cloned())
    }

    async fn find_pending_plan_purchase_order_by_user_id(
        &self,
        user_id: &str,
        product_id: &str,
    ) -> Result<Option<StoredAdminPaymentOrder>, DataLayerError> {
        let now = Utc::now();
        Ok(self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|order| {
                order.user_id.as_deref() == Some(user_id)
                    && order.status == "pending"
                    && order.expires_at.is_some_and(|expires_at| expires_at > now)
                    && order
                        .gateway_response
                        .as_ref()
                        .is_some_and(|gateway_response| {
                            gateway_response
                                .get("order_kind")
                                .and_then(serde_json::Value::as_str)
                                == Some("plan_purchase")
                                && gateway_response
                                    .get("product_id")
                                    .and_then(serde_json::Value::as_str)
                                    == Some(product_id)
                        })
            })
            .max_by_key(|order| order.created_at)
            .cloned())
    }

    async fn find_payment_order_by_order_no(
        &self,
        order_no: &str,
    ) -> Result<Option<StoredAdminPaymentOrder>, DataLayerError> {
        Ok(self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .find(|order| order.order_no == order_no)
            .cloned())
    }

    async fn find_wallet_refund(
        &self,
        wallet_id: &str,
        refund_id: &str,
    ) -> Result<Option<StoredAdminWalletRefund>, DataLayerError> {
        Ok(self
            .refunds_by_id
            .read()
            .expect("wallet repo lock")
            .get(refund_id)
            .filter(|refund| refund.wallet_id == wallet_id)
            .cloned())
    }

    async fn list_admin_payment_callbacks(
        &self,
        payment_method: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<StoredAdminPaymentCallbackPage, DataLayerError> {
        let mut items = self
            .payment_callbacks_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|callback| {
                payment_method.is_none_or(|expected| callback.payment_method == expected)
            })
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        let total = items.len() as u64;
        let items = items.into_iter().skip(offset).take(limit).collect();
        Ok(StoredAdminPaymentCallbackPage { items, total })
    }

    async fn list_admin_redeem_code_batches(
        &self,
        query: &AdminRedeemCodeBatchListQuery,
    ) -> Result<StoredAdminRedeemCodeBatchPage, DataLayerError> {
        let mut items = self
            .redeem_batches_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|batch| {
                query
                    .status
                    .as_deref()
                    .is_none_or(|expected| batch.status == expected)
            })
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        let total = items.len() as u64;
        let items = items
            .into_iter()
            .skip(query.offset)
            .take(query.limit)
            .collect();
        Ok(StoredAdminRedeemCodeBatchPage { items, total })
    }

    async fn find_admin_redeem_code_batch(
        &self,
        batch_id: &str,
    ) -> Result<Option<StoredAdminRedeemCodeBatch>, DataLayerError> {
        Ok(self
            .redeem_batches_by_id
            .read()
            .expect("wallet repo lock")
            .get(batch_id)
            .cloned())
    }

    async fn list_admin_redeem_codes(
        &self,
        query: &AdminRedeemCodeListQuery,
    ) -> Result<StoredAdminRedeemCodePage, DataLayerError> {
        let mut items = self
            .redeem_codes_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|code| code.batch_id == query.batch_id)
            .filter(|code| {
                query
                    .status
                    .as_deref()
                    .is_none_or(|expected| code.status == expected)
            })
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        let total = items.len() as u64;
        let items = items
            .into_iter()
            .skip(query.offset)
            .take(query.limit)
            .collect();
        Ok(StoredAdminRedeemCodePage { items, total })
    }
}

/// Error for operations the in-memory backend does not model.
///
/// Returning a business-shaped answer (`None`, `NotFound`, `Failed`) makes an
/// unimplemented path indistinguishable from a real one, and tests then "prove"
/// behaviour the production backend never runs.
fn memory_backend_required(operation: &str) -> DataLayerError {
    DataLayerError::InvalidConfiguration(format!(
        "{operation} require the PostgreSQL backend; the in-memory wallet repository does not implement them"
    ))
}

#[async_trait]
impl WalletWriteRepository for InMemoryWalletRepository {
    async fn delete_wallet_if_unreferenced(
        &self,
        wallet_id: &str,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, DataLayerError> {
        if wallet_id.trim().is_empty() {
            return Ok(false);
        }
        let owner_matches = |wallet: &StoredWalletSnapshot| match owner {
            WalletLookupKey::UserId(user_id) => {
                !user_id.trim().is_empty()
                    && wallet.id == wallet_id
                    && wallet.user_id.as_deref() == Some(user_id)
                    && wallet.api_key_id.is_none()
            }
            WalletLookupKey::ApiKeyId(api_key_id) => {
                !api_key_id.trim().is_empty()
                    && wallet.id == wallet_id
                    && wallet.api_key_id.as_deref() == Some(api_key_id)
                    && wallet.user_id.is_none()
            }
            WalletLookupKey::WalletId(_) => false,
        };
        if matches!(owner, WalletLookupKey::WalletId(_)) {
            return Err(DataLayerError::InvalidInput(
                "wallet compensation requires an explicit user or API-key owner".to_string(),
            ));
        }
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");

        let wallet = {
            let wallets = self.wallets_by_id.read().expect("wallet repo lock");
            wallets
                .values()
                .find(|wallet| owner_matches(wallet))
                .cloned()
        };
        let Some(wallet) = wallet else {
            return Ok(false);
        };

        // Compensation is only allowed for an untouched, freshly-created wallet.  A journal
        // entry can race with an existing wallet lookup, and deleting a zero-reference wallet
        // with persisted funds would otherwise destroy those funds.
        if !wallet_is_untouched_for_compensation(&wallet) {
            return Ok(false);
        }
        let referenced = self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .any(|order| order.wallet_id == wallet.id)
            || self
                .refunds_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .any(|refund| refund.wallet_id == wallet.id)
            || self
                .wallet_transactions_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .any(|transaction| transaction.wallet_id == wallet.id)
            || self
                .redeem_codes_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .any(|code| code.redeemed_wallet_id.as_deref() == Some(wallet.id.as_str()));
        if referenced {
            return Ok(false);
        }

        let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
        let removable = wallets.get(&wallet.id).is_some_and(|current| {
            owner_matches(current)
                && current == &wallet
                && wallet_is_untouched_for_compensation(current)
        });
        if !removable {
            return Ok(false);
        }
        Ok(wallets.remove(&wallet.id).is_some())
    }

    async fn delete_wallet_if_snapshot_matches_and_unreferenced(
        &self,
        expected: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, DataLayerError> {
        if expected.id.trim().is_empty() {
            return Ok(false);
        }
        let owner_matches = |wallet: &StoredWalletSnapshot| match owner {
            WalletLookupKey::UserId(user_id) => {
                !user_id.trim().is_empty()
                    && wallet.id == expected.id
                    && wallet.user_id.as_deref() == Some(user_id)
                    && wallet.api_key_id.is_none()
            }
            WalletLookupKey::ApiKeyId(api_key_id) => {
                !api_key_id.trim().is_empty()
                    && wallet.id == expected.id
                    && wallet.api_key_id.as_deref() == Some(api_key_id)
                    && wallet.user_id.is_none()
            }
            WalletLookupKey::WalletId(_) => false,
        };
        if matches!(owner, WalletLookupKey::WalletId(_)) {
            return Err(DataLayerError::InvalidInput(
                "wallet compensation requires an explicit user or API-key owner".to_string(),
            ));
        }
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");

        let current = {
            let wallets = self.wallets_by_id.read().expect("wallet repo lock");
            wallets
                .get(&expected.id)
                .filter(|wallet| owner_matches(wallet))
                .cloned()
        };
        // Compare every field, including the owner and update timestamp.  A
        // mismatch means another operation touched the wallet, so compensation
        // must fail closed and preserve its funds.
        if current.as_ref() != Some(expected) {
            return Ok(false);
        }

        let referenced = self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .any(|order| order.wallet_id == expected.id)
            || self
                .refunds_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .any(|refund| refund.wallet_id == expected.id)
            || self
                .wallet_transactions_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .any(|transaction| transaction.wallet_id == expected.id)
            || self
                .redeem_codes_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .any(|code| code.redeemed_wallet_id.as_deref() == Some(expected.id.as_str()));
        if referenced {
            return Ok(false);
        }

        let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
        if wallets
            .get(&expected.id)
            .is_some_and(|wallet| owner_matches(wallet) && wallet == expected)
        {
            return Ok(wallets.remove(&expected.id).is_some());
        }
        Ok(false)
    }

    async fn restore_wallet_if_snapshot_matches(
        &self,
        before: &StoredWalletSnapshot,
        after: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, DataLayerError> {
        if before.id.trim().is_empty() || after.id.trim().is_empty() {
            return Ok(false);
        }
        if before.id != after.id {
            return Err(DataLayerError::InvalidInput(
                "wallet restore snapshots must reference the same wallet".to_string(),
            ));
        }
        let owner_matches = |wallet: &StoredWalletSnapshot| match owner {
            WalletLookupKey::UserId(user_id) => {
                !user_id.trim().is_empty()
                    && wallet.user_id.as_deref() == Some(user_id)
                    && wallet.api_key_id.is_none()
            }
            WalletLookupKey::ApiKeyId(api_key_id) => {
                !api_key_id.trim().is_empty()
                    && wallet.api_key_id.as_deref() == Some(api_key_id)
                    && wallet.user_id.is_none()
            }
            WalletLookupKey::WalletId(_) => false,
        };
        if matches!(owner, WalletLookupKey::WalletId(_)) {
            return Err(DataLayerError::InvalidInput(
                "wallet restore requires an explicit user or API-key owner".to_string(),
            ));
        }

        // Keep the compare and replacement atomic with the lifecycle operations. The map write
        // lock also prevents an ordinary wallet mutation from interleaving between the compare
        // and restore; a changed snapshot therefore fails closed instead of being overwritten.
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
        let Some(current) = wallets.get(&after.id) else {
            return Ok(false);
        };
        if current != after || !owner_matches(current) || !owner_matches(before) {
            return Ok(false);
        }
        wallets.insert(before.id.clone(), before.clone());
        Ok(true)
    }

    async fn delete_provisional_auth_user_wallet(
        &self,
        wallet_id: &str,
        user_id: &str,
    ) -> Result<bool, DataLayerError> {
        if wallet_id.trim().is_empty() || user_id.trim().is_empty() {
            return Ok(false);
        }
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");

        // Provisioning rollback is deliberately fail-closed. The only
        // transaction that may exist is the deterministic initial gift entry;
        // any other financial artifact makes the wallet ineligible for purge.
        let wallet = {
            let wallets = self.wallets_by_id.read().expect("wallet repo lock");
            wallets
                .values()
                .find(|wallet| {
                    wallet.id == wallet_id
                        && wallet.user_id.as_deref() == Some(user_id)
                        && wallet.api_key_id.is_none()
                        && wallet.balance == 0.0
                        && wallet.total_recharged == 0.0
                        && wallet.total_consumed == 0.0
                        && wallet.total_refunded == 0.0
                        && wallet.total_adjusted == wallet.gift_balance
                        && wallet.gift_balance >= 0.0
                        && wallet.status == "active"
                        && matches!(wallet.limit_mode.as_str(), "finite" | "unlimited")
                        && wallet.currency == "USD"
                })
                .cloned()
        };
        let Some(wallet) = wallet else {
            return Ok(false);
        };

        let transactions = self
            .wallet_transactions_by_id
            .read()
            .expect("wallet repo lock");
        let transaction_matches =
            provisional_auth_wallet_transactions_match(&transactions, &wallet, user_id);
        drop(transactions);
        if !transaction_matches {
            return Ok(false);
        }

        if self
            .payment_orders_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .any(|order| order.wallet_id == wallet.id)
            || self
                .refunds_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .any(|refund| refund.wallet_id == wallet.id)
            || self
                .redeem_codes_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .any(|code| code.redeemed_wallet_id.as_deref() == Some(wallet.id.as_str()))
        {
            return Ok(false);
        }

        // Snapshot updates do not take `wallet_lifecycle_lock`; hold the
        // wallet write lock through the final compare and removal so a credit
        // cannot land after the check but before deletion. Re-check the
        // transaction set under its write lock as well, since a concurrent
        // financial entry must make this compensation fail closed.
        let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
        if wallets.get(&wallet.id) != Some(&wallet) {
            return Ok(false);
        }
        let mut transactions = self
            .wallet_transactions_by_id
            .write()
            .expect("wallet repo lock");
        if !provisional_auth_wallet_transactions_match(&transactions, &wallet, user_id) {
            return Ok(false);
        }
        transactions.retain(|_, transaction| transaction.wallet_id != wallet.id);
        Ok(wallets.remove(&wallet.id).is_some())
    }

    async fn create_wallet_recharge_order(
        &self,
        mut input: CreateWalletRechargeOrderInput,
    ) -> Result<CreateWalletRechargeOrderOutcome, DataLayerError> {
        input.payment_method = canonicalize_payment_method(&input.payment_method)
            .map_err(DataLayerError::InvalidInput)?;
        validate_wallet_recharge_order_input(&input).map_err(DataLayerError::InvalidInput)?;
        if !input.amount_usd.is_finite()
            || input.amount_usd <= 0.0
            || input
                .pay_amount
                .is_some_and(|value| !value.is_finite() || value <= 0.0)
            || input
                .exchange_rate
                .is_some_and(|value| !value.is_finite() || value <= 0.0)
        {
            return Err(DataLayerError::InvalidInput(
                "invalid wallet recharge numeric fields".to_string(),
            ));
        }
        let mut gateway_response =
            project_wallet_recharge_gateway_response(&input.gateway_response)
                .map_err(DataLayerError::InvalidInput)?;
        if !gateway_response.is_object() {
            return Err(DataLayerError::InvalidInput(
                "wallet recharge gateway response must be an object".to_string(),
            ));
        }
        let gateway_object = gateway_response
            .as_object_mut()
            .expect("validated wallet recharge gateway response");
        if let Some(provider) = input.payment_provider.as_deref() {
            gateway_object.insert(
                "payment_provider".to_string(),
                serde_json::Value::String(provider.trim().to_ascii_lowercase()),
            );
        }
        if let Some(channel) = input.payment_channel.as_deref() {
            gateway_object.insert(
                "payment_channel".to_string(),
                serde_json::Value::String(channel.trim().to_ascii_lowercase()),
            );
        }
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        let now = Utc::now();
        // Keep the wallet and payment-order locks in separate scopes.  The
        // repository stores them in independent maps, and holding one while
        // acquiring the other can deadlock with refund/order readers.
        let (wallet_id, created_wallet) = {
            let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
            let existing_wallet = wallets
                .values()
                .find(|wallet| wallet.user_id.as_deref() == Some(input.user_id.as_str()))
                .map(|wallet| (wallet.id.clone(), wallet.status.clone()));
            if existing_wallet
                .as_ref()
                .is_some_and(|(_, status)| status != "active")
            {
                return Ok(CreateWalletRechargeOrderOutcome::WalletInactive);
            }

            match existing_wallet {
                Some((wallet_id, _)) => (wallet_id, false),
                None => {
                    let wallet_id = input
                        .preferred_wallet_id
                        .clone()
                        .unwrap_or_else(|| format!("wallet-{}", uuid::Uuid::new_v4()));
                    if wallets.contains_key(&wallet_id) {
                        return Err(DataLayerError::InvalidInput(
                            "wallet identifier already belongs to another owner".to_string(),
                        ));
                    }
                    let wallet = StoredWalletSnapshot::new(
                        wallet_id.clone(),
                        Some(input.user_id.clone()),
                        None,
                        0.0,
                        0.0,
                        "finite".to_string(),
                        "USD".to_string(),
                        "active".to_string(),
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                        now,
                    )?;
                    wallets.insert(wallet_id.clone(), wallet);
                    (wallet_id, true)
                }
            }
        };

        let replay_input = input.clone();
        let order = StoredAdminPaymentOrder {
            id: format!("payment-order-{}", uuid::Uuid::new_v4()),
            order_no: input.order_no,
            wallet_id: wallet_id.clone(),
            user_id: Some(input.user_id),
            amount_usd: input.amount_usd,
            pay_amount: input.pay_amount,
            pay_currency: input.pay_currency,
            exchange_rate: input.exchange_rate,
            refunded_amount_usd: 0.0,
            refundable_amount_usd: 0.0,
            payment_method: input.payment_method,
            payment_provider: input.payment_provider,
            order_kind: "wallet_recharge".to_string(),
            gateway_order_id: Some(input.gateway_order_id),
            gateway_response: Some(gateway_response),
            status: "pending".to_string(),
            created_at: now,
            paid_at: None,
            credited_at: None,
            expires_at: Some(input.expires_at),
        };
        match self.insert_wallet_recharge_order_unique(
            order.clone(),
            now.timestamp().max(0) as u64,
            &replay_input,
        ) {
            Ok((Some(existing), true)) => {
                if created_wallet {
                    self.remove_created_wallet_if_unreferenced(&wallet_id);
                }
                return Ok(CreateWalletRechargeOrderOutcome::Created(existing));
            }
            Ok((Some(existing), false)) => {
                if created_wallet {
                    self.remove_created_wallet_if_unreferenced(&wallet_id);
                }
                return Ok(CreateWalletRechargeOrderOutcome::Existing(existing));
            }
            Ok((None, false)) => {}
            Ok((None, true)) => {
                if created_wallet {
                    self.remove_created_wallet_if_unreferenced(&wallet_id);
                }
                return Err(DataLayerError::InvalidInput(
                    "reclaimed recharge order disappeared".to_string(),
                ));
            }
            Err(error) => {
                if created_wallet {
                    self.remove_created_wallet_if_unreferenced(&wallet_id);
                }
                return Err(error);
            }
        }
        Ok(CreateWalletRechargeOrderOutcome::Created(order))
    }

    async fn update_wallet_recharge_checkout(
        &self,
        input: UpdateWalletRechargeCheckoutInput,
    ) -> Result<WalletMutationOutcome<StoredAdminPaymentOrder>, DataLayerError> {
        if input.order_id.trim().is_empty() || input.gateway_order_id.trim().is_empty() {
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge checkout identifiers are required".to_string(),
            ));
        }
        let gateway_response =
            match project_wallet_recharge_gateway_response(&input.gateway_response) {
                Ok(value) => value,
                Err(error) => return Ok(WalletMutationOutcome::Invalid(error)),
            };
        let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
        let Some(current_order) = orders.get(&input.order_id) else {
            return Ok(WalletMutationOutcome::NotFound);
        };
        let is_wallet_recharge = current_order
            .gateway_response
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .and_then(|object| object.get("order_kind"))
            .and_then(serde_json::Value::as_str)
            == Some("wallet_recharge");
        if !is_wallet_recharge {
            return Ok(WalletMutationOutcome::Invalid(
                "payment order is not a wallet recharge".to_string(),
            ));
        }
        let current_is_checkout_placeholder =
            wallet_recharge_order_is_checkout_placeholder(current_order);
        let current_token = current_order
            .gateway_response
            .as_ref()
            .and_then(wallet_recharge_checkout_claim_token);
        let requested_token = wallet_recharge_checkout_claim_token(&gateway_response);
        if current_token.is_some() && current_token != requested_token {
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge checkout claim is no longer current".to_string(),
            ));
        }
        if current_order.status != "pending" {
            if current_order.gateway_order_id.as_deref() == Some(input.gateway_order_id.as_str()) {
                return Ok(WalletMutationOutcome::Applied(current_order.clone()));
            }
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge order is no longer pending".to_string(),
            ));
        }
        if current_order
            .expires_at
            .is_none_or(|expires_at| expires_at <= Utc::now())
        {
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge order is expired".to_string(),
            ));
        }
        // The initial row stores the order number as a temporary gateway id.
        // Once a provider checkout is persisted, a concurrent creator must
        // not overwrite that evidence with a second provider checkout.
        if current_order
            .gateway_order_id
            .as_deref()
            .is_some_and(|existing| {
                existing != input.gateway_order_id.as_str()
                    && existing != current_order.order_no.as_str()
                    && !current_is_checkout_placeholder
            })
        {
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge checkout is already bound".to_string(),
            ));
        }
        let payment_method = current_order.payment_method.clone();
        if orders.values().any(|existing| {
            existing.id != input.order_id
                && existing.payment_method == payment_method
                && existing.gateway_order_id.as_deref() == Some(input.gateway_order_id.as_str())
        }) {
            return Ok(WalletMutationOutcome::Invalid(
                "payment gateway order already belongs to another order".to_string(),
            ));
        }
        let order = orders
            .get_mut(&input.order_id)
            .expect("wallet recharge order disappeared while write lock held");
        order.gateway_order_id = Some(input.gateway_order_id);
        order.gateway_response = Some(gateway_response);
        Ok(WalletMutationOutcome::Applied(order.clone()))
    }

    async fn compare_and_swap_payment_order_stripe_client_secret(
        &self,
        input: CompareAndSwapPaymentOrderStripeClientSecretInput,
    ) -> Result<bool, DataLayerError> {
        let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
        let Some(current) = orders.get(&input.order_id) else {
            return Ok(false);
        };
        let Some(replacement) = payment_order_stripe_client_secret_cas_replacement(current, &input)
            .map_err(DataLayerError::InvalidInput)?
        else {
            return Ok(false);
        };
        let current = orders
            .get_mut(&input.order_id)
            .expect("payment order disappeared while write lock held");
        current.gateway_response = Some(replacement);
        Ok(true)
    }

    async fn fail_wallet_recharge_checkout(
        &self,
        input: FailWalletRechargeCheckoutInput,
    ) -> Result<WalletMutationOutcome<StoredAdminPaymentOrder>, DataLayerError> {
        if input.order_id.trim().is_empty()
            || input.claim_token.trim().is_empty()
            || input.claim_token.len() > 128
        {
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge checkout failure identifiers are required".to_string(),
            ));
        }
        let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
        let Some(order) = orders.get_mut(&input.order_id) else {
            return Ok(WalletMutationOutcome::NotFound);
        };
        if !wallet_recharge_order_is_checkout_placeholder(order) {
            return Ok(WalletMutationOutcome::Invalid(
                "payment order is not a checkout placeholder".to_string(),
            ));
        }
        let current_token = order
            .gateway_response
            .as_ref()
            .and_then(wallet_recharge_checkout_claim_token);
        if current_token != Some(input.claim_token.trim()) {
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge checkout claim is no longer current".to_string(),
            ));
        }
        if order.status != "pending" {
            return Ok(WalletMutationOutcome::Applied(order.clone()));
        }
        let failed = if input.provider_request_may_have_succeeded {
            wallet_recharge_checkout_uncertain_response(
                order.gateway_response.as_ref(),
                &input.reason,
                current_unix_secs(),
            )
        } else {
            wallet_recharge_checkout_failed_response(
                order.gateway_response.as_ref(),
                &input.reason,
                current_unix_secs(),
            )
        };
        order.gateway_response = Some(failed);
        order.status = "failed".to_string();
        Ok(WalletMutationOutcome::Applied(order.clone()))
    }

    async fn reclaim_wallet_recharge_checkout(
        &self,
        input: ReclaimWalletRechargeCheckoutInput,
    ) -> Result<WalletMutationOutcome<StoredAdminPaymentOrder>, DataLayerError> {
        if input.order_id.trim().is_empty()
            || input.claim_token.trim().is_empty()
            || input.claim_token.len() > 128
            || input.expires_at <= Utc::now()
        {
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge checkout reclaim identifiers are invalid".to_string(),
            ));
        }
        // Keep the in-memory backend aligned with SQL backends: a reclaim may
        // only install a server-created placeholder, never provider checkout
        // evidence supplied by an internal caller.
        if !wallet_recharge_response_is_checkout_placeholder(&input.gateway_response) {
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge reclaim response must be a placeholder".to_string(),
            ));
        }
        let now_unix_secs = current_unix_secs();
        let response = wallet_recharge_checkout_claim_response(
            &input.gateway_response,
            &input.claim_token,
            now_unix_secs,
        )
        .map_err(DataLayerError::InvalidInput)?;
        let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
        let Some(order) = orders.get_mut(&input.order_id) else {
            return Ok(WalletMutationOutcome::NotFound);
        };
        if !wallet_recharge_order_is_reclaimable_placeholder(order, now_unix_secs) {
            return Ok(WalletMutationOutcome::Invalid(
                "wallet recharge checkout is still in progress or already completed".to_string(),
            ));
        }
        order.gateway_response = Some(response);
        order.gateway_order_id = Some(order.order_no.clone());
        order.status = "pending".to_string();
        order.expires_at = Some(input.expires_at);
        Ok(WalletMutationOutcome::Applied(order.clone()))
    }

    async fn create_plan_purchase_order(
        &self,
        mut input: CreatePlanPurchaseOrderInput,
    ) -> Result<CreatePlanPurchaseOrderOutcome, DataLayerError> {
        input.payment_method = canonicalize_payment_method(&input.payment_method)
            .map_err(DataLayerError::InvalidInput)?;
        validate_plan_purchase_order_input(&input).map_err(DataLayerError::InvalidInput)?;
        let projected_gateway_response = project_wallet_gateway_response(&input.gateway_response)
            .map_err(DataLayerError::InvalidInput)?;
        let entitlements = input
            .product_snapshot
            .get("entitlements")
            .or_else(|| input.product_snapshot.get("entitlements_json"))
            .cloned()
            .unwrap_or_else(|| serde_json::json!([]));
        validate_plan_wallet_credit_entitlements(&entitlements)
            .map_err(DataLayerError::InvalidInput)?;
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        let wallet_id = {
            let wallets = self.wallets_by_id.read().expect("wallet repo lock");
            let Some(wallet) = wallets
                .values()
                .find(|wallet| wallet.user_id.as_deref() == Some(input.user_id.as_str()))
            else {
                return Ok(CreatePlanPurchaseOrderOutcome::WalletInactive);
            };
            if wallet.status != "active" {
                return Ok(CreatePlanPurchaseOrderOutcome::WalletInactive);
            }
            wallet.id.clone()
        };
        let max_active_per_user = input
            .product_snapshot
            .get("max_active_per_user")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(1)
            .max(1);
        let purchase_limit_scope = input
            .product_snapshot
            .get("purchase_limit_scope")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("active_period");
        if purchase_limit_scope != "unlimited" {
            let now = Utc::now();
            let existing_count = self
                .payment_orders_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .filter(|order| order.user_id.as_deref() == Some(input.user_id.as_str()))
                .filter(|order| {
                    let Some(gateway_response) = order.gateway_response.as_ref() else {
                        return false;
                    };
                    gateway_response
                        .get("order_kind")
                        .and_then(serde_json::Value::as_str)
                        == Some("plan_purchase")
                        && gateway_response
                            .get("product_id")
                            .and_then(serde_json::Value::as_str)
                            == Some(input.product_id.as_str())
                })
                .filter(|order| {
                    if order.status == "pending" {
                        return order.expires_at.is_some_and(|expires_at| expires_at > now);
                    }
                    if purchase_limit_scope == "lifetime" {
                        return order.status == "credited";
                    }
                    order.status == "credited"
                        && order.expires_at.is_some_and(|expires_at| expires_at > now)
                })
                .count() as i64;
            if existing_count >= max_active_per_user {
                return Ok(CreatePlanPurchaseOrderOutcome::ActivePlanLimitReached);
            }
        }
        let mut gateway_response = match projected_gateway_response {
            serde_json::Value::Object(map) => map,
            value => {
                let mut map = serde_json::Map::new();
                map.insert("raw".to_string(), value);
                map
            }
        };
        gateway_response.insert(
            "order_kind".to_string(),
            serde_json::Value::String("plan_purchase".to_string()),
        );
        gateway_response.insert(
            "product_id".to_string(),
            serde_json::Value::String(input.product_id),
        );
        gateway_response.insert("product_snapshot".to_string(), input.product_snapshot);
        let order = StoredAdminPaymentOrder {
            id: format!("payment-order-{}", uuid::Uuid::new_v4()),
            order_no: input.order_no,
            wallet_id,
            user_id: Some(input.user_id),
            amount_usd: input.amount_usd,
            pay_amount: Some(input.pay_amount),
            pay_currency: Some(input.pay_currency),
            exchange_rate: Some(input.exchange_rate),
            refunded_amount_usd: 0.0,
            refundable_amount_usd: 0.0,
            payment_method: input.payment_method,
            payment_provider: input.payment_provider,
            order_kind: "plan_purchase".to_string(),
            gateway_order_id: Some(input.gateway_order_id),
            gateway_response: Some(serde_json::Value::Object(gateway_response)),
            status: "pending".to_string(),
            created_at: Utc::now(),
            paid_at: None,
            credited_at: None,
            expires_at: Some(input.expires_at),
        };
        self.insert_payment_order_unique(order.clone())?;
        Ok(CreatePlanPurchaseOrderOutcome::Created(order))
    }

    async fn create_wallet_refund_request(
        &self,
        input: CreateWalletRefundRequestInput,
    ) -> Result<CreateWalletRefundRequestOutcome, DataLayerError> {
        if !input.amount_usd.is_finite() || input.amount_usd <= 0.0 {
            return Ok(CreateWalletRefundRequestOutcome::InvalidInput(
                "refund amount must be finite and greater than zero".to_string(),
            ));
        }
        if input
            .idempotency_key
            .as_deref()
            .is_some_and(|key| key.trim().is_empty() || key.chars().count() > 128)
        {
            return Ok(CreateWalletRefundRequestOutcome::InvalidInput(
                "refund idempotency key is invalid".to_string(),
            ));
        }
        // SQL backends lock the wallet row while reserving a refund. Serialize
        // the in-memory equivalent so concurrent requests cannot both spend
        // the same available balance or race compensation cleanup. Keep both
        // locks in this order everywhere: lifecycle first, reservation second.
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        let _reservation_guard = self
            .refund_creation_lock
            .lock()
            .expect("wallet refund creation lock");
        let wallet = {
            let wallets = self.wallets_by_id.read().expect("wallet repo lock");
            let Some(wallet) = wallets.get(&input.wallet_id) else {
                return Ok(CreateWalletRefundRequestOutcome::WalletMissing);
            };
            if wallet.user_id.as_deref() != Some(input.user_id.as_str()) {
                return Ok(CreateWalletRefundRequestOutcome::WalletMissing);
            }
            wallet.clone()
        };
        if !wallet.balance.is_finite() {
            return Ok(CreateWalletRefundRequestOutcome::InvalidInput(
                "wallet recharge balance is invalid".to_string(),
            ));
        }

        if let Some(idempotency_key) = input.idempotency_key.as_deref() {
            let key = (input.user_id.clone(), idempotency_key.to_string());
            if let Some(refund_id) = self
                .refund_idempotency_to_id
                .read()
                .expect("wallet repo lock")
                .get(&key)
                .cloned()
            {
                if let Some(refund) = self
                    .refunds_by_id
                    .read()
                    .expect("wallet repo lock")
                    .get(&refund_id)
                    .cloned()
                {
                    return Ok(CreateWalletRefundRequestOutcome::Duplicate(refund));
                }
                return Ok(CreateWalletRefundRequestOutcome::DuplicateRejected);
            }
        }

        let reserved_amount = self
            .refunds_by_id
            .read()
            .expect("wallet repo lock")
            .values()
            .filter(|refund| {
                refund.wallet_id == input.wallet_id
                    && matches!(refund.status.as_str(), "pending_approval" | "approved")
            })
            .try_fold(0.0_f64, |total, refund| {
                let amount = refund.amount_usd;
                if !amount.is_finite() || amount <= 0.0 {
                    return None;
                }
                let next = total + amount;
                next.is_finite().then_some(next)
            });
        let Some(reserved_amount) = reserved_amount else {
            return Ok(CreateWalletRefundRequestOutcome::InvalidInput(
                "wallet refund reservation is invalid".to_string(),
            ));
        };
        let available_balance = wallet.balance - reserved_amount;
        if !available_balance.is_finite() || input.amount_usd > available_balance {
            return Ok(CreateWalletRefundRequestOutcome::RefundAmountExceedsAvailableBalance);
        }

        let mut resolved_payment_method: Option<String> = None;
        if let Some(order_id) = input.payment_order_id.as_deref() {
            let order = {
                let orders = self.payment_orders_by_id.read().expect("wallet repo lock");
                let Some(order) = orders.get(order_id) else {
                    return Ok(CreateWalletRefundRequestOutcome::PaymentOrderNotFound);
                };
                if order.wallet_id != input.wallet_id || order.status != "credited" {
                    return Ok(CreateWalletRefundRequestOutcome::PaymentOrderNotRefundable);
                }
                order.clone()
            };
            let reserved_for_order = self
                .refunds_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .filter(|refund| {
                    refund.payment_order_id.as_deref() == Some(order_id)
                        && matches!(refund.status.as_str(), "pending_approval" | "approved")
                })
                .try_fold(0.0_f64, |total, refund| {
                    let amount = refund.amount_usd;
                    if !amount.is_finite() || amount <= 0.0 {
                        return None;
                    }
                    let next = total + amount;
                    next.is_finite().then_some(next)
                });
            if !payment_order_refund_amounts_are_consistent(
                order.amount_usd,
                order.refunded_amount_usd,
                order.refundable_amount_usd,
            ) {
                return Ok(CreateWalletRefundRequestOutcome::InvalidInput(
                    "payment order refund amounts are invalid".to_string(),
                ));
            }
            let Some(reserved_for_order) = reserved_for_order else {
                return Ok(CreateWalletRefundRequestOutcome::InvalidInput(
                    "payment order refund reservation is invalid".to_string(),
                ));
            };
            let available_order_amount = order.refundable_amount_usd - reserved_for_order;
            if !available_order_amount.is_finite() || input.amount_usd > available_order_amount {
                return Ok(
                    CreateWalletRefundRequestOutcome::RefundAmountExceedsAvailableOrderAmount,
                );
            }
            resolved_payment_method = Some(order.payment_method.clone());
        }

        let canonical = canonicalize_wallet_refund_fields(
            input.payment_order_id.as_deref(),
            input.source_type.as_deref(),
            input.source_id.as_deref(),
            input.refund_mode.as_deref(),
            resolved_payment_method.as_deref(),
        )
        .map_err(DataLayerError::InvalidInput)?;
        let idempotency_key = input.idempotency_key.clone();
        let user_id = input.user_id.clone();

        let now = Utc::now();
        let refund = StoredAdminWalletRefund {
            id: format!("refund-{}", uuid::Uuid::new_v4()),
            refund_no: input.refund_no,
            wallet_id: input.wallet_id,
            user_id: Some(input.user_id),
            payment_order_id: input.payment_order_id.clone(),
            source_type: canonical.source_type,
            source_id: canonical.source_id,
            refund_mode: canonical.refund_mode,
            amount_usd: input.amount_usd,
            status: "pending_approval".to_string(),
            reason: input.reason,
            failure_reason: None,
            gateway_refund_id: None,
            payout_method: None,
            payout_reference: None,
            payout_proof: None,
            requested_by: None,
            approved_by: None,
            processed_by: None,
            created_at: now,
            updated_at: now,
            processed_at: None,
            completed_at: None,
        };
        self.refunds_by_id
            .write()
            .expect("wallet repo lock")
            .insert(refund.id.clone(), refund.clone());
        if let Some(idempotency_key) = idempotency_key {
            self.refund_idempotency_to_id
                .write()
                .expect("wallet repo lock")
                .insert((user_id, idempotency_key), refund.id.clone());
        }
        Ok(CreateWalletRefundRequestOutcome::Created(refund))
    }

    async fn process_payment_callback(
        &self,
        mut input: ProcessPaymentCallbackInput,
    ) -> Result<ProcessPaymentCallbackOutcome, DataLayerError> {
        input
            .canonicalize_and_validate()
            .map_err(DataLayerError::InvalidInput)?;
        // Reporting `Failed` makes the caller treat this as a payment that was
        // rejected; the truth is that this backend cannot settle payments at all.
        Err(memory_backend_required("payment callbacks"))
    }

    async fn adjust_wallet_balance(
        &self,
        input: AdjustWalletBalanceInput,
    ) -> Result<Option<(StoredWalletSnapshot, Option<StoredAdminWalletTransaction>)>, DataLayerError>
    {
        if !input.amount_usd.is_finite() || input.amount_usd == 0.0 {
            return Err(DataLayerError::InvalidInput(
                "adjustment amount must be finite and non-zero".to_string(),
            ));
        }
        let batch_context = input.batch_context.clone();
        // Match the SQL transaction: a batch row must already exist, the user
        // must be one of its targets, and a recorded outcome is final. A
        // recorded failure is surfaced as "wallet unavailable" (`None`), while
        // an already-succeeded user replays the current wallet without a second
        // ledger entry.
        let mut already_applied = false;
        if let Some(context) = batch_context.as_ref() {
            let batches = self
                .wallet_balance_batches_by_id
                .read()
                .expect("wallet repo lock");
            let Some(batch) = batches.get(&(
                context.admin_user_id.clone(),
                context.idempotency_key.clone(),
            )) else {
                return Err(DataLayerError::InvalidInput(
                    "admin wallet batch was not prepared".to_string(),
                ));
            };
            if !batch
                .target_user_ids
                .iter()
                .any(|user_id| user_id == &context.user_id)
            {
                return Err(DataLayerError::InvalidInput(
                    "user is outside the prepared admin wallet batch".to_string(),
                ));
            }
            match batch.user_outcomes.get(&context.user_id) {
                Some(AdminUserWalletBalanceBatchUserOutcome::Succeeded) => {
                    already_applied = true;
                }
                Some(AdminUserWalletBalanceBatchUserOutcome::Failed(_)) => {
                    return Ok(None);
                }
                None => {}
            }
        }

        let (wallet, transaction) = {
            let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
            let Some(wallet) = wallets.get_mut(&input.wallet_id) else {
                return Ok(None);
            };
            if let Some(context) = batch_context.as_ref() {
                if wallet.user_id.as_deref() != Some(context.user_id.as_str()) {
                    return Ok(None);
                }
            }
            let before_recharge = wallet.balance;
            let before_gift = wallet.gift_balance;
            let before_total = before_recharge + before_gift;
            let before_total_adjusted = wallet.total_adjusted;
            if !before_recharge.is_finite()
                || !before_gift.is_finite()
                || !before_total.is_finite()
                || !before_total_adjusted.is_finite()
            {
                return Err(DataLayerError::UnexpectedValue(
                    "wallet balance is invalid".to_string(),
                ));
            }
            if already_applied {
                return Ok(Some((wallet.clone(), None)));
            }
            let amount_usd = effective_wallet_adjustment_amount(&input, before_total);
            if amount_usd == 0.0 {
                // A clamped-to-zero batch item still records a succeeded
                // outcome so a replay does not try (and fail) again.
                (wallet.clone(), None)
            } else {
                let mut after_recharge = before_recharge;
                let mut after_gift = before_gift;
                if amount_usd > 0.0 {
                    if input.balance_type.eq_ignore_ascii_case("gift") {
                        after_gift += amount_usd;
                    } else {
                        after_recharge += amount_usd;
                    }
                } else {
                    let mut remaining = -amount_usd;
                    let consume_positive_bucket = |balance: &mut f64, to_consume: &mut f64| {
                        if *to_consume <= 0.0 {
                            return;
                        }
                        let available = (*balance).max(0.0);
                        let consumed = available.min(*to_consume);
                        *balance -= consumed;
                        *to_consume -= consumed;
                    };
                    if input.balance_type.eq_ignore_ascii_case("gift") {
                        consume_positive_bucket(&mut after_gift, &mut remaining);
                        consume_positive_bucket(&mut after_recharge, &mut remaining);
                    } else {
                        consume_positive_bucket(&mut after_recharge, &mut remaining);
                        consume_positive_bucket(&mut after_gift, &mut remaining);
                    }
                    if remaining > 0.0 {
                        after_recharge -= remaining;
                    }
                }
                let after_total = after_recharge + after_gift;
                let after_total_adjusted = before_total_adjusted + amount_usd;
                if !after_recharge.is_finite()
                    || !after_gift.is_finite()
                    || !after_total.is_finite()
                    || !after_total_adjusted.is_finite()
                {
                    return Err(DataLayerError::UnexpectedValue(
                        "wallet balance overflow during admin adjustment".to_string(),
                    ));
                }
                wallet.balance = after_recharge;
                wallet.gift_balance = after_gift;
                wallet.total_adjusted = after_total_adjusted;
                wallet.updated_at = Utc::now();
                let wallet = wallet.clone();
                let description = input
                    .description
                    .as_deref()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or("管理员调账")
                    .to_string();
                let transaction = StoredAdminWalletTransaction {
                    id: uuid::Uuid::new_v4().to_string(),
                    wallet_id: wallet.id.clone(),
                    category: "adjust".to_string(),
                    reason_code: "adjust_admin".to_string(),
                    amount: amount_usd,
                    balance_before: before_total,
                    balance_after: after_total,
                    recharge_balance_before: before_recharge,
                    recharge_balance_after: after_recharge,
                    gift_balance_before: before_gift,
                    gift_balance_after: after_gift,
                    link_type: Some("admin_action".to_string()),
                    link_id: Some(wallet.id.clone()),
                    operator_id: input.operator_id.clone(),
                    operator_name: None,
                    operator_email: None,
                    description: Some(description),
                    created_at: Some(Utc::now()),
                };
                (wallet, Some(transaction))
            }
        };
        if let Some(transaction) = transaction.as_ref() {
            self.wallet_transactions_by_id
                .write()
                .expect("wallet repo lock")
                .insert(transaction.id.clone(), transaction.clone());
        }
        if let Some(context) = batch_context.as_ref() {
            let mut batches = self
                .wallet_balance_batches_by_id
                .write()
                .expect("wallet repo lock");
            if let Some(batch) = batches.get_mut(&(
                context.admin_user_id.clone(),
                context.idempotency_key.clone(),
            )) {
                batch.user_outcomes.insert(
                    context.user_id.clone(),
                    AdminUserWalletBalanceBatchUserOutcome::Succeeded,
                );
            }
        }
        Ok(Some((wallet, transaction)))
    }

    async fn prepare_admin_user_wallet_balance_batch(
        &self,
        input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> Result<PrepareAdminUserWalletBalanceBatchOutcome, DataLayerError> {
        let key = (input.admin_user_id.clone(), input.idempotency_key.clone());
        let mut batches = self
            .wallet_balance_batches_by_id
            .write()
            .expect("wallet repo lock");
        if let Some(existing) = batches.get(&key) {
            if existing.request_fingerprint != input.request_fingerprint {
                return Ok(PrepareAdminUserWalletBalanceBatchOutcome::Conflict);
            }
            return Ok(PrepareAdminUserWalletBalanceBatchOutcome::Ready(
                existing.clone(),
            ));
        }
        let batch = StoredAdminUserWalletBalanceBatch {
            admin_user_id: input.admin_user_id,
            idempotency_key: input.idempotency_key,
            request_fingerprint: input.request_fingerprint,
            target_user_ids: input.target_user_ids,
            missing_user_ids: input.missing_user_ids,
            warnings: input.warnings,
            user_outcomes: BTreeMap::new(),
        };
        batches.insert(key, batch.clone());
        Ok(PrepareAdminUserWalletBalanceBatchOutcome::Ready(batch))
    }

    async fn get_admin_user_wallet_balance_batch(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        expected_fingerprint: &str,
    ) -> Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, DataLayerError> {
        let batches = self
            .wallet_balance_batches_by_id
            .read()
            .expect("wallet repo lock");
        Ok(batches
            .get(&(admin_user_id.to_string(), idempotency_key.to_string()))
            .map(|batch| {
                if batch.request_fingerprint != expected_fingerprint {
                    PrepareAdminUserWalletBalanceBatchOutcome::Conflict
                } else {
                    PrepareAdminUserWalletBalanceBatchOutcome::Ready(batch.clone())
                }
            }))
    }

    async fn adjust_admin_user_wallet_balance_batch_user(
        &self,
        input: AdjustWalletBalanceInBatchInput,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, DataLayerError> {
        let context = AdminUserWalletBalanceBatchContext {
            admin_user_id: input.admin_user_id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            user_id: input.user_id.clone(),
        };
        let mut adjustment = input.adjustment;
        adjustment.batch_context = Some(context);
        if self.adjust_wallet_balance(adjustment).await?.is_some() {
            return Ok(AdminUserWalletBalanceBatchUserOutcome::Succeeded);
        }
        self.record_admin_user_wallet_balance_batch_failure(
            &input.admin_user_id,
            &input.idempotency_key,
            &input.user_id,
            "用户钱包不可用",
        )
        .await
    }

    async fn record_admin_user_wallet_balance_batch_failure(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        user_id: &str,
        reason: &str,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, DataLayerError> {
        let key = (admin_user_id.to_string(), idempotency_key.to_string());
        let mut batches = self
            .wallet_balance_batches_by_id
            .write()
            .expect("wallet repo lock");
        let Some(batch) = batches.get_mut(&key) else {
            return Err(DataLayerError::InvalidInput(
                "admin wallet batch was not prepared".to_string(),
            ));
        };
        if !batch.target_user_ids.iter().any(|target| target == user_id) {
            return Err(DataLayerError::InvalidInput(
                "user is outside the prepared admin wallet batch".to_string(),
            ));
        }
        if let Some(outcome) = batch.user_outcomes.get(user_id) {
            return Ok(outcome.clone());
        }
        let outcome = AdminUserWalletBalanceBatchUserOutcome::Failed(reason.to_string());
        batch
            .user_outcomes
            .insert(user_id.to_string(), outcome.clone());
        Ok(outcome)
    }

    async fn create_manual_wallet_recharge(
        &self,
        mut input: CreateManualWalletRechargeInput,
    ) -> Result<Option<(StoredWalletSnapshot, StoredAdminPaymentOrder)>, DataLayerError> {
        input.payment_method = canonicalize_payment_method(&input.payment_method)
            .map_err(DataLayerError::InvalidInput)?;
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        let (wallet, user_id, before_recharge, before_gift) = {
            let wallets = self.wallets_by_id.read().expect("wallet repo lock");
            let Some(wallet) = wallets.get(&input.wallet_id) else {
                return Ok(None);
            };
            (
                wallet.clone(),
                wallet.user_id.clone(),
                wallet.balance,
                wallet.gift_balance,
            )
        };
        let (after_recharge, after_total_recharged) = validate_manual_wallet_recharge(
            input.amount_usd,
            before_recharge,
            before_gift,
            wallet.total_recharged,
        )
        .map_err(DataLayerError::InvalidInput)?;
        let now = Utc::now();
        let order = StoredAdminPaymentOrder {
            id: uuid::Uuid::new_v4().to_string(),
            order_no: input.order_no.clone(),
            wallet_id: input.wallet_id.clone(),
            user_id,
            amount_usd: input.amount_usd,
            pay_amount: None,
            pay_currency: None,
            exchange_rate: None,
            refunded_amount_usd: 0.0,
            refundable_amount_usd: input.amount_usd,
            payment_method: input.payment_method.clone(),
            payment_provider: None,
            order_kind: "wallet_recharge".to_string(),
            gateway_order_id: None,
            gateway_response: Some(serde_json::json!({
                "source": "manual",
                "operator_id": input.operator_id.clone(),
                "description": input.description.clone(),
            })),
            status: "credited".to_string(),
            created_at: now,
            paid_at: Some(now),
            credited_at: Some(now),
            expires_at: None,
        };
        // Register the order before mutating the wallet so a duplicate order
        // number cannot leave a credited wallet without its order row.
        self.insert_payment_order_unique(order.clone())?;
        let updated_wallet = {
            let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
            let wallet = wallets
                .get_mut(&input.wallet_id)
                .expect("wallet should remain present under the lifecycle lock");
            wallet.balance = after_recharge;
            wallet.total_recharged = after_total_recharged;
            wallet.updated_at = now;
            wallet.clone()
        };
        let reason_code = if matches!(
            input.payment_method.as_str(),
            "card_code" | "gift_code" | "card_recharge"
        ) {
            "topup_card_code"
        } else {
            "topup_admin_manual"
        };
        let transaction = StoredAdminWalletTransaction {
            id: uuid::Uuid::new_v4().to_string(),
            wallet_id: wallet.id.clone(),
            category: "recharge".to_string(),
            reason_code: reason_code.to_string(),
            amount: input.amount_usd,
            balance_before: before_recharge + before_gift,
            balance_after: after_recharge + before_gift,
            recharge_balance_before: before_recharge,
            recharge_balance_after: after_recharge,
            gift_balance_before: before_gift,
            gift_balance_after: before_gift,
            link_type: Some("payment_order".to_string()),
            link_id: Some(order.id.clone()),
            operator_id: input.operator_id.clone(),
            operator_name: None,
            operator_email: None,
            description: Some(
                input
                    .description
                    .as_deref()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or("管理员手动充值")
                    .to_string(),
            ),
            created_at: Some(now),
        };
        self.wallet_transactions_by_id
            .write()
            .expect("wallet repo lock")
            .insert(transaction.id.clone(), transaction);
        Ok(Some((updated_wallet, order)))
    }

    async fn process_admin_wallet_refund(
        &self,
        input: ProcessAdminWalletRefundInput,
    ) -> Result<
        WalletMutationOutcome<(
            StoredWalletSnapshot,
            StoredAdminWalletRefund,
            StoredAdminWalletTransaction,
        )>,
        DataLayerError,
    > {
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        let now = Utc::now();
        let (wallet, refund, transaction) = {
            let mut refunds = self.refunds_by_id.write().expect("wallet repo lock");
            let Some(current) = refunds.get_mut(&input.refund_id) else {
                return Ok(WalletMutationOutcome::NotFound);
            };
            if current.wallet_id != input.wallet_id {
                return Ok(WalletMutationOutcome::NotFound);
            }
            if !current.amount_usd.is_finite() || current.amount_usd <= 0.0 {
                return Ok(WalletMutationOutcome::Invalid(
                    "refund amount must be finite and greater than zero".to_string(),
                ));
            }
            if !matches!(current.status.as_str(), "approved" | "pending_approval") {
                return Ok(WalletMutationOutcome::Invalid(
                    "refund status is not approvable".to_string(),
                ));
            }
            let amount_usd = current.amount_usd;
            let payment_order_id = current.payment_order_id.clone();

            let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
            let Some(wallet) = wallets.get_mut(&input.wallet_id) else {
                return Ok(WalletMutationOutcome::Invalid(
                    "wallet not found".to_string(),
                ));
            };
            let before_recharge = wallet.balance;
            let before_gift = wallet.gift_balance;
            let before_total_refunded = wallet.total_refunded;
            let before_total = before_recharge + before_gift;
            let after_recharge = before_recharge - amount_usd;
            let after_total = after_recharge + before_gift;
            let after_total_refunded = before_total_refunded + amount_usd;
            if !before_recharge.is_finite()
                || before_recharge < 0.0
                || !before_gift.is_finite()
                || before_gift < 0.0
                || !before_total_refunded.is_finite()
                || before_total_refunded < 0.0
                || !before_total.is_finite()
                || !after_recharge.is_finite()
                || !after_total.is_finite()
                || !after_total_refunded.is_finite()
            {
                return Ok(WalletMutationOutcome::Invalid(
                    "wallet balance is invalid".to_string(),
                ));
            }
            if after_recharge < 0.0 {
                return Ok(WalletMutationOutcome::Invalid(
                    "refund amount exceeds refundable recharge balance".to_string(),
                ));
            }

            if let Some(payment_order_id) = payment_order_id.as_deref() {
                let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
                let Some(order) = orders.get_mut(payment_order_id) else {
                    return Ok(WalletMutationOutcome::Invalid(
                        "payment order not found".to_string(),
                    ));
                };
                if order.wallet_id != input.wallet_id || order.status != "credited" {
                    return Ok(WalletMutationOutcome::Invalid(
                        "payment order is not refundable for this wallet".to_string(),
                    ));
                }
                let order_amount = order.amount_usd;
                let refunded_before = order.refunded_amount_usd;
                let refundable_before = order.refundable_amount_usd;
                let refunded_after = refunded_before + amount_usd;
                let refundable_after = refundable_before - amount_usd;
                if !payment_order_refund_amounts_are_consistent(
                    order_amount,
                    refunded_before,
                    refundable_before,
                ) || amount_usd > refundable_before
                    || !refunded_after.is_finite()
                    || refunded_after < 0.0
                    || refunded_after > order_amount
                    || !refundable_after.is_finite()
                    || refundable_after < 0.0
                    || refundable_after > order_amount
                {
                    return Ok(WalletMutationOutcome::Invalid(
                        "payment order refund amounts are invalid".to_string(),
                    ));
                }
                order.refunded_amount_usd = refunded_after;
                order.refundable_amount_usd = refundable_after;
            }

            wallet.balance = after_recharge;
            wallet.total_refunded = after_total_refunded;
            wallet.updated_at = now;
            let wallet = wallet.clone();

            let refund = refunds
                .get_mut(&input.refund_id)
                .expect("refund should remain present under the lifecycle lock");
            refund.status = "processing".to_string();
            refund.approved_by = input.operator_id.clone();
            refund.processed_by = input.operator_id.clone();
            refund.processed_at = Some(now);
            refund.updated_at = now;
            let refund = refund.clone();

            let transaction = StoredAdminWalletTransaction {
                id: uuid::Uuid::new_v4().to_string(),
                wallet_id: wallet.id.clone(),
                category: "refund".to_string(),
                reason_code: "refund_out".to_string(),
                amount: -amount_usd,
                balance_before: before_total,
                balance_after: after_total,
                recharge_balance_before: before_recharge,
                recharge_balance_after: after_recharge,
                gift_balance_before: before_gift,
                gift_balance_after: before_gift,
                link_type: Some("refund_request".to_string()),
                link_id: Some(input.refund_id.clone()),
                operator_id: input.operator_id.clone(),
                operator_name: None,
                operator_email: None,
                description: Some("退款占款".to_string()),
                created_at: Some(now),
            };
            (wallet, refund, transaction)
        };
        self.wallet_transactions_by_id
            .write()
            .expect("wallet repo lock")
            .insert(transaction.id.clone(), transaction.clone());
        Ok(WalletMutationOutcome::Applied((
            wallet, refund, transaction,
        )))
    }

    async fn update_admin_wallet_refund_gateway(
        &self,
        input: UpdateAdminWalletRefundGatewayInput,
    ) -> Result<WalletMutationOutcome<StoredAdminWalletRefund>, DataLayerError> {
        if input.gateway_refund_id.trim().is_empty() || input.gateway_refund_id.len() > 128 {
            return Ok(WalletMutationOutcome::Invalid(
                "gateway refund identifier is invalid".to_string(),
            ));
        }
        if input
            .payout_proof
            .as_ref()
            .is_some_and(|proof| !proof.is_object())
        {
            return Ok(WalletMutationOutcome::Invalid(
                "gateway refund proof must be an object".to_string(),
            ));
        }
        let mut refunds = self.refunds_by_id.write().expect("wallet repo lock");
        let Some(refund) = refunds.get_mut(&input.refund_id) else {
            return Ok(WalletMutationOutcome::NotFound);
        };
        if refund.wallet_id != input.wallet_id {
            return Ok(WalletMutationOutcome::NotFound);
        }
        if !refund.amount_usd.is_finite() || refund.amount_usd <= 0.0 {
            return Ok(WalletMutationOutcome::Invalid(
                "refund amount must be finite and greater than zero".to_string(),
            ));
        }
        if let Some(existing_id) = refund.gateway_refund_id.as_deref() {
            if existing_id != input.gateway_refund_id {
                return Ok(WalletMutationOutcome::Invalid(
                    "gateway refund identifier conflicts with existing evidence".to_string(),
                ));
            }
        }
        if refund.status == "succeeded" {
            return Ok(WalletMutationOutcome::Applied(refund.clone()));
        }
        if refund.status != "processing" {
            return Ok(WalletMutationOutcome::Invalid(
                "refund status must be processing before gateway update".to_string(),
            ));
        }
        if refund.gateway_refund_id.is_none() {
            refund.gateway_refund_id = Some(input.gateway_refund_id);
        }
        // Preserve a processing proof for ordinary replays, but allow an
        // explicit successful gateway proof to upgrade it.
        if refund.payout_proof.is_none()
            || input
                .payout_proof
                .as_ref()
                .is_some_and(wallet_refund_proof_is_success)
        {
            refund.payout_proof = input.payout_proof;
        }
        refund.updated_at = Utc::now();
        Ok(WalletMutationOutcome::Applied(refund.clone()))
    }

    async fn complete_admin_wallet_refund(
        &self,
        input: CompleteAdminWalletRefundInput,
    ) -> Result<WalletMutationOutcome<StoredAdminWalletRefund>, DataLayerError> {
        let mut refunds = self.refunds_by_id.write().expect("wallet repo lock");
        let Some(refund) = refunds.get_mut(&input.refund_id) else {
            return Ok(WalletMutationOutcome::NotFound);
        };
        if refund.wallet_id != input.wallet_id {
            return Ok(WalletMutationOutcome::NotFound);
        }
        if !refund.amount_usd.is_finite() || refund.amount_usd <= 0.0 {
            return Ok(WalletMutationOutcome::Invalid(
                "refund amount must be finite and greater than zero".to_string(),
            ));
        }
        if let (Some(existing_id), Some(incoming_id)) = (
            refund.gateway_refund_id.as_deref(),
            input.gateway_refund_id.as_deref(),
        ) {
            if existing_id != incoming_id {
                return Ok(WalletMutationOutcome::Invalid(
                    "gateway refund identifier conflicts with existing evidence".to_string(),
                ));
            }
        }
        if refund.status == "succeeded" {
            return Ok(WalletMutationOutcome::Applied(refund.clone()));
        }
        if refund.status != "processing" {
            return Ok(WalletMutationOutcome::Invalid(
                "refund status must be processing before completion".to_string(),
            ));
        }
        // A processing proof is durable provider evidence. Preserve it for
        // ordinary retries but let an explicit terminal success proof replace it.
        let payout_proof = input
            .payout_proof
            .as_ref()
            .filter(|proof| refund.payout_proof.is_none() || wallet_refund_proof_is_success(proof))
            .cloned()
            .or_else(|| refund.payout_proof.clone());
        refund.status = "succeeded".to_string();
        if input.gateway_refund_id.is_some() {
            refund.gateway_refund_id = input.gateway_refund_id;
        }
        if input.payout_reference.is_some() {
            refund.payout_reference = input.payout_reference;
        }
        refund.payout_proof = payout_proof;
        refund.completed_at = Some(Utc::now());
        refund.updated_at = Utc::now();
        Ok(WalletMutationOutcome::Applied(refund.clone()))
    }

    async fn fail_admin_wallet_refund(
        &self,
        input: FailAdminWalletRefundInput,
    ) -> Result<
        WalletMutationOutcome<(
            StoredWalletSnapshot,
            StoredAdminWalletRefund,
            Option<StoredAdminWalletTransaction>,
        )>,
        DataLayerError,
    > {
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        let now = Utc::now();
        let (wallet, refund, transaction) = {
            let mut refunds = self.refunds_by_id.write().expect("wallet repo lock");
            let Some(current) = refunds.get_mut(&input.refund_id) else {
                return Ok(WalletMutationOutcome::NotFound);
            };
            if current.wallet_id != input.wallet_id {
                return Ok(WalletMutationOutcome::NotFound);
            }
            if !current.amount_usd.is_finite() || current.amount_usd <= 0.0 {
                return Ok(WalletMutationOutcome::Invalid(
                    "refund amount must be finite and greater than zero".to_string(),
                ));
            }

            // A refund that never reserved wallet funds (already failed before
            // processing) can be marked failed without a ledger entry.
            if matches!(current.status.as_str(), "pending_approval" | "approved") {
                current.status = "failed".to_string();
                current.failure_reason = Some(input.reason.clone());
                current.updated_at = now;
                let refund = current.clone();
                drop(refunds);
                let wallets = self.wallets_by_id.read().expect("wallet repo lock");
                let Some(wallet) = wallets.get(&input.wallet_id) else {
                    return Ok(WalletMutationOutcome::Invalid(
                        "wallet not found".to_string(),
                    ));
                };
                return Ok(WalletMutationOutcome::Applied((
                    wallet.clone(),
                    refund,
                    None,
                )));
            }

            // Only an explicitly offline payout with no gateway settlement
            // evidence can be released back to the wallet. The data contract
            // owns the admin-visible wording of both rejection messages.
            if let Err(message) = wallet_refund_release_guard(
                &current.status,
                current.gateway_refund_id.as_deref(),
                current.payout_proof.as_ref(),
                &current.refund_mode,
            ) {
                return Ok(WalletMutationOutcome::Invalid(message));
            }

            let amount_usd = current.amount_usd;
            let payment_order_id = current.payment_order_id.clone();
            let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
            let Some(wallet) = wallets.get_mut(&input.wallet_id) else {
                return Ok(WalletMutationOutcome::Invalid(
                    "wallet not found".to_string(),
                ));
            };
            let before_recharge = wallet.balance;
            let before_gift = wallet.gift_balance;
            let before_total_refunded = wallet.total_refunded;
            let before_total = before_recharge + before_gift;
            let after_recharge = before_recharge + amount_usd;
            let after_total = after_recharge + before_gift;
            let after_total_refunded = before_total_refunded - amount_usd;
            if !before_recharge.is_finite()
                || before_recharge < 0.0
                || !before_gift.is_finite()
                || before_gift < 0.0
                || !before_total_refunded.is_finite()
                || before_total_refunded < 0.0
                || before_total_refunded < amount_usd
                || !before_total.is_finite()
                || !after_recharge.is_finite()
                || !after_total.is_finite()
                || !after_total_refunded.is_finite()
                || after_total_refunded < 0.0
            {
                return Ok(WalletMutationOutcome::Invalid(
                    "wallet balance is invalid for refund recovery".to_string(),
                ));
            }

            if let Some(payment_order_id) = payment_order_id.as_deref() {
                let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
                let Some(order) = orders.get_mut(payment_order_id) else {
                    return Ok(WalletMutationOutcome::Invalid(
                        "payment order not found".to_string(),
                    ));
                };
                if order.wallet_id != input.wallet_id || order.status != "credited" {
                    return Ok(WalletMutationOutcome::Invalid(
                        "payment order is not refundable for this wallet".to_string(),
                    ));
                }
                let order_amount = order.amount_usd;
                let refunded_before = order.refunded_amount_usd;
                let refundable_before = order.refundable_amount_usd;
                let refunded_after = refunded_before - amount_usd;
                let refundable_after = refundable_before + amount_usd;
                if !payment_order_refund_amounts_are_consistent(
                    order_amount,
                    refunded_before,
                    refundable_before,
                ) || refunded_before < amount_usd
                    || !refunded_after.is_finite()
                    || refunded_after < 0.0
                    || !refundable_after.is_finite()
                    || refundable_after < 0.0
                    || refundable_after > order_amount
                {
                    return Ok(WalletMutationOutcome::Invalid(
                        "payment order refund amounts are invalid".to_string(),
                    ));
                }
                order.refunded_amount_usd = refunded_after;
                order.refundable_amount_usd = refundable_after;
            }

            wallet.balance = after_recharge;
            wallet.total_refunded = after_total_refunded;
            wallet.updated_at = now;
            let wallet = wallet.clone();

            let refund = refunds
                .get_mut(&input.refund_id)
                .expect("refund should remain present under the lifecycle lock");
            refund.status = "failed".to_string();
            refund.failure_reason = Some(input.reason.clone());
            refund.updated_at = now;
            let refund = refund.clone();

            let transaction = StoredAdminWalletTransaction {
                id: uuid::Uuid::new_v4().to_string(),
                wallet_id: wallet.id.clone(),
                category: "refund".to_string(),
                reason_code: "refund_revert".to_string(),
                amount: amount_usd,
                balance_before: before_total,
                balance_after: after_total,
                recharge_balance_before: before_recharge,
                recharge_balance_after: after_recharge,
                gift_balance_before: before_gift,
                gift_balance_after: before_gift,
                link_type: Some("refund_request".to_string()),
                link_id: Some(input.refund_id.clone()),
                operator_id: input.operator_id.clone(),
                operator_name: None,
                operator_email: None,
                description: Some("退款失败回补".to_string()),
                created_at: Some(now),
            };
            (wallet, refund, Some(transaction))
        };
        if let Some(transaction) = transaction.clone() {
            self.wallet_transactions_by_id
                .write()
                .expect("wallet repo lock")
                .insert(transaction.id.clone(), transaction);
        }
        Ok(WalletMutationOutcome::Applied((
            wallet, refund, transaction,
        )))
    }

    async fn expire_admin_payment_order(
        &self,
        order_id: &str,
    ) -> Result<WalletMutationOutcome<(StoredAdminPaymentOrder, bool)>, DataLayerError> {
        let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
        let Some(order) = orders.get_mut(order_id) else {
            return Ok(WalletMutationOutcome::NotFound);
        };
        if order.status == "credited" {
            return Ok(WalletMutationOutcome::Invalid(
                "credited order cannot be expired".to_string(),
            ));
        }
        if order.status == "expired" {
            return Ok(WalletMutationOutcome::Applied((order.clone(), false)));
        }
        if order.status != "pending" {
            return Ok(WalletMutationOutcome::Invalid(format!(
                "only pending order can be expired: {}",
                order.status
            )));
        }
        let gateway_response = order.gateway_response.take();
        let mut gateway_response = match gateway_response {
            Some(serde_json::Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        gateway_response.insert(
            "expire_reason".to_string(),
            serde_json::Value::String("admin_mark_expired".to_string()),
        );
        gateway_response.insert(
            "expired_at".to_string(),
            serde_json::Value::String(rfc3339_utc(Utc::now())),
        );
        order.status = "expired".to_string();
        order.gateway_response = Some(serde_json::Value::Object(gateway_response));
        Ok(WalletMutationOutcome::Applied((order.clone(), true)))
    }

    async fn fail_admin_payment_order(
        &self,
        order_id: &str,
    ) -> Result<WalletMutationOutcome<StoredAdminPaymentOrder>, DataLayerError> {
        let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
        let Some(order) = orders.get_mut(order_id) else {
            return Ok(WalletMutationOutcome::NotFound);
        };
        if order.status == "credited" {
            return Ok(WalletMutationOutcome::Invalid(
                "credited order cannot be failed".to_string(),
            ));
        }
        let gateway_response = order.gateway_response.take();
        let mut gateway_response = match gateway_response {
            Some(serde_json::Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        gateway_response.insert(
            "failure_reason".to_string(),
            serde_json::Value::String("admin_mark_failed".to_string()),
        );
        gateway_response.insert(
            "failed_at".to_string(),
            serde_json::Value::String(rfc3339_utc(Utc::now())),
        );
        order.status = "failed".to_string();
        order.gateway_response = Some(serde_json::Value::Object(gateway_response));
        Ok(WalletMutationOutcome::Applied(order.clone()))
    }

    async fn credit_admin_payment_order(
        &self,
        input: CreditAdminPaymentOrderInput,
    ) -> Result<WalletMutationOutcome<(StoredAdminPaymentOrder, bool)>, DataLayerError> {
        let order = {
            let orders = self.payment_orders_by_id.read().expect("wallet repo lock");
            let Some(order) = orders.get(&input.order_id) else {
                return Ok(WalletMutationOutcome::NotFound);
            };
            order.clone()
        };
        if order.status == "credited" {
            return Ok(WalletMutationOutcome::Applied((order, false)));
        }
        if matches!(
            order.status.as_str(),
            "failed" | "expired" | "refunded"
        ) {
            return Ok(WalletMutationOutcome::Invalid(format!(
                "payment order is not creditable: {}",
                order.status
            )));
        }
        if order.expires_at.is_some_and(|value| value <= Utc::now()) {
            return Ok(WalletMutationOutcome::Invalid(
                "payment order expired".to_string(),
            ));
        }
        if order.order_kind == "plan_purchase" {
            // Crediting a plan purchase also writes plan entitlements, which
            // live outside the in-memory wallet repository. Fail explicitly
            // rather than fabricate a successful entitlement write.
            return Ok(WalletMutationOutcome::Invalid(
                "plan purchase credit requires the PostgreSQL backend".to_string(),
            ));
        }
        if validate_payment_order_credit_amounts(
            &order.order_kind,
            &order.payment_method,
            order.payment_provider.as_deref(),
            None,
            order.amount_usd,
            order.pay_amount,
        )
        .is_err()
        {
            return Ok(WalletMutationOutcome::Invalid(
                "payment order amount is invalid".to_string(),
            ));
        }

        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        let now = Utc::now();
        {
            let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
            let Some(wallet) = wallets.get_mut(&order.wallet_id) else {
                return Ok(WalletMutationOutcome::Invalid(
                    "wallet not found".to_string(),
                ));
            };
            if wallet.status != "active" {
                return Ok(WalletMutationOutcome::Invalid(
                    "wallet is not active".to_string(),
                ));
            }
            let before_recharge = wallet.balance;
            let before_gift = wallet.gift_balance;
            let total_recharged = wallet.total_recharged;
            if !before_recharge.is_finite()
                || !before_gift.is_finite()
                || before_gift < 0.0
                || !total_recharged.is_finite()
                || total_recharged < 0.0
                || !(total_recharged + order.amount_usd).is_finite()
                || !(before_recharge + before_gift + order.amount_usd).is_finite()
            {
                return Ok(WalletMutationOutcome::Invalid(
                    "wallet balance is invalid".to_string(),
                ));
            }
            let before_total = before_recharge + before_gift;
            let after_recharge = before_recharge + order.amount_usd;
            wallet.balance = after_recharge;
            wallet.total_recharged = total_recharged + order.amount_usd;
            wallet.updated_at = now;
            let wallet = wallet.clone();
            let transaction = StoredAdminWalletTransaction {
                id: uuid::Uuid::new_v4().to_string(),
                wallet_id: wallet.id.clone(),
                category: "recharge".to_string(),
                reason_code: "topup_gateway".to_string(),
                amount: order.amount_usd,
                balance_before: before_total,
                balance_after: after_recharge + before_gift,
                recharge_balance_before: before_recharge,
                recharge_balance_after: after_recharge,
                gift_balance_before: before_gift,
                gift_balance_after: before_gift,
                link_type: Some("payment_order".to_string()),
                link_id: Some(input.order_id.clone()),
                operator_id: None,
                operator_name: None,
                operator_email: None,
                description: Some(format!("充值到账({})", order.payment_method)),
                created_at: Some(now),
            };
            self.wallet_transactions_by_id
                .write()
                .expect("wallet repo lock")
                .insert(transaction.id.clone(), transaction);
        }

        let mut gateway_response = match order.gateway_response.clone() {
            Some(serde_json::Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        if let Some(serde_json::Value::Object(map)) = input.gateway_response_patch {
            gateway_response.extend(map);
        }
        gateway_response.insert(
            "manual_credit".to_string(),
            serde_json::Value::Bool(true),
        );
        gateway_response.insert(
            "credited_by".to_string(),
            input
                .operator_id
                .clone()
                .map(serde_json::Value::String)
                .unwrap_or(serde_json::Value::Null),
        );
        let mut orders = self.payment_orders_by_id.write().expect("wallet repo lock");
        let order = orders
            .get_mut(&input.order_id)
            .expect("order should remain present under the lifecycle lock");
        if input.gateway_order_id.is_some() {
            order.gateway_order_id = input.gateway_order_id;
        }
        if input.pay_amount.is_some() {
            order.pay_amount = input.pay_amount;
        }
        if input.pay_currency.is_some() {
            order.pay_currency = input.pay_currency;
        }
        if input.exchange_rate.is_some() {
            order.exchange_rate = input.exchange_rate;
        }
        order.gateway_response = Some(serde_json::Value::Object(gateway_response));
        order.status = "credited".to_string();
        order.paid_at = order.paid_at.or(Some(now));
        order.credited_at = Some(now);
        order.refundable_amount_usd = order.amount_usd;
        Ok(WalletMutationOutcome::Applied((order.clone(), true)))
    }

    async fn create_admin_redeem_code_batch(
        &self,
        input: CreateAdminRedeemCodeBatchInput,
    ) -> Result<CreateAdminRedeemCodeBatchResult, DataLayerError> {
        validate_admin_redeem_code_batch_input(&input).map_err(DataLayerError::InvalidInput)?;
        let now = Utc::now();
        let batch_id = format!("redeem-batch-{}", uuid::Uuid::new_v4());
        let mut plaintext_codes = Vec::with_capacity(input.total_count);
        let mut codes_by_id = self.redeem_codes_by_id.write().expect("wallet repo lock");
        let mut code_hash_to_id = self
            .redeem_code_hash_to_id
            .write()
            .expect("wallet repo lock");

        for _ in 0..input.total_count {
            loop {
                let code = generate_redeem_code();
                let normalized =
                    normalize_redeem_code(&code).expect("generated code should normalize");
                let code_hash = hash_redeem_code(&normalized);
                if code_hash_to_id.contains_key(&code_hash) {
                    continue;
                }
                let code_id = format!("redeem-code-{}", uuid::Uuid::new_v4());
                let prefix = normalized.chars().take(4).collect::<String>();
                let suffix = normalized
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<String>();
                let masked_code = mask_redeem_code(&prefix, &suffix);
                codes_by_id.insert(
                    code_id.clone(),
                    StoredAdminRedeemCode {
                        id: code_id.clone(),
                        batch_id: batch_id.clone(),
                        batch_name: Some(input.name.clone()),
                        code_prefix: prefix.clone(),
                        code_suffix: suffix.clone(),
                        masked_code: masked_code.clone(),
                        status: "active".to_string(),
                        redeemed_by_user_id: None,
                        redeemed_by_user_name: None,
                        redeemed_wallet_id: None,
                        redeemed_payment_order_id: None,
                        redeemed_order_no: None,
                        redeemed_at: None,
                        disabled_by: None,
                        expires_at: input.expires_at,
                        created_at: now,
                        updated_at: now,
                    },
                );
                code_hash_to_id.insert(code_hash, code_id.clone());
                plaintext_codes.push(CreatedAdminRedeemCodePlaintext {
                    code_id,
                    code,
                    masked_code,
                });
                break;
            }
        }

        let batch = StoredAdminRedeemCodeBatch {
            id: batch_id.clone(),
            name: input.name,
            amount_usd: input.amount_usd,
            currency: input.currency,
            balance_bucket: input.balance_bucket,
            total_count: input.total_count as u64,
            redeemed_count: 0,
            active_count: input.total_count as u64,
            status: "active".to_string(),
            description: input.description,
            created_by: input.created_by,
            expires_at: input.expires_at,
            created_at: now,
            updated_at: now,
        };
        self.redeem_batches_by_id
            .write()
            .expect("wallet repo lock")
            .insert(batch_id, batch.clone());
        Ok(CreateAdminRedeemCodeBatchResult {
            batch,
            codes: plaintext_codes,
        })
    }

    async fn disable_admin_redeem_code_batch(
        &self,
        input: DisableAdminRedeemCodeBatchInput,
    ) -> Result<WalletMutationOutcome<StoredAdminRedeemCodeBatch>, DataLayerError> {
        let now = Utc::now();
        let updated = {
            let mut batches = self.redeem_batches_by_id.write().expect("wallet repo lock");
            let Some(batch) = batches.get_mut(&input.batch_id) else {
                return Ok(WalletMutationOutcome::NotFound);
            };
            batch.status = "disabled".to_string();
            batch.updated_at = now;
            batch.clone()
        };

        let mut codes = self.redeem_codes_by_id.write().expect("wallet repo lock");
        for code in codes
            .values_mut()
            .filter(|code| code.batch_id == input.batch_id)
        {
            if code.status == "active" {
                code.status = "disabled".to_string();
                code.disabled_by = input.operator_id.clone();
                code.updated_at = now;
            }
        }
        if let Some(batch) = self
            .redeem_batches_by_id
            .write()
            .expect("wallet repo lock")
            .get_mut(&input.batch_id)
        {
            batch.active_count = 0;
        }

        Ok(WalletMutationOutcome::Applied(updated))
    }

    async fn delete_admin_redeem_code_batch(
        &self,
        input: DeleteAdminRedeemCodeBatchInput,
    ) -> Result<WalletMutationOutcome<StoredAdminRedeemCodeBatch>, DataLayerError> {
        let batch = {
            let batches = self.redeem_batches_by_id.read().expect("wallet repo lock");
            let Some(batch) = batches.get(&input.batch_id) else {
                return Ok(WalletMutationOutcome::NotFound);
            };
            batch.clone()
        };
        let _ = input.operator_id;

        if batch.status != "disabled" {
            return Ok(WalletMutationOutcome::Invalid(
                "only disabled redeem code batch can be deleted".to_string(),
            ));
        }

        let codes = self.redeem_codes_by_id.read().expect("wallet repo lock");
        if codes
            .values()
            .any(|code| code.batch_id == input.batch_id && code.status == "redeemed")
        {
            return Ok(WalletMutationOutcome::Invalid(
                "redeemed batch cannot be deleted".to_string(),
            ));
        }
        let code_ids = codes
            .values()
            .filter(|code| code.batch_id == input.batch_id)
            .map(|code| code.id.clone())
            .collect::<Vec<_>>();
        drop(codes);

        self.redeem_batches_by_id
            .write()
            .expect("wallet repo lock")
            .remove(&input.batch_id);
        self.redeem_codes_by_id
            .write()
            .expect("wallet repo lock")
            .retain(|code_id, _| !code_ids.contains(code_id));
        self.redeem_code_hash_to_id
            .write()
            .expect("wallet repo lock")
            .retain(|_, code_id| !code_ids.contains(code_id));

        Ok(WalletMutationOutcome::Applied(batch))
    }

    async fn disable_admin_redeem_code(
        &self,
        input: DisableAdminRedeemCodeInput,
    ) -> Result<WalletMutationOutcome<StoredAdminRedeemCode>, DataLayerError> {
        let now = Utc::now();
        let updated = {
            let mut codes = self.redeem_codes_by_id.write().expect("wallet repo lock");
            let Some(code) = codes.get_mut(&input.code_id) else {
                return Ok(WalletMutationOutcome::NotFound);
            };
            if code.status == "redeemed" {
                return Ok(WalletMutationOutcome::Invalid(
                    "redeemed code cannot be disabled".to_string(),
                ));
            }
            code.status = "disabled".to_string();
            code.disabled_by = input.operator_id;
            code.updated_at = now;
            code.clone()
        };

        if let Some(batch) = self
            .redeem_batches_by_id
            .write()
            .expect("wallet repo lock")
            .get_mut(&updated.batch_id)
        {
            batch.active_count = self
                .redeem_codes_by_id
                .read()
                .expect("wallet repo lock")
                .values()
                .filter(|code| code.batch_id == updated.batch_id && code.status == "active")
                .count() as u64;
            batch.updated_at = now;
        }

        Ok(WalletMutationOutcome::Applied(updated))
    }

    async fn redeem_wallet_code(
        &self,
        input: RedeemWalletCodeInput,
    ) -> Result<RedeemWalletCodeOutcome, DataLayerError> {
        let _lifecycle_guard = self
            .wallet_lifecycle_lock
            .lock()
            .expect("wallet lifecycle lock");
        let Some(normalized) = normalize_redeem_code(&input.code) else {
            return Ok(RedeemWalletCodeOutcome::InvalidCode);
        };
        let code_hash = hash_redeem_code(&normalized);
        let Some(code_id) = self
            .redeem_code_hash_to_id
            .read()
            .expect("wallet repo lock")
            .get(&code_hash)
            .cloned()
        else {
            return Ok(RedeemWalletCodeOutcome::CodeNotFound);
        };

        let now = Utc::now();
        let (batch_id, batch_name, balance_bucket, amount_usd) = {
            let batches = self.redeem_batches_by_id.read().expect("wallet repo lock");
            let codes = self.redeem_codes_by_id.read().expect("wallet repo lock");
            let Some(code) = codes.get(&code_id) else {
                return Ok(RedeemWalletCodeOutcome::CodeNotFound);
            };
            match code.status.as_str() {
                "disabled" => return Ok(RedeemWalletCodeOutcome::CodeDisabled),
                "redeemed" => return Ok(RedeemWalletCodeOutcome::CodeRedeemed),
                _ => {}
            }
            if code.expires_at.is_some_and(|value| value <= now) {
                return Ok(RedeemWalletCodeOutcome::CodeExpired);
            }
            let Some(batch) = batches.get(&code.batch_id) else {
                return Ok(RedeemWalletCodeOutcome::CodeNotFound);
            };
            if batch.status != "active" {
                return Ok(RedeemWalletCodeOutcome::BatchDisabled);
            }
            if batch.expires_at.is_some_and(|value| value <= now) {
                return Ok(RedeemWalletCodeOutcome::CodeExpired);
            }
            (
                code.batch_id.clone(),
                batch.name.clone(),
                batch.balance_bucket.clone(),
                batch.amount_usd,
            )
        };
        let (wallet, balance_before, gift_before) = {
            let wallets = self.wallets_by_id.read().expect("wallet repo lock");
            if let Some(wallet) = wallets
                .values()
                .find(|wallet| wallet.user_id.as_deref() == Some(input.user_id.as_str()))
            {
                if wallet.status != "active" {
                    return Ok(RedeemWalletCodeOutcome::WalletInactive);
                }
                let balance_before = wallet.balance;
                let gift_before = wallet.gift_balance;
                let (after_recharge, after_gift, after_total_recharged) =
                    validate_redeem_wallet_credit(
                        &balance_bucket,
                        amount_usd,
                        balance_before,
                        gift_before,
                        wallet.total_recharged,
                    )
                    .map_err(DataLayerError::UnexpectedValue)?;
                let mut wallet = wallet.clone();
                wallet.balance = after_recharge;
                wallet.gift_balance = after_gift;
                wallet.total_recharged = after_total_recharged;
                wallet.updated_at = now;
                (wallet, balance_before, gift_before)
            } else {
                let (after_recharge, after_gift, after_total_recharged) =
                    validate_redeem_wallet_credit(&balance_bucket, amount_usd, 0.0, 0.0, 0.0)
                        .map_err(DataLayerError::UnexpectedValue)?;
                let wallet = StoredWalletSnapshot::new(
                    format!("wallet-{}", uuid::Uuid::new_v4()),
                    Some(input.user_id.clone()),
                    None,
                    after_recharge,
                    after_gift,
                    "finite".to_string(),
                    "USD".to_string(),
                    "active".to_string(),
                    after_total_recharged,
                    0.0,
                    0.0,
                    0.0,
                    now,
                )?;
                (wallet, 0.0, 0.0)
            }
        };

        let order = StoredAdminPaymentOrder {
            id: format!("payment-order-{}", uuid::Uuid::new_v4()),
            order_no: input.order_no,
            wallet_id: wallet.id.clone(),
            user_id: Some(input.user_id.clone()),
            amount_usd,
            pay_amount: None,
            pay_currency: None,
            exchange_rate: None,
            refunded_amount_usd: 0.0,
            refundable_amount_usd: redeem_code_refundable_amount(&balance_bucket, amount_usd),
            payment_method: redeem_code_payment_method(&balance_bucket).to_string(),
            payment_provider: Some("redeem_code".to_string()),
            order_kind: "wallet_recharge".to_string(),
            gateway_order_id: Some(format!("card_{}", uuid::Uuid::new_v4().simple())),
            gateway_response: Some(serde_json::json!({
                "source": "redeem_code",
                "batch_id": batch_id,
                "batch_name": batch_name,
                "balance_bucket": balance_bucket,
            })),
            status: "credited".to_string(),
            created_at: now,
            paid_at: Some(now),
            credited_at: Some(now),
            expires_at: None,
        };
        // Reserve the globally unique payment identity before publishing any
        // wallet mutation. Every operation after this point is infallible map
        // replacement, so a duplicate order cannot leave credited funds.
        self.insert_payment_order_unique(order.clone())?;
        self.wallets_by_id
            .write()
            .expect("wallet repo lock")
            .insert(wallet.id.clone(), wallet.clone());

        let tx = StoredAdminWalletTransaction {
            id: format!("wallet-tx-{}", uuid::Uuid::new_v4()),
            wallet_id: wallet.id.clone(),
            category: "recharge".to_string(),
            reason_code: "topup_card_code".to_string(),
            amount: amount_usd,
            balance_before: balance_before + gift_before,
            balance_after: wallet.balance + wallet.gift_balance,
            recharge_balance_before: balance_before,
            recharge_balance_after: wallet.balance,
            gift_balance_before: gift_before,
            gift_balance_after: wallet.gift_balance,
            link_type: Some("payment_order".to_string()),
            link_id: Some(order.id.clone()),
            operator_id: None,
            operator_name: None,
            operator_email: None,
            description: Some("兑换码充值".to_string()),
            created_at: Some(now),
        };
        self.wallet_transactions_by_id
            .write()
            .expect("wallet repo lock")
            .insert(tx.id.clone(), tx);

        if let Some(code) = self
            .redeem_codes_by_id
            .write()
            .expect("wallet repo lock")
            .get_mut(&code_id)
        {
            code.status = "redeemed".to_string();
            code.redeemed_by_user_id = Some(input.user_id);
            code.redeemed_wallet_id = Some(wallet.id.clone());
            code.redeemed_payment_order_id = Some(order.id.clone());
            code.redeemed_order_no = Some(order.order_no.clone());
            code.redeemed_at = Some(now);
            code.updated_at = now;
        }
        if let Some(batch) = self
            .redeem_batches_by_id
            .write()
            .expect("wallet repo lock")
            .get_mut(&batch_id)
        {
            batch.redeemed_count = batch.redeemed_count.saturating_add(1);
            batch.active_count = batch.active_count.saturating_sub(1);
            batch.updated_at = now;
        }

        Ok(RedeemWalletCodeOutcome::Redeemed {
            wallet,
            order,
            amount_usd,
            batch_name,
        })
    }
}

#[cfg(test)]
mod tests;
