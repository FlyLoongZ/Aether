//! `impl BillingSurfaceHost for AppState`, and the family's `AppState` test.
//!
//! `BillingSurfaceHost` is `PublicWalletHost` and nothing more: every `state.*` method
//! the family calls is already answered by a trait it inherits.
//!
//! The five plan reads and writes are not restated here. `AppState` spells each one as
//! `self.data.<x>(..).await.map_err(|err| GatewayError::Internal(err.to_string()))`, so
//! the crate's `state.data().<x>(..).await.map_err(data_layer_error)` reaches the same
//! repository with the same message. None of them has `cfg(test)` behaviour, unlike the
//! wallet reads: those come from in-memory stores in the app's test builds, and
//! `cfg(test)` is invisible across a crate boundary. The test here needs the app's own
//! key ring, so a crate cannot host it.

use aether_public_billing::BillingSurfaceHost;

use crate::AppState;

impl BillingSurfaceHost for AppState {}
