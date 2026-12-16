//! `impl PublicWalletHost for AppState`, and the family's `AppState` tests. The one
//! method exists because `BillingHost` and `PublicAuthHost` already have impls here.
//!
//! `maintenance_timezone` forwards to `crate::maintenance::maintenance_timezone`
//! (`APP_TIMEZONE`, parsed, falling back to `MAINTENANCE_DEFAULT_TIMEZONE`) rather
//! than letting the crate read the variable itself: the wallet's "today" window and
//! the maintenance worker's daily-usage aggregation have to agree on that zone, and a
//! second copy of the env read would decide a different day for a balance row.
//!
//! The tests below call `AppState::new()` for its key ring, and one of them for the
//! legacy-envelope migration path; a crate cannot host them, since `AppState` is the
//! binary's.

use aether_public_wallet::PublicWalletHost;
use chrono_tz::Tz;

use crate::AppState;

impl PublicWalletHost for AppState {
    fn maintenance_timezone(&self) -> Tz {
        crate::maintenance::maintenance_timezone()
    }
}
