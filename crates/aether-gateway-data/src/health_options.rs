//! The option values the health-monitor payload builders take.
//!
//! [`ApiFormatHealthMonitorOptions`] and [`ModelHealthMonitorOptions`] name the
//! columns each view asks for; [`HealthMonitorRelationDimension`] is the
//! `?dimension=` vocabulary of `health/related`.
//!
//! Both readers of the four `build_*_health_monitor_payload` builders live above
//! this crate: the public catalogue in the binary and `aether-domain-endpoint`.
//! A type the two must agree on can live in neither, so it sits next to the
//! queries whose columns it names.
//!
//! [`HealthMonitorRelationDimension::parse`] owns the `400` on both routes.

/// Which columns the api-format health monitor view renders.
/// The console asks for provider and key counts but not the local api path,
/// since the admin view has no `base_url` column; the public catalogue asks for
/// the opposite, which is why the struct exists at all.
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
/// One field: the admin view counts the providers serving a model, the public one
/// does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelHealthMonitorOptions {
    /// Include the number of providers serving the model.
    pub include_provider_count: bool,
}

/// The `?dimension=` vocabulary of `health/related`.
///
/// Parsing is case-insensitive and accepts the two api-format aliases the
/// console's older links still send.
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
    /// The api-format aliases (`api_format`, `api-format`) are carried verbatim
    /// because the console's older links still send them.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "endpoint" | "api_format" | "api-format" => Some(Self::Endpoint),
            "model" => Some(Self::Model),
            "provider" => Some(Self::Provider),
            _ => None,
        }
    }

    /// The wire word for this dimension: `endpoint` / `model` / `provider`.
    ///
    /// The aliases are an input spelling only: the related-rows payload echoes
    /// the dimension back under this name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Endpoint => "endpoint",
            Self::Model => "model",
            Self::Provider => "provider",
        }
    }
}
