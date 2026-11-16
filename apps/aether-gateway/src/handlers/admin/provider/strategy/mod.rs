//! `/api/admin/provider-strategy` — the forwarder the provider router calls.
//!
//! Wave 4a moved the four route bodies and their two `503` envelopes into
//! `aether_admin_provider::strategy`, so [`builders`] and [`responses`] below are
//! re-export shims and `handlers/admin/request/provider/routes/strategy.rs` kept
//! its `provider::strategy::builders::…` spelling.
//!
//! This file and [`routes`] stay in the app for one reason: the dispatch decides
//! whether the request is the `provider_strategy_manage` family, which route kind
//! it is, and whether this process has a catalogue reader — then answers the
//! `data_unavailable` or `not found` envelope itself. That is the binary's request
//! lifecycle, exactly as `query/routes.rs` is for the model probe.

pub(crate) mod builders;
pub(crate) mod responses;
