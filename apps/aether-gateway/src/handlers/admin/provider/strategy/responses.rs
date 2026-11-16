//! The strategy `503` envelopes: a shim over
//! `aether_admin_provider::strategy::responses`.
//!
//! `handlers/admin/request/provider/routes/strategy.rs` renders both details when
//! the process has no catalogue reader (billing write, quota reset) or no usage
//! reader (stats), which is a decision the dispatch makes and this crate cannot.
