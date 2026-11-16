//! The billing family's home in the app: the entry point and the host impl.
//!
//! `aether-public-billing::billing` owns the code. What is left here is the entry
//! point `handlers/public/support.rs` calls
//! (`maybe_build_local_billing_response`), re-exported at the path it already
//! spells, and `host`: `impl BillingSurfaceHost for AppState`, the single place
//! that says this process is the public billing host, plus the family test that
//! constructs an `AppState`.
//!
//! Nothing here decides anything: the re-export is a `use`, not a wrapper.

#[path = "billing/host.rs"]
mod host;

pub(super) use aether_public_billing::billing::maybe_build_local_billing_response;
