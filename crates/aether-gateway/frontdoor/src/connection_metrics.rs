//! Prometheus samples for the inbound connection budget.
//!
//! [`HttpConnectionBudgetSnapshot`] is produced by this crate's frontdoor
//! middleware, so its scrape projection lives next to it.

use aether_runtime::{MetricKind, MetricSample};

use crate::connection::HttpConnectionBudgetSnapshot;

pub fn http_connection_metric_samples(
    snapshot: &HttpConnectionBudgetSnapshot,
) -> Vec<MetricSample> {
    vec![
        MetricSample::new(
            "gateway_http_connections_limit",
            "Maximum admitted inbound TCP connections across gateway listeners.",
            MetricKind::Gauge,
            u64::try_from(snapshot.limit).unwrap_or(u64::MAX),
        ),
        MetricSample::new(
            "gateway_http_connections_in_flight",
            "Currently admitted inbound TCP connections, including upgraded connections.",
            MetricKind::Gauge,
            u64::try_from(snapshot.in_flight).unwrap_or(u64::MAX),
        ),
        MetricSample::new(
            "gateway_http_connections_high_watermark",
            "Highest simultaneous admitted inbound TCP connection count.",
            MetricKind::Gauge,
            u64::try_from(snapshot.high_watermark).unwrap_or(u64::MAX),
        ),
        MetricSample::new(
            "gateway_http_connections_rejected_total",
            "Inbound TCP connections closed because the connection budget was full.",
            MetricKind::Counter,
            snapshot.rejected_total,
        ),
        MetricSample::new(
            "gateway_http_connections_accept_errors_total",
            "Listener accept errors retried with bounded backoff.",
            MetricKind::Counter,
            snapshot.accept_errors_total,
        ),
    ]
}
