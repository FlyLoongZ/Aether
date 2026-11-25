use std::collections::BTreeMap;
use std::sync::Mutex;

use aether_runtime::{MetricKind, MetricLabel, MetricSample};

use crate::control::GatewayControlDecision;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum GatewayFallbackMetricKind {
    LocalExecutionRuntimeMiss,
}

impl GatewayFallbackMetricKind {
    fn metric_name(self) -> &'static str {
        match self {
            Self::LocalExecutionRuntimeMiss => "local_execution_runtime_miss_total",
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::LocalExecutionRuntimeMiss => {
                "Number of requests that were terminated locally after execution runtime miss because no proxy fallback exists."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum GatewayFallbackReason {
    #[cfg_attr(not(test), allow(dead_code))]
    RemoteDecisionMiss,
    SchedulerDecisionUnsupported,
    LocalExecutionPathRequired,
}

impl GatewayFallbackReason {
    pub(crate) fn as_label_value(self) -> &'static str {
        match self {
            Self::RemoteDecisionMiss => "remote_decision_miss",
            Self::SchedulerDecisionUnsupported => "scheduler_decision_unsupported",
            Self::LocalExecutionPathRequired => "local_execution_path_required",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GatewayFallbackMetricKey {
    kind: GatewayFallbackMetricKind,
    route_class: String,
    route_family: String,
    route_kind: String,
    plan_kind: String,
    execution_path: String,
    reason: GatewayFallbackReason,
}

#[derive(Debug, Default)]
pub(crate) struct GatewayFallbackMetrics {
    counters: Mutex<BTreeMap<GatewayFallbackMetricKey, u64>>,
}

impl GatewayFallbackMetrics {
    pub(crate) fn record(
        &self,
        kind: GatewayFallbackMetricKind,
        decision: Option<&GatewayControlDecision>,
        plan_kind: Option<&str>,
        execution_path: Option<&str>,
        reason: GatewayFallbackReason,
    ) {
        let key = GatewayFallbackMetricKey {
            kind,
            route_class: decision
                .and_then(|decision| decision.route_class.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("unknown")
                .to_string(),
            route_family: decision
                .and_then(|decision| decision.route_family.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("unknown")
                .to_string(),
            route_kind: decision
                .and_then(|decision| decision.route_kind.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("unknown")
                .to_string(),
            plan_kind: plan_kind
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("none")
                .to_string(),
            execution_path: execution_path
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("none")
                .to_string(),
            reason,
        };

        let mut counters = self
            .counters
            .lock()
            .expect("fallback metrics lock poisoned");
        *counters.entry(key).or_default() += 1;
    }

    pub(crate) fn metric_samples(&self) -> Vec<MetricSample> {
        self.counters
            .lock()
            .expect("fallback metrics lock poisoned")
            .iter()
            .map(|(key, value)| {
                MetricSample::new(
                    key.kind.metric_name(),
                    key.kind.help(),
                    MetricKind::Counter,
                    *value,
                )
                .with_labels(vec![
                    MetricLabel::new("route_class", key.route_class.clone()),
                    MetricLabel::new("route_family", key.route_family.clone()),
                    MetricLabel::new("route_kind", key.route_kind.clone()),
                    MetricLabel::new("plan_kind", key.plan_kind.clone()),
                    MetricLabel::new("execution_path", key.execution_path.clone()),
                    MetricLabel::new("reason", key.reason.as_label_value()),
                ])
            })
            .collect()
    }
}

