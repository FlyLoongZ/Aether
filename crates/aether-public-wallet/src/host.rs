//! The capabilities this family needs from the process it runs in.
//!
//! `H` is a generic: the only implementor is the gateway's `AppState`, whose impl
//! lives in the app. Anything reachable through [`AdminDataAccess`](aether_admin_api::AdminDataAccess)
//! (`state.data()`), `runtime`, [`PublicAuthHost`] or [`BillingHost`] stays off this trait.
//!
//! [`PublicAuthHost`] is a supertrait because every handler resolves a token through
//! it and the balance reads the cached, load-gated snapshot. [`BillingHost`] brings
//! the wallet reads with their `cfg(test)` short-circuits and the `SecretKeyRing`.
//!
//! One method remains: [`Self::maintenance_timezone`], the zone the wallet's "today"
//! window and the maintenance aggregation must share.

use aether_admin_billing::BillingHost;
use aether_public_auth::PublicAuthHost;
use chrono_tz::Tz;

/// What a public wallet or payment handler may ask of the process it runs in.
/// [`PublicAuthHost`] and [`BillingHost`] are supertraits; `find_wallet` is declared by
/// both, so this crate names the `BillingHost` one at its four call sites.
pub trait PublicWalletHost: PublicAuthHost + BillingHost {
    /// The timezone this process bills in.
    /// `APP_TIMEZONE`, parsed, falling back to the maintenance scheduler's default: the
    /// wallet day window and the daily-usage aggregation must name the same zone.
    fn maintenance_timezone(&self) -> Tz;
}
