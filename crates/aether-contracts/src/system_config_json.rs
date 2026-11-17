//! "Read one system-config value" as a host capability.
//!
//! The rate limiter, the OAuth identity flows, the admin user family and the
//! public OAuth host all ask their host this question, and none of them can
//! name the others: they sit on three branches of the dependency graph, and
//! `aether-oauth` cannot reach `aether-gateway-data` without closing a cycle.
//! `aether-contracts` is the leaf they all depend on, so the capability is
//! declared once here and inherited.
//!
//! Deliberately untyped: a typed accessor per key would put config-key
//! knowledge in a leaf crate. The future is boxed, not `impl Future`, because
//! the identity OAuth host holds this capability as `&dyn SystemConfigJsonSource`.

use serde_json::Value;

use crate::contract_error::ContractError;

/// The host can read one system-config key, through its own cache windows.
pub trait SystemConfigJsonReader: Send + Sync {
    /// One config value, or `None` when the key is absent.
    fn read_system_config_json_value<'a>(
        &'a self,
        key: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<Value>, ContractError>> + Send + 'a>,
    >;
}
