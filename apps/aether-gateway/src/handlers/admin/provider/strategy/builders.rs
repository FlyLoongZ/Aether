//! The provider strategy views: a shim over `aether_admin_provider::strategy`.
//!
//! The four route bodies (list, billing update, stats, quota reset) and their two
//! `503` envelopes moved in wave 4a. What is left in this directory is this
//! re-export, its sibling `responses` shim, and the twelve-line forwarder in
//! [`mod`](self).
//!
//! The route *dispatch* — "is this the `provider_strategy_manage` family, which
//! route kind, does this process have a catalogue reader" — stays in
//! `handlers/admin/request/provider/routes/strategy.rs`, because it reads the
//! control-plane decision and answers the `data_unavailable` envelope, which is
//! this binary's request lifecycle. That file imports the four builders and
//! `AdminProviderStrategyBillingRequest` from here by their old
//! `provider::strategy::builders::…` spelling.
