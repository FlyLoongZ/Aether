//! The two option structs and the one enum this family needs from
//! `apps/aether-gateway/src/handlers/public/catalog_helpers.rs`.
//!
//! # Why mirrors and not the originals
//!
//! `catalog_helpers.rs` is the *public* catalogue's module, it is `pub(crate)`,
//! and it lives in the binary — three reasons a crate below the gateway cannot
//! name its types. This family is the fourth reader of four of its payload
//! builders (the health-monitor views the admin console renders), and every one
//! of those builders takes one of the three values below:
//!
//! | value | shape | role here |
//! | --- | --- | --- |
//! | [`ApiFormatHealthMonitorOptions`] | three `bool`s | which columns the console asks for |
//! | [`ModelHealthMonitorOptions`] | one `bool` | ditto, for the model view |
//! | [`HealthMonitorRelationDimension`] | three variants | `?dimension=` on `/health/related` |
//!
//! They are pure values — no behaviour, no host, no `AppState` — which is
//! exactly the case where a mirror is cheaper than a capability: a `bool` is
//! not a port. The app's `impl EndpointHost for AppState` is the one place the
//! two spellings meet, and it converts field-for-field.
//!
//! # Where the two copies collapse
//!
//! The originals belong in `aether-gateway-data` next to the read models the
//! four builders project (they are option bags for *that* crate's health
//! queries, and `catalog_helpers.rs` is the only thing that would have to
//! change). This wave cannot edit that module, so the copies stand and both
//! sides carry this note. [`HealthMonitorRelationDimension::parse`] is carried
//! verbatim, including its two aliases (`api_format`, `api-format`), because the
//! `400` sentence on `/health/related` is derived from it: "dimension 必须是
//! endpoint、model 或 provider" is only true if this parse is the one that ran.

/// Which columns the api-format health monitor view renders.
///
/// Mirror of `catalog_helpers::ApiFormatHealthMonitorOptions`. The console asks
/// for provider and key counts but not the local api path (`include_api_path:
/// false` — the admin view has no `base_url` column); the public catalogue asks
/// for the opposite, which is why the struct exists at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApiFormatHealthMonitorOptions {
    /// Include each format's local api path.
    pub include_api_path: bool,
    /// Include the number of providers serving the format.
    pub include_provider_count: bool,
    /// Include the number of keys the format can use.
    pub include_key_count: bool,
}

/// Which columns the model health monitor view renders.
///
/// Mirror of `catalog_helpers::ModelHealthMonitorOptions`. One field today: the
/// admin view counts the providers serving a model, the public one does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelHealthMonitorOptions {
    /// Include the number of providers serving the model.
    pub include_provider_count: bool,
}

/// The `?dimension=` vocabulary of `/api/admin/endpoints/health/related`.
///
/// Mirror of `catalog_helpers::HealthMonitorRelationDimension`. Parsing is
/// case-insensitive and accepts the two api-format aliases the console's older
/// links still send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthMonitorRelationDimension {
    /// Related rows around one api format.
    Endpoint,
    /// Related rows around one model.
    Model,
    /// Related rows around one provider.
    Provider,
}

impl HealthMonitorRelationDimension {
    /// Parse the query parameter; `None` is the caller's `400`.
    ///
    /// Verbatim from the app: the aliases are what makes the route's
    /// "dimension 必须是 endpoint、model 或 provider" sentence honest.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "endpoint" | "api_format" | "api-format" => Some(Self::Endpoint),
            "model" => Some(Self::Model),
            "provider" => Some(Self::Provider),
            _ => None,
        }
    }
}
