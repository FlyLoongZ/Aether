//! Local execution effects: the vocabulary the request path emits.
//!
//! These carry data only. Interpreting an effect needs host state (pool leases,
//! health counters, adaptive persistence), which is why the interpreter stays in
//! the gateway binary while the shapes live here: the execution runtime has to
//! name them, and a request-path module that names the app cannot move out of it.

use std::collections::BTreeMap;

use serde_json::Value;

use aether_contracts::ExecutionPlan;
use aether_dispatch_core::pure::LocalFailoverClassification;
use aether_usage_runtime::{GatewayStreamReportRequest, GatewaySyncReportRequest};

#[derive(Debug, Clone, Copy)]
pub struct LocalExecutionEffectContext<'a> {
    pub plan: &'a ExecutionPlan,
    pub report_context: Option<&'a Value>,
}

#[derive(Debug, Clone, Copy)]
pub struct LocalPoolErrorEffect<'a> {
    pub status_code: u16,
    pub classification: LocalFailoverClassification,
    pub headers: &'a BTreeMap<String, String>,
    pub error_body: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub struct LocalAttemptFailureEffect {
    pub status_code: u16,
    pub classification: LocalFailoverClassification,
}

#[derive(Debug, Clone, Copy)]
pub struct LocalAdaptiveRateLimitEffect<'a> {
    pub status_code: u16,
    pub classification: LocalFailoverClassification,
    pub headers: Option<&'a BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Copy)]
pub struct LocalHealthFailureEffect {
    pub status_code: u16,
    pub classification: LocalFailoverClassification,
}

#[derive(Debug, Clone, Copy)]
pub struct LocalHealthSuccessEffect;

#[derive(Debug, Clone, Copy)]
pub struct LocalAdaptiveSuccessEffect;

#[derive(Debug, Clone, Copy)]
pub struct LocalOAuthInvalidationEffect<'a> {
    pub status_code: u16,
    pub response_text: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub struct LocalOAuthSuccessEffect<'a> {
    pub status_code: u16,
    pub request_started_at_unix_ms: Option<u64>,
    pub request_order_id: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub enum LocalExecutionEffect<'a> {
    AttemptFailure(LocalAttemptFailureEffect),
    AdaptiveRateLimit(LocalAdaptiveRateLimitEffect<'a>),
    HealthFailure(LocalHealthFailureEffect),
    HealthSuccess(LocalHealthSuccessEffect),
    AdaptiveSuccess(LocalAdaptiveSuccessEffect),
    OauthInvalidation(LocalOAuthInvalidationEffect<'a>),
    #[cfg_attr(not(test), allow(dead_code))]
    OauthSuccess(LocalOAuthSuccessEffect<'a>),
    PoolSuccessSync {
        payload: &'a GatewaySyncReportRequest,
    },
    PoolSuccessStream {
        payload: &'a GatewayStreamReportRequest,
    },
    PoolError(LocalPoolErrorEffect<'a>),
    PoolStreamTimeout,
}

#[derive(Debug, Clone, Copy)]
pub struct LocalStreamFailureEffect<'a> {
    pub status_code: u16,
    pub headers: &'a BTreeMap<String, String>,
    pub response_text: Option<&'a str>,
    pub stream_timeout: bool,
}

impl<'a> LocalStreamFailureEffect<'a> {
    pub const fn new(
        status_code: u16,
        headers: &'a BTreeMap<String, String>,
        response_text: Option<&'a str>,
    ) -> Self {
        Self {
            status_code,
            headers,
            response_text,
            stream_timeout: false,
        }
    }

    pub const fn with_stream_timeout(mut self) -> Self {
        self.stream_timeout = true;
        self
    }
}
