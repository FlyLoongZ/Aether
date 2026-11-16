//! Authorization for wallet-shaped fields on user and API-key writes now lives
//! in `aether-admin-users::shared::wallet_authorization`.
//!
//! `unlimited`, `initial_gift_usd`, `limit_mode` and `unlimited_balance` all
//! mint balance. Two families enforce that rule — `handlers/admin/users` (which
//! moved) and `handlers/admin/auth/api_keys` (which did not) — so the policy has
//! to sit in exactly one place. It moved down with the larger consumer and this
//! file re-exports it, which is why `crate::handlers::admin::shared::
//! may_adjust_wallet_balances` still resolves for the standalone API-key
//! handlers.
//!
//! The module stays declared where it was so no call site moved.

pub(crate) use aether_admin_users::{may_adjust_wallet_balances, warn_dropped_wallet_fields};
