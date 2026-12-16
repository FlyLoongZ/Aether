use aether_data_contracts::repository::wallet::{
    AdminPaymentOrderListQuery, StoredAdminPaymentOrder, StoredAdminWalletTransaction,
};

use crate::{AdminWalletMutationOutcome, AdminWalletPaymentOrderRecord, AppState, GatewayError};

impl AppState {
    pub(crate) async fn find_admin_wallet_transaction(
        &self,
        wallet_id: &str,
        transaction_id: &str,
    ) -> Result<Option<StoredAdminWalletTransaction>, GatewayError> {
        #[cfg(test)]
        if self.admin_wallet_transaction_store.is_some() {
            return Ok(self
                .list_admin_wallet_transactions(wallet_id, usize::MAX, 0)
                .await?
                .0
                .into_iter()
                .find(|tx| tx.id == transaction_id));
        }
        self.data
            .find_admin_wallet_transaction(wallet_id, transaction_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn list_admin_payment_orders(
        &self,
        status: Option<&str>,
        payment_method: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Option<(Vec<AdminWalletPaymentOrderRecord>, u64)>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.admin_wallet_payment_order_store.as_ref() {
            let now = chrono::Utc::now();
            let mut items = store
                .lock()
                .expect("admin wallet payment order store should lock")
                .values()
                .filter(|order| {
                    payment_method.is_none_or(|expected| order.payment_method == expected)
                        && status.is_none_or(|expected| {
                            let effective_status = if order.status == "pending"
                                && order.expires_at.is_some_and(|value| value <= now)
                            {
                                "expired"
                            } else {
                                order.status.as_str()
                            };
                            effective_status == expected
                        })
                })
                .cloned()
                .collect::<Vec<_>>();
            items.sort_by(|left, right| {
                right
                    .created_at
                    .cmp(&left.created_at)
                    .then_with(|| right.id.cmp(&left.id))
            });
            let total = items.len() as u64;
            let items = items
                .into_iter()
                .skip(offset)
                .take(limit)
                .collect::<Vec<_>>();
            return Ok(Some((items, total)));
        }

        let page = self
            .data
            .list_admin_payment_orders(&AdminPaymentOrderListQuery {
                status: status.map(ToOwned::to_owned),
                payment_method: payment_method.map(ToOwned::to_owned),
                limit,
                offset,
            })
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        Ok(Some((
            page.items
                .into_iter()
                .map(stored_admin_payment_order_to_gateway)
                .collect(),
            page.total,
        )))
    }
    pub(crate) async fn list_admin_wallet_transactions(
        &self,
        wallet_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<StoredAdminWalletTransaction>, u64), GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.admin_wallet_transaction_store.as_ref() {
            let mut items = store
                .lock()
                .expect("admin wallet transaction store should lock")
                .values()
                .filter(|transaction| transaction.wallet_id == wallet_id)
                .cloned()
                .collect::<Vec<_>>();
            items.sort_by(|left, right| {
                right
                    .created_at
                    .cmp(&left.created_at)
                    .then_with(|| right.id.cmp(&left.id))
            });
            let total = items.len() as u64;
            let items = items
                .into_iter()
                .skip(offset)
                .take(limit)
                .map(|record| StoredAdminWalletTransaction {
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
                })
                .collect::<Vec<_>>();
            return Ok((items, total));
        }

        let page = self
            .data
            .list_admin_wallet_transactions(wallet_id, limit, offset)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        Ok((page.items, page.total))
    }
    pub(crate) async fn read_admin_payment_order(
        &self,
        order_id: &str,
    ) -> Result<AdminWalletMutationOutcome<AdminWalletPaymentOrderRecord>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.admin_wallet_payment_order_store.as_ref() {
            return Ok(store
                .lock()
                .expect("admin wallet payment order store should lock")
                .get(order_id)
                .cloned()
                .map(AdminWalletMutationOutcome::Applied)
                .unwrap_or(AdminWalletMutationOutcome::NotFound));
        }

        if !self.has_wallet_data_reader() {
            return Ok(AdminWalletMutationOutcome::Unavailable);
        }

        let order = self
            .data
            .find_admin_payment_order(order_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        match order {
            Some(record) => Ok(AdminWalletMutationOutcome::Applied(
                stored_admin_payment_order_to_gateway(record),
            )),
            None => Ok(AdminWalletMutationOutcome::NotFound),
        }
    }
}

fn stored_admin_payment_order_to_gateway(
    record: StoredAdminPaymentOrder,
) -> AdminWalletPaymentOrderRecord {
    AdminWalletPaymentOrderRecord {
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
        gateway_order_id: record.gateway_order_id,
        status: record.status,
        gateway_response: record.gateway_response,
        created_at: record.created_at,
        paid_at: record.paid_at,
        credited_at: record.credited_at,
        expires_at: record.expires_at,
    }
}
