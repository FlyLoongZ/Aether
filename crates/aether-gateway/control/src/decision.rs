//! The control-decision vocabulary.
//!
//! These types used to live in `apps/aether-gateway/src/control/`. They are pure
//! data — no host state, no database, no HTTP handlers — and several subsystems
//! outside `control/` speak them (`plan_usage_policy`, the proxy pipeline, the
//! admin surface). Keeping them in the binary meant every one of those modules
//! had to reach up into `control/`; the vocabulary belongs at the bottom of the
//! gateway stack instead, next to the request context it extends.

use aether_cache::{optional_strings_weight, value_weight, CacheWeight};

use aether_ai_formats::{ApiOperation, ClientSurface};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayCredentialCarrier {
    AuthorizationBearer,
    XApiKey,
    ApiKey,
    XGoogApiKey,
    QueryKey,
    CookieHeader,
}

impl GatewayCredentialCarrier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AuthorizationBearer => "authorization_bearer",
            Self::XApiKey => "x_api_key",
            Self::ApiKey => "api_key",
            Self::XGoogApiKey => "x_goog_api_key",
            Self::QueryKey => "query_key",
            Self::CookieHeader => "cookie_header",
        }
    }

    pub const fn request_auth_channel(self) -> &'static str {
        match self {
            Self::AuthorizationBearer | Self::CookieHeader => "bearer_like",
            Self::XApiKey | Self::ApiKey | Self::XGoogApiKey | Self::QueryKey => "api_key",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GatewayLocalAuthRejection {
    InvalidApiKey,
    LockedApiKey,
    WalletUnavailable,
    BalanceDenied { remaining: Option<f64> },
    ProviderNotAllowed { provider: String },
    ApiFormatNotAllowed { api_format: String },
    ModelNotAllowed { model: String },
    IpNotAllowed { remote_ip: String },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GatewayControlAuthContext {
    pub user_id: String,
    pub api_key_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_name: Option<String>,
    pub balance_remaining: Option<f64>,
    pub access_allowed: bool,
    #[serde(skip)]
    pub user_rate_limit: Option<i32>,
    #[serde(skip)]
    pub api_key_rate_limit: Option<i32>,
    #[serde(skip)]
    pub api_key_is_standalone: bool,
    #[serde(skip)]
    pub admin_bypass_limits: bool,
    #[serde(skip)]
    pub local_rejection: Option<GatewayLocalAuthRejection>,
    #[serde(skip)]
    pub allowed_models: Option<Vec<String>>,
    #[serde(skip)]
    pub ip_rules: Option<Vec<String>>,
    /// Credential verifier that established this API-key identity. Long-lived
    /// executions use it to prove that a later row with the same IDs is still
    /// the record authenticated by the original request.
    #[serde(skip)]
    pub verified_api_key_hash: Option<VerifiedApiKeyHash>,
}

#[derive(Clone)]
pub struct VerifiedApiKeyHash(String);

impl VerifiedApiKeyHash {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl aether_cache::CacheWeight for VerifiedApiKeyHash {
    fn cache_weight(&self) -> usize {
        aether_cache::value_weight::<Self>(self.0.capacity())
    }
}

impl std::fmt::Debug for VerifiedApiKeyHash {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("VerifiedApiKeyHash([REDACTED])")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayAdminPrincipalContext {
    pub user_id: String,
    pub user_role: String,
    pub session_id: Option<String>,
    pub management_token_id: Option<String>,
    pub management_token_permissions: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct GatewayControlDecision {
    pub public_path: String,
    pub public_query_string: Option<String>,
    pub route_class: Option<String>,
    pub route_family: Option<String>,
    pub route_kind: Option<String>,
    pub client_surface: Option<ClientSurface>,
    pub api_operation: Option<ApiOperation>,
    pub gateway_credential_carrier: Option<GatewayCredentialCarrier>,
    pub request_auth_channel: Option<String>,
    pub auth_endpoint_signature: Option<String>,
    pub execution_runtime_candidate: bool,
    pub auth_context: Option<GatewayControlAuthContext>,
    pub admin_principal: Option<GatewayAdminPrincipalContext>,
    pub local_auth_rejection: Option<GatewayLocalAuthRejection>,
    pub model_directive_policy: aether_ai_formats::system_features::ModelDirectivePolicySnapshot,
}

impl GatewayControlDecision {
    pub fn synthetic(
        public_path: impl Into<String>,
        route_class: Option<String>,
        route_family: Option<String>,
        route_kind: Option<String>,
        auth_endpoint_signature: Option<String>,
    ) -> Self {
        Self {
            public_path: public_path.into(),
            public_query_string: None,
            route_class,
            route_family,
            route_kind,
            client_surface: None,
            api_operation: None,
            gateway_credential_carrier: None,
            request_auth_channel: None,
            auth_endpoint_signature,
            execution_runtime_candidate: false,
            auth_context: None,
            admin_principal: None,
            local_auth_rejection: None,
            model_directive_policy: Default::default(),
        }
    }

    pub fn proxy_path_and_query(&self) -> String {
        if let Some(query) = self
            .public_query_string
            .as_deref()
            .filter(|value| !value.is_empty())
        {
            format!("{}?{}", self.public_path, query)
        } else {
            self.public_path.clone()
        }
    }

    pub fn is_execution_runtime_candidate(&self) -> bool {
        self.execution_runtime_candidate
    }

    /// Builder used by tests in the app.
    ///
    /// Not `#[cfg(test)]`: the tests that need it live in the app, where a
    /// crate-side `cfg(test)` method would not exist.
    pub fn with_execution_runtime_candidate(mut self, value: bool) -> Self {
        self.execution_runtime_candidate = value;
        self
    }
}

// The weight impl has to live with the type: both `CacheWeight` and
// `GatewayControlAuthContext` are foreign to the app now, so the orphan rule
// forbids keeping it there.
impl CacheWeight for GatewayControlAuthContext {
    fn cache_weight(&self) -> usize {
        let strings = self.user_id.capacity()
            + self.api_key_id.capacity()
            + self.username.as_ref().map_or(0, String::capacity)
            + self.api_key_name.as_ref().map_or(0, String::capacity)
            + self
                .verified_api_key_hash
                .as_ref()
                .map_or(0, CacheWeight::cache_weight);
        let lists = optional_strings_weight(self.allowed_models.as_ref())
            + optional_strings_weight(self.ip_rules.as_ref());
        value_weight::<Self>(strings + lists)
    }
}
