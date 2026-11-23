//! The two shape conversions this family owns.
//!
//! Both are the only place a second opinion about what `NotFound` means could appear: the
//! handlers and the app's wallet runtime both classify their writes through them.
//!
//! `stored_admin_payment_order_to_gateway` is not here: it is the projection
//! `list_admin_payment_orders` applies, and that is a [`crate::BillingHost`] method, so a copy
//! would be dead code.

use aether_data_contracts::repository::billing::AdminBillingMutationOutcome;
use aether_data_contracts::repository::wallet::WalletMutationOutcome;
use aether_gateway_data::LocalMutationOutcome;

use crate::values::AdminWalletMutationOutcome;

/// Billing write outcome → the gateway's local-mutation outcome.
///
/// The two enums are structurally identical; the data contracts cannot name
/// `aether-gateway-data`, so the mapping is the seam.
pub fn local_mutation_outcome<T>(
    outcome: AdminBillingMutationOutcome<T>,
) -> LocalMutationOutcome<T> {
    match outcome {
        AdminBillingMutationOutcome::Applied(value) => LocalMutationOutcome::Applied(value),
        AdminBillingMutationOutcome::NotFound => LocalMutationOutcome::NotFound,
        AdminBillingMutationOutcome::Invalid(detail) => LocalMutationOutcome::Invalid(detail),
        AdminBillingMutationOutcome::Unavailable => LocalMutationOutcome::Unavailable,
    }
}

/// The wallet repository's outcome → the admin mutation outcome.
///
/// `None` is the repository's "no writer configured" answer, which is
/// [`AdminWalletMutationOutcome::Unavailable`] and not an error.
pub fn wallet_mutation_outcome<T>(
    outcome: Option<WalletMutationOutcome<T>>,
) -> AdminWalletMutationOutcome<T> {
    match outcome {
        Some(WalletMutationOutcome::Applied(value)) => AdminWalletMutationOutcome::Applied(value),
        Some(WalletMutationOutcome::NotFound) => AdminWalletMutationOutcome::NotFound,
        Some(WalletMutationOutcome::Invalid(detail)) => AdminWalletMutationOutcome::Invalid(detail),
        None => AdminWalletMutationOutcome::Unavailable,
    }
}
