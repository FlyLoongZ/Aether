//! Analytics context for failed usage reports.
//!
//! Most of the shaping lives in `aether_usage_runtime::report_failure` and is
//! re-exported here so existing `crate::usage::reporting::failure::…` paths keep
//! working. Only the `GatewayError` classifier belongs to this crate.

pub(crate) use aether_usage_runtime::report_failure::*;

use serde_json::Value;

pub(crate) fn gateway_error_analytics_context(
    context: Option<&Value>,
    error: &crate::GatewayError,
) -> Option<Value> {
    match error {
        crate::GatewayError::AdmissionTimeout { .. } => {
            with_analytics_failure(context, "gateway", "admission", "gateway_admission_timeout")
        }
        crate::GatewayError::LocalExecutionPlanningTimeout { .. } => {
            with_analytics_failure(context, "gateway", "routing", "planning_timeout")
        }
        crate::GatewayError::PlanUsageLimited(_) => {
            with_analytics_failure(context, "client", "admission", "quota_exceeded")
        }
        crate::GatewayError::UpstreamUnavailable { .. } => {
            with_analytics_failure(context, "upstream", "connect", "upstream_unavailable")
        }
        crate::GatewayError::ControlUnavailable { .. } => {
            with_analytics_failure(context, "gateway", "routing", "control_unavailable")
        }
        crate::GatewayError::Internal(_) => {
            with_analytics_failure(context, "gateway", "finalize", "internal_error")
        }
        _ => context.cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytics_failure_gateway_admission_is_not_client_quota() {
        let error = crate::GatewayError::AdmissionTimeout {
            trace_id: "t".into(),
            gate: "upstream",
            queue_budget_ms: 20,
        };
        let result = gateway_error_analytics_context(None, &error).unwrap();
        assert_eq!(result["analytics_failure"]["origin"], "gateway");
        assert_eq!(result["analytics_failure"]["stage"], "admission");
    }
}
