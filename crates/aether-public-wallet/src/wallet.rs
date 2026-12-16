//! The `/api/wallet/**` route kinds, their payload builders and the primitives
//! they share.
//!
//! `wallet/` holds the balance/flow/transaction handlers, the redeem-code
//! handler, `primitives` (the leaf every one of them reads) and `dispatch`
//! (the route-kind switch `support.rs` calls).

#[path = "wallet/dispatch.rs"]
pub mod dispatch;
#[path = "wallet/flow.rs"]
mod flow;
#[path = "wallet/primitives.rs"]
pub(crate) mod primitives;
#[path = "wallet/reads.rs"]
mod reads;
#[path = "wallet/redeem.rs"]
mod redeem;

pub(crate) use self::primitives::{
    redeem_wallet_code, resolve_wallet_request_scope, wallet_normalize_optional_string_field,
    wallet_timezone, WalletRequestScope,
};

// The four builders `ccswitch` and `dashboard_filters` read outside this family.
pub use self::reads::{
    build_wallet_balance_payload_for_auth_scope, build_wallet_balance_payload_for_user,
    build_wallet_live_today_usage_payload_for_api_key,
    build_wallet_live_today_usage_payload_for_user,
};
