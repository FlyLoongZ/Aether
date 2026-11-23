//! The admin billing handler family, below the gateway binary.
//!
//! Five route groups over one money vocabulary: preset / rule / collector
//! configuration, billing plans, provider finance snapshots, payment
//! administration and wallets. They share the request-shape helpers, the
//! [`AdminWalletMutationOutcome`] vocabulary and the audit events.
//!
//! Entry points take `&AdminAppState<'_, H>` with `H: BillingHost`; the handle derefs to
//! `H`, so `state.<method>()` resolves to the host's methods. Errors are
//! [`aether_contracts::ContractError`], narrowed once by the app's router. `cfg(test)`
//! branches are host methods because `cfg(test)` does not cross a crate boundary.

pub mod host;

use aether_admin_api::{AdminRouteRequest, AdminRouteResult};

/// 旧的 crate 内路径 `crate::api_error::ApiError`；类型已统一到 [`aether_admin_api::ApiError`]。
mod api_error {
    pub use aether_admin_api::ApiError;
}

mod collectors;
mod payments;
pub mod plans;
mod presets;
mod provider_accounts;
mod provider_expenses;
mod responses;
mod routes;
mod rules;
pub mod state_mapping;
mod values;
mod wallets;

pub use self::host::BillingHost;
/// The allowlisted projection of a stored payment-gateway response.
///
/// Public because it is a *security* boundary and `aether-domain-users` renders the same
/// field when it echoes a credited order; nothing else about it is a stable interface.
pub use self::payments::shared::admin_payment_gateway_response_projection;
/// The two values this family owns rather than borrows. The app re-exports both
/// from `state::types`, so its own call sites still spell them at the crate root.
pub use self::values::{AdminWalletMutationOutcome, GatewayAdminPaymentCallbackView};

// The family's shared response builders, value parsers and pagination rules,
// re-exported so the `super::<name>` paths in the submodules still resolve.
pub(crate) use self::responses::*;

/// The refund-risk confirmation-token logic, exported for the one app-side test.
///
/// That test proves a forged, expired, re-used or re-targeted token is rejected,
/// and it seals a real token through an `AppState`, so it cannot live here.
pub mod referral_confirmation {
    pub use crate::wallets::mutations::referral_preview::{
        confirmation_matches, confirmation_purpose,
    };
}

/// Dispatch one admin request into the billing family.
///
/// `None` means "not mine"; the caller tries the next family. The error is
/// [`aether_contracts::ContractError`], which the app's router narrows once.
pub async fn maybe_build_local_admin_billing_routes_response<H: BillingHost>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult {
    routes::maybe_build_local_admin_billing_routes_response(request).await
}
