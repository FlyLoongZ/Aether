//! The capabilities this family needs from the process it runs in.
//!
//! `H` is a generic: the only implementor is the gateway's `AppState`, in an impl
//! that lives in the app. Nothing reachable through `AdminDataAccess` (`state.data()`)
//! or `runtime`, `PublicAuthHost`, `PublicWalletHost` or `PaymentDirectHost` is
//! redeclared here: this trait has no methods.
//!
//! [`PublicWalletHost`] is the single supertrait because every helper here is
//! generic over it, and it already joins `PublicAuthHost`, `BillingHost` and
//! `PaymentDirectHost`. The name `BillingSurfaceHost` avoids the second meaning
//! of `BillingHost`, the admin host. Errors are `ContractError` from every port,
//! plus the `String` details the handlers echo verbatim.

use aether_public_wallet::PublicWalletHost;

/// What a public billing or client-config handler may ask of the process it runs in.
/// No methods: every call is answered by [`PublicWalletHost`] or one of its
/// supertraits.
pub trait BillingSurfaceHost: PublicWalletHost {}
