//! What the direct payment gateways need from their host.
//!
//! [`PaymentDirectHost`] is the only host capability here that
//! `aether-system-config` does not answer: checkout needs the stored gateway
//! configuration row, the order a callback settles, and the key ring.
//!
//! It is separate from `SecretKeyRing` because the failure modes differ: a
//! missing key ring is a deployment misconfiguration, a missing order is a
//! caller error reported as a fixed string.
//!
//! `find_payment_gateway_config` returns the stored row unopened, and neither
//! method caches: a callback must observe the row the provider charged against.

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::billing::PaymentGatewayConfigRecord;
use aether_data_contracts::repository::wallet::StoredAdminPaymentOrder;

/// The three reads the direct payment gateways perform on their host.
pub trait PaymentDirectHost: aether_system_config::SecretKeyRing {
    /// Reads one provider's stored gateway configuration by provider key.
    ///
    /// `provider` is already normalized by the caller. `Ok(None)` means "not
    /// configured", which checkout reports as a business refusal.
    fn find_payment_gateway_config(
        &self,
        provider: &str,
    ) -> impl Future<Output = Result<Option<PaymentGatewayConfigRecord>, ContractError>> + Send;

    /// Reads the stored payment order a notify callback names.
    ///
    /// `Ok(None)` is an order this gateway did not create; the callback paths
    /// answer that with a fixed refusal instead of the repository's detail.
    fn find_payment_order_by_order_no(
        &self,
        order_no: &str,
    ) -> impl Future<Output = Result<Option<StoredAdminPaymentOrder>, ContractError>> + Send;
}
