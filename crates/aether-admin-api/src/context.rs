//! The request metadata an admin handler reads.

use std::ops::Deref;

use aether_gateway_control::GatewayControlDecision;
use axum::http::Method;

use crate::GatewayPublicRequestContext;

/// Read-only view of the control plane's view of the current request.
///
/// A `&`-wrapper instead of a clone: every helper in the admin tree takes
/// `AdminRequestContext<'_>` by value (it is `Copy`), and the only thing any of
/// them does with it is read a handful of fields.
#[derive(Clone, Copy)]
pub struct AdminRequestContext<'a> {
    context: &'a GatewayPublicRequestContext,
}

impl<'a> AdminRequestContext<'a> {
    pub fn new(context: &'a GatewayPublicRequestContext) -> Self {
        Self { context }
    }

    pub fn decision(&self) -> Option<&GatewayControlDecision> {
        self.context.control_decision.as_ref()
    }

    pub fn route_family(&self) -> Option<&str> {
        self.decision()
            .and_then(|decision| decision.route_family.as_deref())
    }

    pub fn route_kind(&self) -> Option<&str> {
        self.decision()
            .and_then(|decision| decision.route_kind.as_deref())
    }

    pub fn method(&self) -> &Method {
        &self.context.request_method
    }

    pub fn path(&self) -> &str {
        &self.context.request_path
    }

    pub fn query_string(&self) -> Option<&str> {
        self.context.request_query_string.as_deref()
    }

    pub fn content_type(&self) -> Option<&str> {
        self.context.request_content_type.as_deref()
    }

    pub fn trace_id(&self) -> &str {
        self.context.trace_id.as_str()
    }
}

impl<'a> Deref for AdminRequestContext<'a> {
    type Target = GatewayPublicRequestContext;

    fn deref(&self) -> &Self::Target {
        self.context
    }
}
