use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};

use async_trait::async_trait;
use chrono::Utc;

use aether_contracts::unix_time::instant_from_unix_secs;
use aether_data_contracts::repository::wallet::{
    canonicalize_payment_method, project_payment_order_response, redeem_code_payment_method,
    redeem_code_refundable_amount, validate_admin_redeem_code_batch_input,
    validate_manual_wallet_recharge, validate_payment_order_credit_amounts,
    validate_plan_purchase_order_input, validate_plan_wallet_credit_entitlements,
    validate_redeem_wallet_credit, AdjustWalletBalanceInBatchInput, AdjustWalletBalanceInput,
    AdminPaymentOrderListQuery, AdminRedeemCodeBatchListQuery, AdminRedeemCodeListQuery,
    AdminUserWalletBalanceBatchContext, AdminUserWalletBalanceBatchUserOutcome,
    AdminWalletLedgerQuery, AdminWalletListQuery, AdminWalletPaymentOrderRecord,
    AdminWalletTransactionRecord, CreateAdminRedeemCodeBatchInput,
    CreateAdminRedeemCodeBatchResult, CreateManualWalletRechargeInput,
    CreatePlanPurchaseOrderInput, CreatePlanPurchaseOrderOutcome, CreatedAdminRedeemCodePlaintext,
    CreditAdminPaymentOrderInput, DeleteAdminRedeemCodeBatchInput,
    DisableAdminRedeemCodeBatchInput, DisableAdminRedeemCodeInput, InitializeAuthWalletOutcome,
    PrepareAdminUserWalletBalanceBatchInput, PrepareAdminUserWalletBalanceBatchOutcome,
    RedeemWalletCodeInput, RedeemWalletCodeOutcome, StoredAdminPaymentOrder,
    StoredAdminPaymentOrderPage, StoredAdminRedeemCode, StoredAdminRedeemCodeBatch,
    StoredAdminRedeemCodeBatchPage, StoredAdminRedeemCodePage, StoredAdminUserWalletBalanceBatch,
    StoredAdminWalletLedgerPage, StoredAdminWalletListItem, StoredAdminWalletListPage,
    StoredAdminWalletTransaction, StoredAdminWalletTransactionPage, StoredWalletDailyUsageLedger,
    StoredWalletDailyUsageLedgerPage, StoredWalletSnapshot, WalletLookupKey, WalletMutationOutcome,
    WalletReadRepository, WalletWriteRepository,
};
use aether_data_contracts::DataLayerError;

#[derive(Debug, Default)]
pub struct InMemoryWalletRepository {
    wallets_by_id: RwLock<BTreeMap<String, StoredWalletSnapshot>>,
    payment_orders_by_id: RwLock<BTreeMap<String, StoredAdminPaymentOrder>>,
    wallet_transactions_by_id: RwLock<BTreeMap<String, StoredAdminWalletTransaction>>,
    redeem_batches_by_id: RwLock<BTreeMap<String, StoredAdminRedeemCodeBatch>>,
    redeem_codes_by_id: RwLock<BTreeMap<String, StoredAdminRedeemCode>>,
    redeem_code_hash_to_id: RwLock<BTreeMap<String, String>>,
    /// Idempotent admin wallet-balance batches keyed by
    /// `(admin_user_id, idempotency_key)`, mirroring the SQL table.
    wallet_balance_batches_by_id:
        RwLock<BTreeMap<(String, String), StoredAdminUserWalletBalanceBatch>>,
    // Wallet creation, order attachment, and compensation cleanup must be
    // serialized together.  Separate map locks cannot make the
    // "check references, then delete" sequence atomic.
    wallet_lifecycle_lock: Mutex<()>,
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

/// Testkit conversion: the `AdminWalletPaymentOrderRecord` view drops the
/// storage-only `order_kind`/`payment_provider` columns. Seeded orders default
/// to the order kind named by the stored response.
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
            wallet_transactions_by_id: RwLock::new(BTreeMap::new()),
            redeem_batches_by_id: RwLock::new(BTreeMap::new()),
            redeem_codes_by_id: RwLock::new(BTreeMap::new()),
            redeem_code_hash_to_id: RwLock::new(BTreeMap::new()),
            wallet_balance_batches_by_id: RwLock::new(BTreeMap::new()),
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
    async fn create_plan_purchase_order(
        &self,
        mut input: CreatePlanPurchaseOrderInput,
    ) -> Result<CreatePlanPurchaseOrderOutcome, DataLayerError> {
        input.payment_method = canonicalize_payment_method(&input.payment_method)
            .map_err(DataLayerError::InvalidInput)?;
        validate_plan_purchase_order_input(&input).map_err(DataLayerError::InvalidInput)?;
        let projected_gateway_response = project_payment_order_response(&input.gateway_response)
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
        if matches!(order.status.as_str(), "failed" | "expired" | "refunded") {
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
        gateway_response.insert("manual_credit".to_string(), serde_json::Value::Bool(true));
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
