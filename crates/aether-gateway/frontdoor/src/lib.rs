pub mod body;
mod connection;
mod connection_metrics;
mod first_request;
pub mod middleware;
pub mod request_activity;
pub mod request_lifecycle;

pub use body::{
    BodyBufferBudget, BodyBufferError, BodyBufferPolicy, BodyBufferReservation, BufferedBody,
    DEFAULT_BODY_BUFFER_PERMIT_BYTES,
};
pub use connection::{
    http_connection_limit, AdmittedConnection, HttpConnectionBudget, HttpConnectionBudgetSnapshot,
};
pub use connection_metrics::http_connection_metric_samples;
pub use first_request::{drive_first_request_connection, FirstRequestGate, FirstRequestService};

pub use middleware::access_log::{
    access_log_middleware, sanitize_access_log_path, should_downgrade_access_log,
    GatewayRequestAcceptedAt, RequestLogEmitted,
};
pub use middleware::cf_headers::{apply_cf_header_stripping, strip_cf_headers_middleware};

// The formatter is a leaf operation with no HTTP dependency, so it lives in
// `aether-contracts`; re-exported here so every existing
// `aether_gateway_frontdoor::short_request_id` import keeps working.
pub use aether_contracts::request_id::short_request_id;
