//! The wallet family's home in the app: the host impl and the family tests.
//!
//! `aether-public-wallet` owns the code. `host` holds
//! `impl PublicWalletHost for AppState`, the single place that says this process
//! is the public wallet host, plus the family tests that construct an `AppState`.
//! Same shape as `handlers/admin/system/host.rs`.
//!
//! Nothing here decides anything: no function in this file has a body beyond the
//! `impl`.

#[path = "wallet/host.rs"]
mod host;
