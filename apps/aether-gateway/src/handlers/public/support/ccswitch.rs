//! The client-config switch family's home in the app: one re-export.
//!
//! `aether-public-billing::ccswitch` owns the code — the `/api/ccswitch/usage`
//! header. What is left here is the entry point `handlers/public/support.rs`
//! calls (`maybe_build_local_ccswitch_response`), re-exported at the path it
//! already spells. The family has no host impl of its own: it is served by
//! `BillingSurfaceHost`, whose `AppState` impl lives in
//! `support/billing/host.rs`.

pub(super) use aether_public_billing::ccswitch::maybe_build_local_ccswitch_response;
