//! The failure report a stream turn produces, and the client-facing wording of
//! each failure kind.
//!
//! These are values and one string table: nothing here reads state. The callers
//! that record a report against a request candidate, shape the HTTP response, or
//! drive the local-failover effects stayed in the binary.

use aether_contracts::{ExecutionError, ExecutionErrorKind, ExecutionPhase, ExecutionTelemetry};
use aether_dispatch_core::pure::with_upstream_response_report_context;
use aether_usage_runtime::report_failure::execution_error_analytics_context;
use aether_usage_runtime::GatewaySyncReportRequest;
use base64::Engine as _;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::stream::error_status::first_non_empty_error_text;
use crate::MAX_STREAM_BODY_CAPTURE_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamFailureKind {
    UpstreamHttp,
    TransportTimeout,
    TransportOther,
    InternalGateway,
}

#[derive(Debug, Clone, Copy)]
pub struct StreamFailureDisposition {
    pub client_status: u16,
    pub rebuild_client_body: bool,
}

#[derive(Debug, Clone)]
pub struct StreamFailureReport {
    pub status_code: u16,
    pub error_type: String,
    pub error_message: String,
    pub kind: StreamFailureKind,
    pub upstream_status_code: Option<u16>,
    pub transport_error: bool,
    pub honor_http_failover: bool,
    pub extra_error_fields: Map<String, Value>,
    pub provider_body_json: Option<Value>,
    pub analytics_failure: Option<Value>,
}

impl StreamFailureReport {
    pub fn disposition(&self) -> StreamFailureDisposition {
        StreamFailureDisposition {
            client_status: self.status_code,
            rebuild_client_body: !matches!(self.kind, StreamFailureKind::UpstreamHttp),
        }
    }
}

pub fn transport_failure_kind(error_type: &str) -> StreamFailureKind {
    let lowered = error_type.trim().to_ascii_lowercase();
    if lowered.contains("timeout") || lowered.contains("timed_out") {
        StreamFailureKind::TransportTimeout
    } else {
        StreamFailureKind::TransportOther
    }
}

#[derive(Serialize)]
pub struct StreamFailureBody<'a> {
    error: StreamFailureBodyFields<'a>,
}

#[derive(Serialize)]
pub struct StreamFailureBodyFields<'a> {
    #[serde(rename = "type")]
    error_type: &'a str,
    message: &'a str,
    code: u16,
    #[serde(flatten)]
    pub extra_error_fields: &'a Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamFailureHandling {
    Terminal,
    HonorLocalFailover,
}

pub fn encode_bounded_stream_capture(body: &[u8]) -> Option<String> {
    encode_stream_capture_with_limit(body, MAX_STREAM_BODY_CAPTURE_BYTES)
}

pub fn encode_stream_capture_with_limit(body: &[u8], max_bytes: usize) -> Option<String> {
    let captured = &body[..body.len().min(max_bytes)];
    (!captured.is_empty()).then(|| base64::engine::general_purpose::STANDARD.encode(captured))
}

pub fn stable_stream_failure_message(error_type: &str) -> &'static str {
    client_message_for_error_type(error_type).unwrap_or("Execution runtime stream failed")
}

pub fn public_execution_error_message(error: &ExecutionError) -> String {
    if let Some(message) = client_message_for_execution_error_kind(&error.kind) {
        return message.to_string();
    }
    // Only the upstream-status kinds land here; they are described by the code
    // the provider returned rather than by the failure kind.
    error
        .upstream_status
        .map(|status| format!("Upstream request returned HTTP {status}"))
        .unwrap_or_else(|| "Upstream request failed".to_string())
}

impl StreamFailureReport {
    pub fn into_body_jsons(self) -> (Value, Option<Value>) {
        let Self {
            status_code,
            error_type,
            error_message,
            kind: _,
            upstream_status_code: _,
            transport_error: _,
            honor_http_failover: _,
            mut extra_error_fields,
            provider_body_json,
            analytics_failure: _,
        } = self;
        extra_error_fields.insert("type".to_string(), Value::String(error_type));
        extra_error_fields.insert("message".to_string(), Value::String(error_message));
        extra_error_fields.insert("code".to_string(), Value::from(status_code));
        let normalized_body = Value::Object(Map::from_iter([(
            "error".to_string(),
            Value::Object(extra_error_fields),
        )]));
        match provider_body_json {
            Some(provider_body) if provider_body != normalized_body => {
                (provider_body, Some(normalized_body))
            }
            Some(provider_body) => (provider_body, None),
            None => (normalized_body, None),
        }
    }

    pub fn to_json_string(&self) -> serde_json::Result<String> {
        serde_json::to_string(&StreamFailureBody {
            error: StreamFailureBodyFields {
                error_type: self.error_type.as_str(),
                message: self.error_message.as_str(),
                code: self.status_code,
                extra_error_fields: &self.extra_error_fields,
            },
        })
    }
}

pub fn build_stream_failure_report(
    error_type: impl Into<String>,
    _error_message: impl Into<String>,
    status_code: u16,
) -> StreamFailureReport {
    let error_type = error_type.into();
    let error_message = stable_stream_failure_message(error_type.as_str()).to_string();
    StreamFailureReport {
        status_code,
        error_type,
        error_message,
        kind: StreamFailureKind::InternalGateway,
        upstream_status_code: Some(status_code),
        transport_error: false,
        honor_http_failover: false,
        extra_error_fields: Map::new(),
        provider_body_json: None,
        analytics_failure: None,
    }
}

pub fn build_stream_transport_failure_report(
    error_type: impl Into<String>,
    _error_message: impl Into<String>,
    status_code: u16,
) -> StreamFailureReport {
    let error_type = error_type.into();
    StreamFailureReport {
        status_code,
        error_message: stable_stream_failure_message(error_type.as_str()).to_string(),
        kind: transport_failure_kind(error_type.as_str()),
        error_type,
        upstream_status_code: None,
        transport_error: true,
        honor_http_failover: false,
        extra_error_fields: Map::new(),
        provider_body_json: None,
        analytics_failure: None,
    }
}

pub fn build_stream_failure_from_execution_error(error: &ExecutionError) -> StreamFailureReport {
    let transport_error = execution_error_is_transport(error);
    let fallback_status_code = if matches!(
        error.kind,
        ExecutionErrorKind::ConnectTimeout
            | ExecutionErrorKind::FirstByteTimeout
            | ExecutionErrorKind::ReadTimeout
    ) {
        504
    } else {
        502
    };
    let status_code = error.upstream_status.unwrap_or(fallback_status_code);
    let error_type = serde_json::to_value(&error.kind)
        .ok()
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "internal".to_string());
    let error_message = public_execution_error_message(error);
    let phase = serde_json::to_value(&error.phase).unwrap_or(Value::Null);
    let mut error_object = Map::from_iter([
        ("phase".to_string(), phase),
        ("retryable".to_string(), Value::Bool(error.retryable)),
        (
            "failover_recommended".to_string(),
            Value::Bool(error.failover_recommended),
        ),
    ]);
    if let Some(upstream_status) = error.upstream_status {
        error_object.insert("upstream_status".to_string(), Value::from(upstream_status));
    }

    let kind = if error.upstream_status.is_some() {
        StreamFailureKind::UpstreamHttp
    } else if matches!(
        error.kind,
        ExecutionErrorKind::ConnectTimeout
            | ExecutionErrorKind::FirstByteTimeout
            | ExecutionErrorKind::ReadTimeout
    ) {
        StreamFailureKind::TransportTimeout
    } else {
        StreamFailureKind::TransportOther
    };
    StreamFailureReport {
        status_code,
        error_type,
        error_message,
        kind,
        upstream_status_code: error.upstream_status,
        transport_error,
        honor_http_failover: error.upstream_status.is_some(),
        extra_error_fields: error_object,
        provider_body_json: None,
        analytics_failure: execution_error_analytics_context(None, error)
            .and_then(|context| context.get("analytics_failure").cloned()),
    }
}

pub fn build_stream_failure_from_provider_error_body(
    status_code: u16,
    body_json: &Value,
) -> StreamFailureReport {
    let body_object = body_json.as_object();
    let error_object = body_object
        .and_then(|object| object.get("error"))
        .and_then(Value::as_object);
    let error_type =
        first_non_empty_error_text(error_object, body_object, &["type", "code", "status"])
            .unwrap_or_else(|| "upstream_error".to_string());
    let error_message = first_non_empty_error_text(
        error_object,
        body_object,
        &["message", "detail", "reason", "status", "type", "code"],
    )
    .unwrap_or_else(|| format!("upstream stream returned error status {status_code}"));

    StreamFailureReport {
        status_code,
        error_type,
        error_message,
        kind: StreamFailureKind::UpstreamHttp,
        upstream_status_code: Some(status_code),
        transport_error: false,
        honor_http_failover: true,
        extra_error_fields: Map::new(),
        provider_body_json: Some(body_json.clone()),
        analytics_failure: None,
    }
}

pub fn execution_error_is_transport(error: &ExecutionError) -> bool {
    if error.upstream_status.is_some() {
        return false;
    }
    let explicit_transport_kind = matches!(
        error.kind,
        ExecutionErrorKind::ConnectTimeout
            | ExecutionErrorKind::FirstByteTimeout
            | ExecutionErrorKind::ReadTimeout
            | ExecutionErrorKind::TlsError
            | ExecutionErrorKind::ProxyError
            | ExecutionErrorKind::ProtocolError
    );
    let retryable_internal_transport_phase = matches!(error.kind, ExecutionErrorKind::Internal)
        && (error.retryable || error.failover_recommended)
        && matches!(
            error.phase,
            ExecutionPhase::Connect
                | ExecutionPhase::Handshake
                | ExecutionPhase::Write
                | ExecutionPhase::FirstByte
                | ExecutionPhase::StreamRead
        );
    explicit_transport_kind || retryable_internal_transport_phase
}

pub fn build_stream_failure_sync_payload(
    trace_id: &str,
    report_kind: String,
    report_context: Option<Value>,
    mut headers: std::collections::BTreeMap<String, String>,
    telemetry: Option<ExecutionTelemetry>,
    provider_buffered_body: &[u8],
    failure: StreamFailureReport,
) -> GatewaySyncReportRequest {
    let status_code = failure.status_code;
    let upstream_status_code = failure.upstream_status_code;
    let transport_error = failure.transport_error;
    let analytics_failure = failure.analytics_failure.clone();
    let (body, client_body) = failure.into_body_jsons();
    let provider_headers = headers.clone();
    headers.retain(|name, _| {
        !name.eq_ignore_ascii_case("content-encoding")
            && !name.eq_ignore_ascii_case("content-length")
            && !name.eq_ignore_ascii_case("content-type")
    });
    headers.insert("content-type".to_string(), "application/json".to_string());
    let report_context = upstream_status_code
        .and_then(|upstream_status_code| {
            with_upstream_response_report_context(
                report_context.as_ref(),
                upstream_status_code,
                Some(&provider_headers),
                Some(&body),
                None,
                None,
            )
        })
        .or(report_context);
    let report_context = report_context.map(|mut context| {
        if let Some(object) = context.as_object_mut() {
            if let Some(failure) = analytics_failure {
                object.insert("analytics_failure".into(), failure);
            }
            if upstream_status_code.is_some() {
                let provider_headers =
                    serde_json::to_value(&provider_headers).unwrap_or(Value::Null);
                object.insert("provider_response_headers".to_string(), provider_headers);
            }
            if transport_error {
                object.insert("transport_error".to_string(), Value::Bool(true));
            }
        }
        context
    });

    GatewaySyncReportRequest {
        trace_id: trace_id.to_string(),
        report_kind,
        report_context,
        status_code,
        provider_headers,
        client_headers: Some(headers),
        body_json: Some(body),
        client_body_json: client_body,
        body_base64: encode_bounded_stream_capture(provider_buffered_body),
        telemetry,
    }
}

pub const UPSTREAM_STREAM_FAILURE_MESSAGE: &str = "Upstream response stream failed";
pub const EXECUTION_STREAM_PROTOCOL_FAILURE_MESSAGE: &str =
    "Execution runtime stream protocol failed";
pub const EXECUTION_STREAM_FAILURE_MESSAGE: &str = "Execution runtime stream failed";
pub const EXECUTION_STREAM_PROCESSING_FAILURE_MESSAGE: &str =
    "Execution runtime stream processing failed";

/// The single client-facing text table for execution failures.
///
/// Both the transport projection and the stream failure reports read it, so a
/// failure never reads differently depending on which path happened to handle
/// it. `None` means the text depends on the response (an upstream HTTP status)
/// rather than on the kind alone, and the caller supplies it.
pub fn client_message_for_execution_error_kind(kind: &ExecutionErrorKind) -> Option<&'static str> {
    match kind {
        ExecutionErrorKind::ConnectTimeout => Some("Upstream connection timed out"),
        ExecutionErrorKind::FirstByteTimeout => {
            Some("Upstream response timed out before the first byte")
        }
        ExecutionErrorKind::ReadTimeout => Some("Upstream response stream timed out"),
        ExecutionErrorKind::TlsError => Some("Upstream TLS connection failed"),
        ExecutionErrorKind::ProxyError => Some("Upstream proxy request failed"),
        ExecutionErrorKind::ProtocolError => Some(UPSTREAM_STREAM_FAILURE_MESSAGE),
        ExecutionErrorKind::Cancelled => Some("Request was cancelled"),
        ExecutionErrorKind::Internal => Some(EXECUTION_STREAM_FAILURE_MESSAGE),
        ExecutionErrorKind::Upstream4xx | ExecutionErrorKind::Upstream5xx => None,
    }
}

/// Failures the execution runtime reports by name rather than as an
/// `ExecutionErrorKind` value.
pub fn execution_runtime_failure_message(error_type: &str) -> Option<&'static str> {
    match error_type {
        "execution_runtime_stream_read_error" => Some(UPSTREAM_STREAM_FAILURE_MESSAGE),
        "execution_runtime_stream_frame_decode_error"
        | "execution_runtime_stream_chunk_decode_error" => {
            Some(EXECUTION_STREAM_PROTOCOL_FAILURE_MESSAGE)
        }
        "execution_runtime_sync_json_stream_bridge_error"
        | "execution_runtime_stream_rewrite_error"
        | "execution_runtime_stream_rewrite_flush_error" => {
            Some(EXECUTION_STREAM_PROCESSING_FAILURE_MESSAGE)
        }
        _ => None,
    }
}

/// Shared lookup by the `error_type` string that reaches the client. Falls back
/// to `None` for unknown names so each caller keeps its own generic text.
pub fn client_message_for_error_type(error_type: &str) -> Option<&'static str> {
    serde_json::from_value::<ExecutionErrorKind>(Value::String(error_type.to_string()))
        .ok()
        .as_ref()
        .and_then(client_message_for_execution_error_kind)
        .or_else(|| execution_runtime_failure_message(error_type))
}
