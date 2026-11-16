//! The wallet family's home in the app: the route-kind shim and the host impl.
//!
//! `aether-public-wallet` owns the code. What is left here is boundary:
//!
//! * `dispatch` — `wallet/dispatch.rs` re-exported, because `support.rs` calls
//!   `support_wallet::dispatch::maybe_build_local_wallet_response`.
//! * `host` — `impl PublicWalletHost for AppState`, the single place that says
//!   "this process is the public wallet host", plus the family tests that
//!   construct an `AppState`. Same shape as `handlers/admin/system/host.rs`.
//! * the re-exports below, which keep `billing.rs`, `ccswitch.rs` and
//!   `dashboard_filters.rs` on the paths they already spell. Ten names cross this
//!   boundary; every one of them is a `pub` item of the crate, so the re-export
//!   is a `use` and not a wrapper.
//!
//! Nothing here decides anything: no function in this file has a body beyond the
//! `impl`.

#[path = "wallet/dispatch.rs"]
pub(super) mod dispatch;
#[path = "wallet/host.rs"]
mod host;

// The four balance/usage builders `ccswitch` and `dashboard_filters` read.

// The checkout/instruction projections `billing` composes with plan purchases.

// `billing`'s tests are the only caller of the wallet-recharge variant.
