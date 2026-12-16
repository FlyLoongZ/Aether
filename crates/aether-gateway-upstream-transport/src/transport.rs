use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::io::Write;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex as StdMutex};
use std::time::{Duration, Instant};

use aether_contracts::{
    ExecutionPlan, ExecutionResponseBodyMode, ExecutionResponseObservation, ExecutionResult,
    ExecutionTelemetry, ProxySnapshot, ResolvedTransportProfile, ResponseBody,
    EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER, EXECUTION_REQUEST_HTTP1_ONLY_HEADER,
    EXECUTION_RESPONSE_BODY_MODE_HEADER, TRANSPORT_BACKEND_REQWEST_RUSTLS,
    TRANSPORT_HTTP_MODE_H2C_PRIOR_KNOWLEDGE, TRANSPORT_HTTP_MODE_HTTP1_ONLY,
};
use aether_http::{apply_http_client_config, is_private_or_reserved_ip, HttpClientConfig};
use aether_runtime::{MetricKind, MetricSample};
use axum::body::Bytes;
use base64::Engine as _;
use flate2::write::GzEncoder;
use flate2::Compression;
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::redirect::Policy;
use serde::Serialize;
use serde_json::json;
use serde_json::Value;
use sha2::Digest as _;
use thiserror::Error;

use aether_ai_formats::api::extract_provider_private_stream_error_body;
use aether_runtime_state::observe_gateway_stage_ms;

use crate::hooks::frontdoor_self_loop_guard_error;
use crate::hooks::upstream_target_gate_limit;
use crate::stream_read_timeout::resolve_stream_idle_timeout;

pub use aether_provider_transport::execution_pure::{
    apply_upstream_response_body_limit, effective_response_body_limit_bytes,
    execution_response_body_mode, execution_transport_header_value, header_map_to_string_map,
    is_hop_by_hop_header, json_value_fits_serialized_limit, maximum_base64_len_for_decoded_limit,
    non_stream_total_timeout_message, parse_execution_transport_bool,
    reqwest_urls_have_same_origin, resolve_stream_first_byte_timeout, response_body_is_json,
    sanitize_error_detail, sanitize_upstream_request_error_detail,
    stream_first_byte_timeout_message, transport_profile_h2c_prior_knowledge,
    transport_profile_http1_only, with_upstream_response_body_limit,
    EXECUTION_RESPONSE_BODY_LIMIT_HEADER,
};
// Unconditional re-exports: the gateway app's transport test tree imports these
// directly, and `cfg(test)` in a dependency crate is never active for the app's
// test build.
pub use aether_provider_transport::execution_pure::{
    resolve_stream_first_byte_timeout_for_request, DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
    MAX_SCOPED_RESPONSE_BODY_LIMIT_BYTES, MAX_UPSTREAM_ERROR_DETAIL_BYTES,
    MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
};

pub const MAX_SAFE_REDIRECTS: usize = 10;
const DEFAULT_NON_STREAM_TOTAL_TIMEOUT_MS: u64 = 300_000;
const DEFAULT_CODEX_COMPACT_TOTAL_TIMEOUT_MS: u64 = 1_200_000;
pub const DIRECT_REQWEST_H2_CLIENT_SHARDS_ENV: &str =
    "AETHER_GATEWAY_DIRECT_REQWEST_H2_CLIENT_SHARDS";
const DIRECT_REQWEST_CLIENT_SHARDS_ENV: &str = "AETHER_GATEWAY_DIRECT_REQWEST_CLIENT_SHARDS";
const DIRECT_REQWEST_H2_TARGET_STREAMS_PER_CLIENT_ENV: &str =
    "AETHER_GATEWAY_DIRECT_REQWEST_H2_TARGET_STREAMS_PER_CLIENT";
const DIRECT_REQWEST_HTTP1_TARGET_STREAMS_PER_CLIENT_ENV: &str =
    "AETHER_GATEWAY_DIRECT_REQWEST_HTTP1_TARGET_STREAMS_PER_CLIENT";
const DIRECT_REQWEST_STREAM_HTTP_MODE_ENV: &str = "AETHER_GATEWAY_DIRECT_REQWEST_STREAM_HTTP_MODE";
pub const DIRECT_REQWEST_CACHE_PER_ORIGIN_ENV: &str =
    "AETHER_GATEWAY_DIRECT_REQWEST_CACHE_PER_ORIGIN";
pub const DIRECT_REQWEST_SYNC_WARM_CLIENTS_ENV: &str =
    "AETHER_GATEWAY_DIRECT_REQWEST_SYNC_WARM_CLIENTS";
pub const DIRECT_REQWEST_PREWARM_SYNC_CLIENTS_ENV: &str =
    "AETHER_GATEWAY_DIRECT_REQWEST_PREWARM_SYNC_CLIENTS";
const DEFAULT_H2_TARGET_STREAMS_PER_CLIENT: usize = 8;
const DEFAULT_HTTP1_TARGET_STREAMS_PER_CLIENT: usize = 512;
pub const DEFAULT_DIRECT_REQWEST_SYNC_WARM_CLIENTS: usize = 4;
pub const MAX_DIRECT_REQWEST_SYNC_WARM_CLIENTS: usize = 16;
const MAX_DIRECT_REQWEST_H2_CLIENT_SHARDS: usize = 2048;
// One entry owns a few `reqwest::Client` pools, so its footprint is dominated
// by connection state rather than by the key. A budget over that estimate keeps
// this cache in the same unit as the rest of the gateway's caches instead of
// carrying a second, differently-shaped cap.
const DIRECT_REQWEST_CLIENT_ENTRY_ESTIMATED_BYTES: usize = 64 * 1024;
const DIRECT_REQWEST_CLIENT_CACHE_CAPACITY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DirectReqwestClientCacheKey {
    pub upstream_origin: Option<String>,
    pub pool_partition: Option<String>,
    pub connect_timeout_ms: Option<u64>,
    pub proxy_digest: Option<String>,
    pub follow_redirects: bool,
    pub http1_only: bool,
    pub transport_profile: Option<DirectReqwestTransportProfileCacheKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DirectReqwestTransportProfileCacheKey {
    profile_id: String,
    backend: String,
    http_mode: String,
    pool_scope: String,
    header_fingerprint: Option<String>,
    extra: Option<String>,
}

pub struct DirectReqwestClientCacheEntry {
    clients: Vec<reqwest::Client>,
    next: AtomicU64,
    /// Number of shards this entry is being warmed towards.
    pub target_len: usize,
    warming: bool,
    /// Cache clock stamp, used for LRU eviction.
    pub last_used: u64,
}

impl DirectReqwestClientCacheEntry {
    pub fn new(clients: Vec<reqwest::Client>, target_len: usize, warming: bool) -> Self {
        Self {
            clients,
            next: AtomicU64::new(0),
            target_len: target_len.max(1),
            warming,
            last_used: next_direct_reqwest_client_cache_clock(),
        }
    }

    fn select(&self) -> reqwest::Client {
        if self.clients.len() <= 1 {
            return self
                .clients
                .first()
                .expect("direct reqwest client cache entry should contain a client")
                .clone();
        }
        let index = self.next.fetch_add(1, Ordering::Relaxed) as usize % self.clients.len();
        self.clients[index].clone()
    }

    pub fn len(&self) -> usize {
        self.clients.len()
    }

    pub fn is_empty(&self) -> bool {
        self.clients.is_empty()
    }

    fn should_warm(&self) -> bool {
        self.clients.len() < self.target_len && !self.warming
    }

    fn touch(&mut self) {
        self.last_used = next_direct_reqwest_client_cache_clock();
    }
}

/// Direct `reqwest` stream HTTP mode selection (env-driven).
///
/// Public so the gateway app's transport test tree can reach it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectReqwestStreamHttpMode {
    Http1,
    Auto,
}

// Public so the gateway app's transport test tree can inspect the cache it warms.
pub static DIRECT_REQWEST_CLIENT_CACHE: LazyLock<
    StdMutex<HashMap<DirectReqwestClientCacheKey, DirectReqwestClientCacheEntry>>,
> = LazyLock::new(|| StdMutex::new(HashMap::new()));

static DIRECT_REQWEST_CLIENT_CACHE_CLOCK: AtomicU64 = AtomicU64::new(0);

static DIRECT_REQWEST_STREAM_HTTP_MODE: LazyLock<DirectReqwestStreamHttpMode> =
    LazyLock::new(|| {
        std::env::var(DIRECT_REQWEST_STREAM_HTTP_MODE_ENV)
            .ok()
            .map(|value| parse_direct_reqwest_stream_http_mode(&value))
            .unwrap_or(DirectReqwestStreamHttpMode::Http1)
    });

#[derive(Debug, Default)]
struct DirectReqwestClientCacheMetrics {
    hits: AtomicU64,
    misses: AtomicU64,
    builds: AtomicU64,
    warm_enqueues: AtomicU64,
    warm_skipped_total: AtomicU64,
    http1_selections: AtomicU64,
    h2c_selections: AtomicU64,
    auto_selections: AtomicU64,
    evictions: AtomicU64,
}

static DIRECT_REQWEST_CLIENT_CACHE_METRICS: LazyLock<DirectReqwestClientCacheMetrics> =
    LazyLock::new(DirectReqwestClientCacheMetrics::default);

// The bounded lookup and the `reqwest` trait implementation live in
// `aether-http` so every HTTP consumer resolves upstream names identically.
// Re-exported here because this module is the historical import path for
// upstream clients on both transports.
pub use aether_http::ExecutionSafeDnsResolver;

pub fn format_upstream_request_error(err: &reqwest::Error) -> String {
    let mut detail = aether_http::upstream_errors::upstream_error_summary(err);
    // The gateway is allowed to say *which* upstream it failed against, as long
    // as credentials and query strings are stripped first.
    if let Some(url) = err.url() {
        let (sanitized_detail, sanitized_url) =
            sanitize_upstream_request_error_detail(&detail, url.as_str());
        detail = sanitized_detail;
        detail.push_str(" [url=");
        detail.push_str(&sanitized_url);
        detail.push(']');
    }
    detail
}

/// Return a bounded diagnostic suitable for scheduler/usage records and
/// structured logs.  `ExecutionRuntimeTransportError` keeps rich dynamic
/// details for local control flow, but its `Display` implementation is also
/// used by older call sites that persist the message.  Route those boundaries
/// through the same URL/query/credential sanitizer as the custom `Debug`
/// implementation so a future error constructor cannot leak request secrets.
pub fn safe_transport_error_message(error: &ExecutionRuntimeTransportError) -> String {
    sanitize_error_detail(&error.to_string())
}

#[derive(Error)]
pub enum ExecutionRuntimeTransportError {
    #[error("request body must not contain both json_body and body_bytes_b64")]
    RequestBodyAmbiguous,
    #[error("request body base64 is invalid: {0}")]
    BodyDecode(base64::DecodeError),
    #[error("request body exceeds {limit_bytes} decoded bytes")]
    BodyTooLarge { limit_bytes: usize },
    #[error("request content-encoding is not supported: {}", sanitize_error_detail(.0))]
    UnsupportedContentEncoding(String),
    #[error("proxy execution is not supported")]
    ProxyUnsupported,
    #[error("invalid method: {}", sanitize_error_detail(&.0.to_string()))]
    InvalidMethod(#[from] http::method::InvalidMethod),
    #[error("invalid upstream header name: {}", sanitize_error_detail(.0))]
    InvalidHeaderName(String),
    #[error("invalid upstream header value for {}", sanitize_error_detail(.0))]
    InvalidHeaderValue(String),
    #[error("invalid proxy configuration")]
    InvalidProxy(#[source] reqwest::Error),
    #[error("unsupported transport profile backend: {}", sanitize_error_detail(.0))]
    UnsupportedTransportProfile(String),
    #[error("failed to encode request body")]
    BodyEncode(#[source] serde_json::Error),
    #[error("failed to build HTTP client")]
    ClientBuild(#[source] reqwest::Error),
    #[error("failed to execute upstream request: {}", sanitize_error_detail(.0))]
    UpstreamRequest(String),
    #[error("upstream response {phase} body exceeds {limit_bytes} bytes")]
    UpstreamResponseTooLarge {
        phase: UpstreamResponseBodyPhase,
        limit_bytes: usize,
    },
    #[error(
        "failed to decode upstream response body with content-encoding {}: {}",
        sanitize_error_detail(encoding),
        sanitize_error_detail(message)
    )]
    UpstreamResponseDecode { encoding: String, message: String },
    #[error("failed to compress request body: {}", sanitize_error_detail(.0))]
    BodyCompression(String),
    #[error("upstream response is not valid JSON: {0}")]
    InvalidJson(serde_json::Error),
}

// `reqwest::Error` retains the URL associated with a failed request.  Its
// derived `Debug` implementation therefore may include proxy credentials or
// query-string tokens.  This error is logged with structured `?error` fields
// in a few execution paths, so both `Debug` and `Display` must be safe if a
// caller accidentally crosses that boundary.  Dynamic details are passed
// through the same URL-aware, bounded sanitizer used by the upstream request
// formatters.
impl std::fmt::Debug for ExecutionRuntimeTransportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RequestBodyAmbiguous => formatter.write_str("RequestBodyAmbiguous"),
            Self::BodyDecode(error) => formatter
                .debug_tuple("BodyDecode")
                .field(&sanitize_error_detail(&error.to_string()))
                .finish(),
            Self::BodyTooLarge { limit_bytes } => formatter
                .debug_struct("BodyTooLarge")
                .field("limit_bytes", limit_bytes)
                .finish(),
            Self::UnsupportedContentEncoding(encoding) => formatter
                .debug_tuple("UnsupportedContentEncoding")
                .field(&sanitize_error_detail(encoding))
                .finish(),
            Self::ProxyUnsupported => formatter.write_str("ProxyUnsupported"),
            Self::InvalidMethod(error) => formatter
                .debug_tuple("InvalidMethod")
                .field(&sanitize_error_detail(&error.to_string()))
                .finish(),
            Self::InvalidHeaderName(name) => formatter
                .debug_tuple("InvalidHeaderName")
                .field(&sanitize_error_detail(name))
                .finish(),
            Self::InvalidHeaderValue(name) => formatter
                .debug_tuple("InvalidHeaderValue")
                .field(&sanitize_error_detail(name))
                .finish(),
            Self::InvalidProxy(error) => formatter
                .debug_tuple("InvalidProxy")
                .field(&format_upstream_request_error(error))
                .finish(),
            Self::UnsupportedTransportProfile(profile) => formatter
                .debug_tuple("UnsupportedTransportProfile")
                .field(&sanitize_error_detail(profile))
                .finish(),
            Self::BodyEncode(error) => formatter
                .debug_tuple("BodyEncode")
                .field(&sanitize_error_detail(&error.to_string()))
                .finish(),
            Self::ClientBuild(error) => formatter
                .debug_tuple("ClientBuild")
                .field(&format_upstream_request_error(error))
                .finish(),
            Self::UpstreamRequest(detail) => formatter
                .debug_tuple("UpstreamRequest")
                .field(&sanitize_error_detail(detail))
                .finish(),
            Self::UpstreamResponseTooLarge { phase, limit_bytes } => formatter
                .debug_struct("UpstreamResponseTooLarge")
                .field("phase", phase)
                .field("limit_bytes", limit_bytes)
                .finish(),
            Self::UpstreamResponseDecode { encoding, message } => formatter
                .debug_struct("UpstreamResponseDecode")
                .field("encoding", &sanitize_error_detail(encoding))
                .field("message", &sanitize_error_detail(message))
                .finish(),
            Self::BodyCompression(detail) => formatter
                .debug_tuple("BodyCompression")
                .field(&sanitize_error_detail(detail))
                .finish(),
            Self::InvalidJson(error) => formatter
                .debug_tuple("InvalidJson")
                .field(&sanitize_error_detail(&error.to_string()))
                .finish(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamResponseBodyPhase {
    Wire,
    Decoded,
}

impl std::fmt::Display for UpstreamResponseBodyPhase {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Wire => "wire",
            Self::Decoded => "decoded",
        })
    }
}

pub fn execution_plan_response_body_limit_bytes(plan: &ExecutionPlan) -> usize {
    effective_response_body_limit_bytes(
        execution_transport_header_value(&plan.headers, EXECUTION_RESPONSE_BODY_LIMIT_HEADER),
        aether_http::max_internal_buffered_body_bytes(),
    )
}

pub fn append_upstream_response_body_chunk(
    body: &mut Vec<u8>,
    chunk: &[u8],
) -> Result<(), ExecutionRuntimeTransportError> {
    append_upstream_response_body_chunk_with_limit(
        body,
        chunk,
        aether_http::max_internal_buffered_body_bytes(),
    )
}

pub fn append_upstream_response_body_chunk_with_limit(
    body: &mut Vec<u8>,
    chunk: &[u8],
    limit_bytes: usize,
) -> Result<(), ExecutionRuntimeTransportError> {
    if body.len() > limit_bytes || chunk.len() > limit_bytes.saturating_sub(body.len()) {
        return Err(ExecutionRuntimeTransportError::UpstreamResponseTooLarge {
            phase: UpstreamResponseBodyPhase::Wire,
            limit_bytes,
        });
    }
    body.extend_from_slice(chunk);
    Ok(())
}

/// Decode a body carried in an execution plan/result only after enforcing a
/// decoded-size bound.  Both representations are checked: the encoded check
/// prevents an attacker-controlled allocation, while the decoded check covers
/// padding and decoder edge cases.
pub fn decode_base64_body_with_limit(
    body_base64: &str,
    decoded_limit: usize,
) -> Result<Vec<u8>, ExecutionRuntimeTransportError> {
    aether_http::scoped_body_limit::decode_base64_body_with_limit(body_base64, decoded_limit)
        .map_err(|error| match error {
            aether_http::scoped_body_limit::ScopedBodyLimitError::TooLarge { limit_bytes } => {
                ExecutionRuntimeTransportError::BodyTooLarge { limit_bytes }
            }
            aether_http::scoped_body_limit::ScopedBodyLimitError::NotBase64(error) => {
                ExecutionRuntimeTransportError::BodyDecode(error)
            }
        })
}

/// Serialize a JSON body without allowing serde_json to grow an unbounded
/// temporary `Vec`.  The value itself is already owned by the execution plan;
/// this bound covers the wire representation that will be sent upstream.
pub fn serialize_json_body_with_limit(
    body: &Value,
    limit_bytes: usize,
) -> Result<Vec<u8>, ExecutionRuntimeTransportError> {
    serialize_serializable_with_limit(body, limit_bytes)
}

pub fn serialize_serializable_with_limit<T: Serialize>(
    value: &T,
    limit_bytes: usize,
) -> Result<Vec<u8>, ExecutionRuntimeTransportError> {
    let mut writer = LimitedJsonWriter::new(limit_bytes);
    match serde_json::to_writer(&mut writer, value) {
        Ok(()) => Ok(writer.bytes),
        Err(_error) if writer.exceeded => {
            Err(ExecutionRuntimeTransportError::BodyTooLarge { limit_bytes })
        }
        Err(error) => Err(ExecutionRuntimeTransportError::BodyEncode(error)),
    }
}

struct LimitedJsonWriter {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}

impl LimitedJsonWriter {
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(limit.min(16 * 1024)),
            limit,
            exceeded: false,
        }
    }
}

impl Write for LimitedJsonWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            self.exceeded = true;
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "json body exceeds configured limit",
            ));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct DirectSyncExecutionRuntime;

#[derive(Debug, Clone, Copy, Default)]
pub struct ExecutionTransportControls {
    pub follow_redirects: Option<bool>,
    pub http1_only: bool,
}

pub enum DirectUpstreamResponse {
    Reqwest(reqwest::Response),
}

pub fn direct_upstream_response_byte_stream(
    prefetched_body: VecDeque<Result<Bytes, String>>,
    response: DirectUpstreamResponse,
) -> futures_util::stream::BoxStream<'static, Result<Bytes, String>> {
    let response_stream = match response {
        DirectUpstreamResponse::Reqwest(response) => response
            .bytes_stream()
            .map(|item| item.map_err(|err| format_upstream_request_error(&err)))
            .boxed(),
    };
    let upstream = futures_util::stream::iter(prefetched_body).chain(response_stream);
    crate::stream_read_timeout::skip_empty_upstream_chunks(upstream).boxed()
}

/// A single in-process streaming execution.
///
/// The gateway-wide upstream-target admission permit is an app-owned type, so
/// the carrying field is generic.  The transport never reads it: the gateway
/// stores the permit here right after `DirectSyncExecutionRuntime::execute_stream`
/// returns and keeps it alive until the response body is handed to the client.
/// `P` defaults to `()` so transport-only callers (including the transport test
/// module) do not have to name a permit type.
pub struct DirectUpstreamStreamExecution<P = ()> {
    pub status_code: u16,
    pub headers: BTreeMap<String, String>,
    /// The upstream length is retained for stream classification only.  The
    /// hop-by-hop header itself remains filtered from the client-facing map.
    pub upstream_content_length: Option<u64>,
    pub provider_api_format: String,
    pub stream_summary_report_context: Value,
    pub prefetched_body: VecDeque<Result<Bytes, String>>,
    pub stream_precommit_committed: bool,
    pub response: DirectUpstreamResponse,
    pub started_at: Instant,
    pub response_observation: ExecutionResponseObservation,
    pub stream_first_byte_timeout: Option<Duration>,
    pub stream_idle_timeout: Option<Duration>,
    pub upstream_target_permit: Option<P>,
}

impl DirectUpstreamStreamExecution<()> {
    /// Attaches the gateway's upstream-target admission permit, retyping the
    /// carrier to `DirectUpstreamStreamExecution<P>`.
    ///
    /// This is a pure field move: the transport never reads the permit, it only
    /// keeps it alive until the response body has been handed to the client.
    /// Passing `None` omits the permit entirely.
    pub fn into_with_upstream_target_permit<P>(
        self,
        permit: Option<P>,
    ) -> DirectUpstreamStreamExecution<P> {
        DirectUpstreamStreamExecution {
            status_code: self.status_code,
            headers: self.headers,
            upstream_content_length: self.upstream_content_length,
            provider_api_format: self.provider_api_format,
            stream_summary_report_context: self.stream_summary_report_context,
            prefetched_body: self.prefetched_body,
            stream_precommit_committed: self.stream_precommit_committed,
            response: self.response,
            started_at: self.started_at,
            response_observation: self.response_observation,
            stream_first_byte_timeout: self.stream_first_byte_timeout,
            stream_idle_timeout: self.stream_idle_timeout,
            upstream_target_permit: permit,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DirectSyncResponseStarted {
    pub status_code: u16,
    pub ttfb_ms: u64,
    pub response_observation: ExecutionResponseObservation,
}

impl DirectSyncExecutionRuntime {
    pub const fn new() -> Self {
        Self
    }

    pub async fn execute_sync(
        &self,
        plan: &ExecutionPlan,
    ) -> Result<ExecutionResult, ExecutionRuntimeTransportError> {
        self.execute_sync_with_response_started(plan, |_| {}).await
    }

    pub async fn execute_sync_with_response_started<F>(
        &self,
        plan: &ExecutionPlan,
        on_response_started: F,
    ) -> Result<ExecutionResult, ExecutionRuntimeTransportError>
    where
        F: FnOnce(DirectSyncResponseStarted),
    {
        let body_bytes = build_request_body(plan)?;
        let response_body_limit_bytes = execution_plan_response_body_limit_bytes(plan);

        let started_at = Instant::now();
        let request_started_at_unix_ms = aether_contracts::unix_time::current_unix_ms();
        let request_order_id = uuid::Uuid::now_v7().to_string();
        with_non_stream_total_timeout(plan, async move {
            let response = send_request_inner(plan, body_bytes, false).await?;
            let ttfb_ms = started_at.elapsed().as_millis() as u64;
            let response_headers_observed_at_unix_ms =
                aether_contracts::unix_time::current_unix_ms();
            let status_code = response.status_code();
            let headers = response.headers();
            let response_observation = ExecutionResponseObservation {
                request_started_at_unix_ms,
                response_headers_observed_at_unix_ms,
                request_order_id,
            };
            on_response_started(DirectSyncResponseStarted {
                status_code,
                ttfb_ms,
                response_observation: response_observation.clone(),
            });
            let (body_bytes, stream_ttfb_ms) = response
                .bytes_with_stream_timeout(plan, started_at, response_body_limit_bytes)
                .await?;
            let decoded_body_bytes = decode_response_body_bytes_with_limit(
                &headers,
                &body_bytes,
                response_body_limit_bytes,
            )?;
            let elapsed_ms = started_at.elapsed().as_millis() as u64;
            let upstream_bytes = body_bytes.len() as u64;

            let body = build_execution_response_body(
                &headers,
                &body_bytes,
                decoded_body_bytes.as_ref(),
                plan.stream,
                execution_response_body_mode(plan),
            )?;

            Ok(ExecutionResult {
                request_id: plan.request_id.clone(),
                candidate_id: plan.candidate_id.clone(),
                status_code,
                headers,
                response_observation: Some(response_observation),
                body,
                telemetry: Some(ExecutionTelemetry {
                    ttfb_ms: stream_ttfb_ms.or(Some(ttfb_ms)),
                    elapsed_ms: Some(elapsed_ms),
                    upstream_bytes: Some(upstream_bytes),
                }),
                error: None,
            })
        })
        .await
    }

    /// Stream the response headers and an unread body stream.
    ///
    /// The returned execution carries no admission permit yet (`P = ()`); the
    /// gateway app attaches its own permit with
    /// [`DirectUpstreamStreamExecution::into_with_upstream_target_permit`].
    pub async fn execute_stream(
        &self,
        plan: &ExecutionPlan,
    ) -> Result<DirectUpstreamStreamExecution, ExecutionRuntimeTransportError> {
        let build_body_started_at = Instant::now();
        let body_bytes = build_request_body(plan)?;
        observe_gateway_stage_ms(
            "direct_build_body",
            build_body_started_at.elapsed().as_millis() as u64,
        );

        let started_at = Instant::now();
        let request_started_at_unix_ms = aether_contracts::unix_time::current_unix_ms();
        let request_order_id = uuid::Uuid::now_v7().to_string();
        let response = send_request(plan, body_bytes).await?;
        observe_gateway_stage_ms(
            "direct_send_headers",
            started_at.elapsed().as_millis() as u64,
        );
        let status_code = response.status_code();
        let upstream_content_length = response.content_length();
        let headers = response.headers();
        let response_headers_observed_at_unix_ms = aether_contracts::unix_time::current_unix_ms();

        let stream_summary_report_context = build_stream_summary_report_context(plan);

        Ok(DirectUpstreamStreamExecution {
            status_code,
            headers,
            upstream_content_length,
            provider_api_format: plan.provider_api_format.clone(),
            stream_summary_report_context,
            prefetched_body: VecDeque::new(),
            stream_precommit_committed: false,
            response: response.into_direct_upstream_response(),
            started_at,
            response_observation: ExecutionResponseObservation {
                request_started_at_unix_ms,
                response_headers_observed_at_unix_ms,
                request_order_id,
            },
            stream_first_byte_timeout: resolve_stream_first_byte_timeout(plan),
            stream_idle_timeout: resolve_stream_idle_timeout(plan),
            upstream_target_permit: None,
        })
    }
}

fn build_stream_summary_report_context(plan: &ExecutionPlan) -> Value {
    json!({
        "provider_api_format": plan.provider_api_format,
        "client_api_format": plan.client_api_format,
        "model": plan.model_name,
        "upstream_is_stream": plan.stream,
    })
}

pub async fn send_request(
    plan: &ExecutionPlan,
    body_bytes: Vec<u8>,
) -> Result<DirectHttpResponse, ExecutionRuntimeTransportError> {
    send_request_inner(plan, body_bytes, true).await
}

async fn send_request_inner(
    plan: &ExecutionPlan,
    body_bytes: Vec<u8>,
    apply_request_total_timeout: bool,
) -> Result<DirectHttpResponse, ExecutionRuntimeTransportError> {
    validate_execution_upstream_url(plan.url.as_str())?;
    // Read the injected detector on every request: the gateway app installs the
    // frontdoor port at runtime (`set_gateway_frontdoor_app_port`) after this
    // crate is first used, so caching the answer would pin it to `None`.
    if let Some(detail) = frontdoor_self_loop_guard_error(plan.url.as_str()) {
        return Err(ExecutionRuntimeTransportError::UpstreamRequest(detail));
    }

    let prepare_started_at = Instant::now();
    let method = plan.method.parse::<reqwest::Method>()?;
    let transport_controls = resolve_execution_transport_controls(&plan.headers);
    let headers = build_request_headers(
        &plan.headers,
        plan.content_encoding.as_deref(),
        plan.body.body_bytes_b64.is_some(),
    )?;
    let total_timeout = if apply_request_total_timeout {
        resolve_non_stream_total_timeout(plan)
    } else {
        None
    };
    let stream_first_byte_timeout = resolve_stream_first_byte_timeout(plan);
    observe_gateway_stage_ms(
        "direct_request_prepare",
        prepare_started_at.elapsed().as_millis() as u64,
    );

    let direct_transport_controls =
        direct_reqwest_effective_transport_controls(plan, transport_controls);

    let client_select_started_at = Instant::now();
    let client = build_client(
        &plan.url,
        &plan.key_id,
        plan.timeouts.as_ref(),
        plan.proxy.as_ref(),
        plan.transport_profile.as_ref(),
        direct_transport_controls,
    )?;
    observe_gateway_stage_ms(
        "direct_reqwest_client_select",
        client_select_started_at.elapsed().as_millis() as u64,
    );
    let request_build_started_at = Instant::now();
    let mut request = client.request(method, &plan.url);
    request = request.headers(headers).body(body_bytes);
    if let Some(timeout) = total_timeout {
        request = request.timeout(timeout);
    }
    observe_gateway_stage_ms(
        "direct_reqwest_request_build",
        request_build_started_at.elapsed().as_millis() as u64,
    );
    send_reqwest_request(request, stream_first_byte_timeout)
        .await
        .map(DirectHttpResponse::Reqwest)
}

pub enum DirectHttpResponse {
    Reqwest(reqwest::Response),
}

impl DirectHttpResponse {
    pub fn status_code(&self) -> u16 {
        match self {
            DirectHttpResponse::Reqwest(response) => response.status().as_u16(),
        }
    }

    pub fn headers(&self) -> BTreeMap<String, String> {
        match self {
            DirectHttpResponse::Reqwest(response) => collect_response_headers(response.headers()),
        }
    }

    pub fn content_length(&self) -> Option<u64> {
        let value = match self {
            DirectHttpResponse::Reqwest(response) => response.headers().get("content-length"),
        }?;
        value.to_str().ok()?.trim().parse::<u64>().ok()
    }

    pub async fn bytes_with_limit(
        self,
        response_body_limit_bytes: usize,
    ) -> Result<Bytes, ExecutionRuntimeTransportError> {
        let started_at = Instant::now();
        match self {
            DirectHttpResponse::Reqwest(response) => {
                collect_reqwest_stream_body(response, started_at, None, response_body_limit_bytes)
                    .await
                    .map(|(body, _)| body)
            }
        }
    }

    async fn bytes_with_stream_timeout(
        self,
        plan: &ExecutionPlan,
        started_at: Instant,
        response_body_limit_bytes: usize,
    ) -> Result<(Bytes, Option<u64>), ExecutionRuntimeTransportError> {
        if !plan.stream {
            return self
                .bytes_with_limit(response_body_limit_bytes)
                .await
                .map(|bytes| (bytes, None));
        }

        let first_byte_timeout = resolve_stream_first_byte_timeout(plan);
        match self {
            DirectHttpResponse::Reqwest(response) => {
                collect_reqwest_stream_body(
                    response,
                    started_at,
                    first_byte_timeout,
                    response_body_limit_bytes,
                )
                .await
            }
        }
    }

    fn into_direct_upstream_response(self) -> DirectUpstreamResponse {
        match self {
            DirectHttpResponse::Reqwest(response) => DirectUpstreamResponse::Reqwest(response),
        }
    }
}

async fn await_stream_body_first_item<T, F>(
    future: F,
    started_at: Instant,
    timeout: Option<Duration>,
) -> Result<T, ExecutionRuntimeTransportError>
where
    F: Future<Output = T>,
{
    let Some(timeout) = timeout else {
        return Ok(future.await);
    };
    let Some(remaining) = timeout.checked_sub(started_at.elapsed()) else {
        return Err(ExecutionRuntimeTransportError::UpstreamRequest(
            stream_first_byte_timeout_message(timeout),
        ));
    };
    if remaining.is_zero() {
        return Err(ExecutionRuntimeTransportError::UpstreamRequest(
            stream_first_byte_timeout_message(timeout),
        ));
    }
    tokio::time::timeout(remaining, future).await.map_err(|_| {
        ExecutionRuntimeTransportError::UpstreamRequest(stream_first_byte_timeout_message(timeout))
    })
}

async fn collect_reqwest_stream_body(
    response: reqwest::Response,
    started_at: Instant,
    first_byte_timeout: Option<Duration>,
    response_body_limit_bytes: usize,
) -> Result<(Bytes, Option<u64>), ExecutionRuntimeTransportError> {
    let mut stream = response.bytes_stream();
    let mut body_bytes = Vec::new();
    let mut first_byte_ms = None;

    loop {
        let item = if first_byte_ms.is_none() {
            await_stream_body_first_item(stream.next(), started_at, first_byte_timeout).await?
        } else {
            stream.next().await
        };
        let Some(item) = item else {
            break;
        };
        let chunk = item.map_err(|err| {
            ExecutionRuntimeTransportError::UpstreamRequest(format_upstream_request_error(&err))
        })?;
        if first_byte_ms.is_none() && !chunk.is_empty() {
            first_byte_ms = Some(started_at.elapsed().as_millis() as u64);
        }
        append_upstream_response_body_chunk_with_limit(
            &mut body_bytes,
            &chunk,
            response_body_limit_bytes,
        )?;
    }

    Ok((Bytes::from(body_bytes), first_byte_ms))
}

pub fn build_request_body(plan: &ExecutionPlan) -> Result<Vec<u8>, ExecutionRuntimeTransportError> {
    if plan.body.json_body.is_some() && plan.body.body_bytes_b64.is_some() {
        return Err(ExecutionRuntimeTransportError::RequestBodyAmbiguous);
    }
    let body_limit = aether_http::max_internal_buffered_body_bytes();
    let mut body_bytes = if let Some(json_body) = plan.body.json_body.as_ref() {
        serialize_json_body_with_limit(json_body, body_limit)?
    } else if let Some(body_b64) = plan.body.body_bytes_b64.as_deref() {
        decode_base64_body_with_limit(body_b64, body_limit)?
    } else {
        Vec::new()
    };

    if plan.body.json_body.is_some() {
        body_bytes = match normalize_content_encoding(plan.content_encoding.as_deref()).as_deref() {
            Some("gzip") => gzip_bytes(&body_bytes)?,
            Some("zstd") => zstd_bytes(&body_bytes)?,
            _ => body_bytes,
        };
    }

    Ok(body_bytes)
}

fn normalize_content_encoding(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_lowercase())
}

fn gzip_bytes(body_bytes: &[u8]) -> Result<Vec<u8>, ExecutionRuntimeTransportError> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(body_bytes)
        .map_err(|err| ExecutionRuntimeTransportError::BodyCompression(err.to_string()))?;
    encoder
        .finish()
        .map_err(|err| ExecutionRuntimeTransportError::BodyCompression(err.to_string()))
}

fn zstd_bytes(body_bytes: &[u8]) -> Result<Vec<u8>, ExecutionRuntimeTransportError> {
    zstd::stream::encode_all(std::io::Cursor::new(body_bytes), 3)
        .map_err(|err| ExecutionRuntimeTransportError::BodyCompression(err.to_string()))
}

pub fn resolve_non_stream_total_timeout_for_request(
    is_stream: bool,
    provider_api_format: &str,
    timeouts: Option<&aether_contracts::ExecutionTimeouts>,
) -> Option<Duration> {
    if is_stream {
        return None;
    }
    let default_timeout_ms =
        if aether_ai_formats::api::is_openai_responses_compact_format(provider_api_format) {
            DEFAULT_CODEX_COMPACT_TOTAL_TIMEOUT_MS
        } else {
            DEFAULT_NON_STREAM_TOTAL_TIMEOUT_MS
        };
    let timeout_ms = timeouts
        .and_then(|timeouts| timeouts.total_ms)
        .unwrap_or(default_timeout_ms);
    Some(Duration::from_millis(timeout_ms.max(1)))
}

// Public so the gateway app's transport test tree (which stayed in the app)
// can reach it through the shim module.
pub fn resolve_non_stream_total_timeout(plan: &ExecutionPlan) -> Option<Duration> {
    resolve_non_stream_total_timeout_for_request(
        plan.stream,
        &plan.provider_api_format,
        plan.timeouts.as_ref(),
    )
}

pub async fn with_non_stream_total_timeout<T, F>(
    plan: &ExecutionPlan,
    future: F,
) -> Result<T, ExecutionRuntimeTransportError>
where
    F: Future<Output = Result<T, ExecutionRuntimeTransportError>>,
{
    let Some(timeout) = resolve_non_stream_total_timeout(plan) else {
        return future.await;
    };

    match tokio::time::timeout(timeout, future).await {
        Ok(result) => result,
        Err(_) => Err(ExecutionRuntimeTransportError::UpstreamRequest(
            non_stream_total_timeout_message(timeout),
        )),
    }
}

async fn send_reqwest_request(
    request: reqwest::RequestBuilder,
    stream_first_byte_timeout: Option<Duration>,
) -> Result<reqwest::Response, ExecutionRuntimeTransportError> {
    let started_at = Instant::now();
    if let Some(timeout) = stream_first_byte_timeout {
        return match tokio::time::timeout(timeout, request.send()).await {
            Ok(Ok(response)) => {
                observe_gateway_stage_ms(
                    "direct_reqwest_request_send",
                    started_at.elapsed().as_millis() as u64,
                );
                Ok(response)
            }
            Ok(Err(error)) => Err(ExecutionRuntimeTransportError::UpstreamRequest(
                format_upstream_request_error(&error),
            )),
            Err(_) => Err(ExecutionRuntimeTransportError::UpstreamRequest(
                stream_first_byte_timeout_message(timeout),
            )),
        };
    }

    let response = request.send().await.map_err(|err| {
        ExecutionRuntimeTransportError::UpstreamRequest(format_upstream_request_error(&err))
    })?;
    observe_gateway_stage_ms(
        "direct_reqwest_request_send",
        started_at.elapsed().as_millis() as u64,
    );
    Ok(response)
}

// Public so the gateway app's transport test tree can reach it.
pub fn build_client(
    request_url: &str,
    key_id: &str,
    timeouts: Option<&aether_contracts::ExecutionTimeouts>,
    proxy: Option<&ProxySnapshot>,
    transport_profile: Option<&ResolvedTransportProfile>,
    transport_controls: ExecutionTransportControls,
) -> Result<reqwest::Client, ExecutionRuntimeTransportError> {
    validate_reqwest_transport_profile(transport_profile)?;
    let resolved_proxy_url = resolve_proxy_url(proxy)?;
    let cache_key = direct_reqwest_client_cache_key(
        request_url,
        key_id,
        timeouts,
        resolved_proxy_url.clone(),
        transport_profile,
        transport_controls,
    );
    cached_direct_reqwest_client(cache_key, resolved_proxy_url)
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_effective_transport_controls(
    plan: &ExecutionPlan,
    mut transport_controls: ExecutionTransportControls,
) -> ExecutionTransportControls {
    if transport_controls.http1_only || !plan.stream {
        return transport_controls;
    }
    if transport_profile_h2c_prior_knowledge(plan.transport_profile.as_ref()) {
        return transport_controls;
    }
    if direct_reqwest_stream_http_mode() == DirectReqwestStreamHttpMode::Http1 {
        transport_controls.http1_only = true;
    }
    transport_controls
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_stream_http_mode() -> DirectReqwestStreamHttpMode {
    *DIRECT_REQWEST_STREAM_HTTP_MODE
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn parse_direct_reqwest_stream_http_mode(value: &str) -> DirectReqwestStreamHttpMode {
    match value.trim().to_ascii_lowercase().as_str() {
        "auto" | "profile" | "provider" => DirectReqwestStreamHttpMode::Auto,
        _ => DirectReqwestStreamHttpMode::Http1,
    }
}

pub fn prewarm_direct_reqwest_client_cache_for_plan(plan: &ExecutionPlan) {
    match try_prewarm_direct_reqwest_client_cache_for_plan(plan) {
        Ok(true) => {}
        Ok(false) => {}
        Err(err) => {
            tracing::debug!(
                error = %sanitize_error_detail(&err.to_string()),
                request_id = %plan.request_id,
                candidate_id = ?plan.candidate_id,
                provider_id = %plan.provider_id,
                endpoint_id = %plan.endpoint_id,
                key_partition = ?direct_reqwest_pool_partition(
                    plan.transport_profile.as_ref(),
                    &plan.key_id,
                ),
                "gateway direct reqwest client prewarm skipped"
            );
        }
    }
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn try_prewarm_direct_reqwest_client_cache_for_plan(
    plan: &ExecutionPlan,
) -> Result<bool, ExecutionRuntimeTransportError> {
    let transport_controls = direct_reqwest_effective_transport_controls(
        plan,
        resolve_execution_transport_controls(&plan.headers),
    );
    validate_reqwest_transport_profile(plan.transport_profile.as_ref())?;
    let resolved_proxy_url = resolve_proxy_url(plan.proxy.as_ref())?;
    let cache_key = direct_reqwest_client_cache_key(
        &plan.url,
        &plan.key_id,
        plan.timeouts.as_ref(),
        resolved_proxy_url.clone(),
        plan.transport_profile.as_ref(),
        transport_controls,
    );
    prewarm_direct_reqwest_client_cache(cache_key, resolved_proxy_url)?;
    Ok(true)
}

fn prewarm_direct_reqwest_client_cache(
    cache_key: DirectReqwestClientCacheKey,
    proxy_url: Option<String>,
) -> Result<(), ExecutionRuntimeTransportError> {
    validate_direct_reqwest_proxy_material(&cache_key, proxy_url.as_deref())?;
    let mut warm_after_unlock = None;
    let cache_lock_started_at = Instant::now();
    if let Ok(mut cache) = DIRECT_REQWEST_CLIENT_CACHE.lock() {
        observe_gateway_stage_ms(
            "direct_reqwest_client_cache_lock",
            cache_lock_started_at.elapsed().as_millis() as u64,
        );
        if let Some(entry) = cache.get_mut(&cache_key) {
            entry.touch();
            if entry.should_warm() {
                entry.warming = true;
                warm_after_unlock = Some((
                    cache_key.clone(),
                    proxy_url.clone(),
                    entry.len(),
                    entry.target_len,
                ));
            }
            drop(cache);
            if let Some((cache_key, proxy_url, existing_len, target_len)) = warm_after_unlock {
                let spawned = spawn_direct_reqwest_client_cache_warm(
                    cache_key.clone(),
                    proxy_url,
                    existing_len,
                    target_len,
                );
                if !spawned {
                    mark_direct_reqwest_client_cache_not_warming(&cache_key);
                }
            }
            return Ok(());
        }

        let target_len = direct_reqwest_client_shard_count(&cache_key);
        let initial_len = direct_reqwest_prewarm_client_shard_count(target_len);
        let mut clients = Vec::with_capacity(initial_len);
        for _ in 0..initial_len {
            clients.push(build_direct_reqwest_client_from_cache_key(
                &cache_key,
                proxy_url.as_deref(),
            )?);
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .builds
                .fetch_add(1, Ordering::Relaxed);
        }
        let entry =
            DirectReqwestClientCacheEntry::new(clients, target_len, target_len > initial_len);
        let warm_key = (target_len > initial_len).then(|| cache_key.clone());
        evict_direct_reqwest_client_cache_for_insert(
            &mut cache,
            &cache_key,
            direct_reqwest_client_cache_max_entries(),
        );
        cache.insert(cache_key, entry);
        if let Some(warm_key) = warm_key {
            warm_after_unlock = Some((warm_key, proxy_url, initial_len, target_len));
        }
        drop(cache);
        if let Some((cache_key, proxy_url, existing_len, target_len)) = warm_after_unlock {
            let spawned = spawn_direct_reqwest_client_cache_warm(
                cache_key.clone(),
                proxy_url,
                existing_len,
                target_len,
            );
            if !spawned {
                mark_direct_reqwest_client_cache_not_warming(&cache_key);
            }
        }
    } else {
        observe_gateway_stage_ms(
            "direct_reqwest_client_cache_lock",
            cache_lock_started_at.elapsed().as_millis() as u64,
        );
    }
    Ok(())
}

fn cached_direct_reqwest_client(
    cache_key: DirectReqwestClientCacheKey,
    proxy_url: Option<String>,
) -> Result<reqwest::Client, ExecutionRuntimeTransportError> {
    validate_direct_reqwest_proxy_material(&cache_key, proxy_url.as_deref())?;
    let mut warm_after_unlock = None;
    let cache_lock_started_at = Instant::now();
    if let Ok(mut cache) = DIRECT_REQWEST_CLIENT_CACHE.lock() {
        observe_gateway_stage_ms(
            "direct_reqwest_client_cache_lock",
            cache_lock_started_at.elapsed().as_millis() as u64,
        );
        if let Some(entry) = cache.get_mut(&cache_key) {
            entry.touch();
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .hits
                .fetch_add(1, Ordering::Relaxed);
            record_direct_reqwest_client_protocol_selection(&cache_key);
            let client = entry.select();
            if entry.should_warm() {
                entry.warming = true;
                warm_after_unlock = Some((
                    cache_key.clone(),
                    proxy_url.clone(),
                    entry.len(),
                    entry.target_len,
                ));
            }
            drop(cache);
            if let Some((cache_key, proxy_url, existing_len, target_len)) = warm_after_unlock {
                let spawned = spawn_direct_reqwest_client_cache_warm(
                    cache_key.clone(),
                    proxy_url,
                    existing_len,
                    target_len,
                );
                if !spawned {
                    mark_direct_reqwest_client_cache_not_warming(&cache_key);
                }
            }
            return Ok(client);
        }
        DIRECT_REQWEST_CLIENT_CACHE_METRICS
            .misses
            .fetch_add(1, Ordering::Relaxed);
        let target_len = direct_reqwest_client_shard_count(&cache_key);
        let initial_len = direct_reqwest_initial_client_shard_count(target_len);
        let mut clients = Vec::with_capacity(initial_len);
        for _ in 0..initial_len {
            clients.push(build_direct_reqwest_client_from_cache_key(
                &cache_key,
                proxy_url.as_deref(),
            )?);
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .builds
                .fetch_add(1, Ordering::Relaxed);
        }
        let entry =
            DirectReqwestClientCacheEntry::new(clients, target_len, target_len > initial_len);
        record_direct_reqwest_client_protocol_selection(&cache_key);
        let client = entry.select();
        let warm_key = (target_len > initial_len).then(|| cache_key.clone());
        evict_direct_reqwest_client_cache_for_insert(
            &mut cache,
            &cache_key,
            direct_reqwest_client_cache_max_entries(),
        );
        cache.insert(cache_key, entry);
        if let Some(warm_key) = warm_key {
            warm_after_unlock = Some((warm_key, proxy_url, initial_len, target_len));
        }
        drop(cache);
        if let Some((cache_key, proxy_url, existing_len, target_len)) = warm_after_unlock {
            let spawned = spawn_direct_reqwest_client_cache_warm(
                cache_key.clone(),
                proxy_url,
                existing_len,
                target_len,
            );
            if !spawned {
                mark_direct_reqwest_client_cache_not_warming(&cache_key);
            }
        }
        return Ok(client);
    }

    observe_gateway_stage_ms(
        "direct_reqwest_client_cache_lock",
        cache_lock_started_at.elapsed().as_millis() as u64,
    );
    DIRECT_REQWEST_CLIENT_CACHE_METRICS
        .misses
        .fetch_add(1, Ordering::Relaxed);
    record_direct_reqwest_client_protocol_selection(&cache_key);
    let client = build_direct_reqwest_client_from_cache_key(&cache_key, proxy_url.as_deref())?;
    DIRECT_REQWEST_CLIENT_CACHE_METRICS
        .builds
        .fetch_add(1, Ordering::Relaxed);
    Ok(client)
}

fn spawn_direct_reqwest_client_cache_warm(
    cache_key: DirectReqwestClientCacheKey,
    proxy_url: Option<String>,
    existing_len: usize,
    target_len: usize,
) -> bool {
    if target_len <= existing_len {
        DIRECT_REQWEST_CLIENT_CACHE_METRICS
            .warm_skipped_total
            .fetch_add(1, Ordering::Relaxed);
        return false;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        DIRECT_REQWEST_CLIENT_CACHE_METRICS
            .warm_skipped_total
            .fetch_add(1, Ordering::Relaxed);
        return false;
    };
    DIRECT_REQWEST_CLIENT_CACHE_METRICS
        .warm_enqueues
        .fetch_add(1, Ordering::Relaxed);
    let enqueue_started_at = Instant::now();
    handle.spawn_blocking(move || {
        for _ in existing_len..target_len {
            match build_direct_reqwest_client_from_cache_key(&cache_key, proxy_url.as_deref()) {
                Ok(client) => {
                    DIRECT_REQWEST_CLIENT_CACHE_METRICS
                        .builds
                        .fetch_add(1, Ordering::Relaxed);
                    let Ok(mut cache) = DIRECT_REQWEST_CLIENT_CACHE.lock() else {
                        return;
                    };
                    let Some(entry) = cache.get_mut(&cache_key) else {
                        return;
                    };
                    if entry.clients.len() >= entry.target_len {
                        entry.warming = false;
                        return;
                    }
                    entry.clients.push(client);
                    if entry.clients.len() >= entry.target_len {
                        entry.warming = false;
                        return;
                    }
                }
                Err(err) => {
                    tracing::debug!(
                        error = %sanitize_error_detail(&err.to_string()),
                        "gateway direct reqwest client cache warm failed"
                    );
                    mark_direct_reqwest_client_cache_not_warming(&cache_key);
                    break;
                }
            }
        }

        let Ok(mut cache) = DIRECT_REQWEST_CLIENT_CACHE.lock() else {
            return;
        };
        let Some(entry) = cache.get_mut(&cache_key) else {
            return;
        };
        entry.warming = false;
    });
    observe_gateway_stage_ms(
        "direct_reqwest_client_cache_warm_enqueue",
        enqueue_started_at.elapsed().as_millis() as u64,
    );
    true
}

fn mark_direct_reqwest_client_cache_not_warming(cache_key: &DirectReqwestClientCacheKey) {
    if let Ok(mut cache) = DIRECT_REQWEST_CLIENT_CACHE.lock() {
        if let Some(entry) = cache.get_mut(cache_key) {
            entry.warming = false;
        }
    }
}

fn next_direct_reqwest_client_cache_clock() -> u64 {
    DIRECT_REQWEST_CLIENT_CACHE_CLOCK
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
}

fn direct_reqwest_client_cache_max_entries() -> usize {
    (DIRECT_REQWEST_CLIENT_CACHE_CAPACITY_BYTES / DIRECT_REQWEST_CLIENT_ENTRY_ESTIMATED_BYTES)
        .max(1)
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn evict_direct_reqwest_client_cache_for_insert(
    cache: &mut HashMap<DirectReqwestClientCacheKey, DirectReqwestClientCacheEntry>,
    incoming: &DirectReqwestClientCacheKey,
    max_entries: usize,
) {
    if cache.contains_key(incoming) {
        return;
    }
    while cache.len() >= max_entries {
        let Some(oldest_key) = cache
            .iter()
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(key, _)| key.clone())
        else {
            break;
        };
        cache.remove(&oldest_key);
        DIRECT_REQWEST_CLIENT_CACHE_METRICS
            .evictions
            .fetch_add(1, Ordering::Relaxed);
    }
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_client_cache_key(
    request_url: &str,
    key_id: &str,
    timeouts: Option<&aether_contracts::ExecutionTimeouts>,
    proxy_url: Option<String>,
    transport_profile: Option<&ResolvedTransportProfile>,
    transport_controls: ExecutionTransportControls,
) -> DirectReqwestClientCacheKey {
    DirectReqwestClientCacheKey {
        upstream_origin: direct_reqwest_cache_per_origin()
            .then(|| direct_reqwest_upstream_origin(request_url))
            .flatten(),
        pool_partition: direct_reqwest_pool_partition(transport_profile, key_id),
        connect_timeout_ms: timeouts.and_then(|timeouts| timeouts.connect_ms),
        proxy_digest: proxy_url.map(|proxy_url| direct_reqwest_proxy_digest(&proxy_url)),
        follow_redirects: transport_controls.follow_redirects == Some(true),
        http1_only: transport_controls.http1_only,
        transport_profile: transport_profile.map(direct_reqwest_transport_profile_cache_key),
    }
}

fn direct_reqwest_proxy_digest(proxy_url: &str) -> String {
    hex::encode(sha2::Sha256::digest(proxy_url.as_bytes()))
}

fn validate_direct_reqwest_proxy_material(
    cache_key: &DirectReqwestClientCacheKey,
    proxy_url: Option<&str>,
) -> Result<(), ExecutionRuntimeTransportError> {
    if cache_key.proxy_digest.as_deref() == proxy_url.map(direct_reqwest_proxy_digest).as_deref() {
        Ok(())
    } else {
        Err(ExecutionRuntimeTransportError::ProxyUnsupported)
    }
}

fn direct_reqwest_pool_partition(
    transport_profile: Option<&ResolvedTransportProfile>,
    key_id: &str,
) -> Option<String> {
    let key_id = key_id.trim();
    transport_profile
        .filter(|profile| profile.pool_scope.trim().eq_ignore_ascii_case("key"))
        .filter(|_| !key_id.is_empty())
        .map(|_| hex::encode(sha2::Sha256::digest(key_id.as_bytes())))
}

fn direct_reqwest_cache_per_origin() -> bool {
    std::env::var(DIRECT_REQWEST_CACHE_PER_ORIGIN_ENV)
        .ok()
        .is_some_and(|value| matches_truthy_env_value(value.trim()))
}

fn matches_truthy_env_value(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_upstream_origin(request_url: &str) -> Option<String> {
    let url = reqwest::Url::parse(request_url).ok()?;
    let scheme = url.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = url.host_str()?;
    let port = url.port_or_known_default()?;
    let authority_host = match url.host() {
        Some(url::Host::Ipv6(_)) if !host.starts_with('[') => format!("[{host}]"),
        _ => host.to_string(),
    };
    Some(format!("{scheme}://{authority_host}:{port}"))
}

fn direct_reqwest_transport_profile_cache_key(
    profile: &ResolvedTransportProfile,
) -> DirectReqwestTransportProfileCacheKey {
    DirectReqwestTransportProfileCacheKey {
        profile_id: profile.profile_id.trim().to_string(),
        backend: profile.backend.trim().to_ascii_lowercase(),
        http_mode: profile.http_mode.trim().to_ascii_lowercase(),
        pool_scope: profile.pool_scope.trim().to_ascii_lowercase(),
        header_fingerprint: stable_json_cache_key(profile.header_fingerprint.as_ref()),
        extra: stable_json_cache_key(profile.extra.as_ref()),
    }
}

fn stable_json_cache_key(value: Option<&Value>) -> Option<String> {
    value.and_then(|value| serde_json::to_string(value).ok())
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_client_shard_count(cache_key: &DirectReqwestClientCacheKey) -> usize {
    if let Some(shards) = env_positive_usize(DIRECT_REQWEST_CLIENT_SHARDS_ENV) {
        return shards.clamp(1, MAX_DIRECT_REQWEST_H2_CLIENT_SHARDS);
    }
    let target_gate_limit = upstream_target_gate_limit();
    if !direct_reqwest_client_cache_key_uses_http2(cache_key) {
        return direct_reqwest_client_shards_from_config(
            None,
            target_gate_limit,
            env_positive_usize(DIRECT_REQWEST_HTTP1_TARGET_STREAMS_PER_CLIENT_ENV)
                .unwrap_or(DEFAULT_HTTP1_TARGET_STREAMS_PER_CLIENT),
        );
    }
    direct_reqwest_h2_client_shards_from_config(
        env_positive_usize(DIRECT_REQWEST_H2_CLIENT_SHARDS_ENV),
        target_gate_limit,
        env_positive_usize(DIRECT_REQWEST_H2_TARGET_STREAMS_PER_CLIENT_ENV)
            .unwrap_or(DEFAULT_H2_TARGET_STREAMS_PER_CLIENT),
    )
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_client_cache_key_uses_http2(cache_key: &DirectReqwestClientCacheKey) -> bool {
    if cache_key.http1_only {
        return false;
    }
    direct_reqwest_client_cache_key_uses_h2c_prior_knowledge(cache_key)
}

fn direct_reqwest_client_cache_key_uses_h2c_prior_knowledge(
    cache_key: &DirectReqwestClientCacheKey,
) -> bool {
    cache_key
        .transport_profile
        .as_ref()
        .is_some_and(|profile| profile.http_mode == TRANSPORT_HTTP_MODE_H2C_PRIOR_KNOWLEDGE)
}

fn record_direct_reqwest_client_protocol_selection(cache_key: &DirectReqwestClientCacheKey) {
    if cache_key.http1_only {
        DIRECT_REQWEST_CLIENT_CACHE_METRICS
            .http1_selections
            .fetch_add(1, Ordering::Relaxed);
        return;
    }
    if direct_reqwest_client_cache_key_uses_h2c_prior_knowledge(cache_key) {
        DIRECT_REQWEST_CLIENT_CACHE_METRICS
            .h2c_selections
            .fetch_add(1, Ordering::Relaxed);
        return;
    }
    DIRECT_REQWEST_CLIENT_CACHE_METRICS
        .auto_selections
        .fetch_add(1, Ordering::Relaxed);
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_h2_client_shards_from_config(
    explicit_shards: Option<usize>,
    target_gate_limit: usize,
    target_streams_per_client: usize,
) -> usize {
    direct_reqwest_client_shards_from_config(
        explicit_shards,
        target_gate_limit,
        target_streams_per_client,
    )
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_client_shards_from_config(
    explicit_shards: Option<usize>,
    target_gate_limit: usize,
    target_streams_per_client: usize,
) -> usize {
    if let Some(shards) = explicit_shards {
        return shards.clamp(1, MAX_DIRECT_REQWEST_H2_CLIENT_SHARDS);
    }
    let streams_per_client = target_streams_per_client.max(1);
    target_gate_limit
        .max(1)
        .div_ceil(streams_per_client)
        .clamp(1, MAX_DIRECT_REQWEST_H2_CLIENT_SHARDS)
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_initial_client_shard_count(target_len: usize) -> usize {
    env_positive_usize(DIRECT_REQWEST_SYNC_WARM_CLIENTS_ENV)
        .unwrap_or(DEFAULT_DIRECT_REQWEST_SYNC_WARM_CLIENTS)
        .clamp(1, target_len.clamp(1, MAX_DIRECT_REQWEST_SYNC_WARM_CLIENTS))
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn direct_reqwest_prewarm_client_shard_count(target_len: usize) -> usize {
    let request_path_cap = direct_reqwest_initial_client_shard_count(target_len);
    env_positive_usize(DIRECT_REQWEST_PREWARM_SYNC_CLIENTS_ENV)
        .unwrap_or(request_path_cap)
        .clamp(1, target_len.max(1).min(request_path_cap))
}

fn env_positive_usize(name: &str) -> Option<usize> {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|value| *value > 0)
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn build_direct_reqwest_client_from_cache_key(
    cache_key: &DirectReqwestClientCacheKey,
    proxy_url: Option<&str>,
) -> Result<reqwest::Client, ExecutionRuntimeTransportError> {
    validate_direct_reqwest_proxy_material(cache_key, proxy_url)?;
    if let Some(proxy_url) = proxy_url {
        validate_execution_proxy_url(proxy_url)?;
    }
    let mut builder = reqwest::Client::builder().no_proxy();
    if proxy_url.is_none() {
        builder = builder.dns_resolver(Arc::new(ExecutionSafeDnsResolver));
    }
    builder = builder.redirect(if cache_key.follow_redirects {
        same_origin_reqwest_redirect_policy()
    } else {
        Policy::none()
    });
    if cache_key.http1_only
        || cache_key
            .transport_profile
            .as_ref()
            .is_some_and(|profile| profile.http_mode == TRANSPORT_HTTP_MODE_HTTP1_ONLY)
    {
        builder = builder.http1_only();
    } else if cache_key
        .transport_profile
        .as_ref()
        .is_some_and(|profile| profile.http_mode == TRANSPORT_HTTP_MODE_H2C_PRIOR_KNOWLEDGE)
    {
        builder = builder.http2_prior_knowledge();
    }
    let mut builder = apply_http_client_config(
        builder,
        &HttpClientConfig {
            connect_timeout_ms: cache_key.connect_timeout_ms,
            pool_max_idle_per_host: Some(direct_reqwest_pool_max_idle_per_host()),
            pool_idle_timeout_ms: Some(upstream_pool_idle_timeout_ms()),
            ..HttpClientConfig::default()
        },
    );
    builder = apply_transport_profile_cache_key(
        builder,
        cache_key.transport_profile.as_ref(),
        cache_key.http1_only,
    );
    if let Some(proxy_url) = proxy_url {
        let proxy =
            reqwest::Proxy::all(proxy_url).map_err(ExecutionRuntimeTransportError::InvalidProxy)?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(ExecutionRuntimeTransportError::ClientBuild)
}

fn direct_reqwest_pool_max_idle_per_host() -> usize {
    const DEFAULT_MAX_IDLE_PER_HOST: usize = 32;
    std::env::var("AETHER_GATEWAY_UPSTREAM_POOL_MAX_IDLE_PER_HOST")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_MAX_IDLE_PER_HOST)
        .min(1024)
}

fn upstream_pool_idle_timeout_ms() -> u64 {
    std::env::var("AETHER_GATEWAY_UPSTREAM_POOL_IDLE_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(15_000)
        .min(300_000)
}

pub fn direct_reqwest_client_cache_metric_samples() -> Vec<MetricSample> {
    let (entries, clients, target_clients, ready_entries, warming_entries, pending_clients) =
        DIRECT_REQWEST_CLIENT_CACHE
            .lock()
            .map(|cache| {
                let entries = cache.len() as u64;
                let clients = cache.values().map(|entry| entry.len() as u64).sum();
                let target_clients = cache.values().map(|entry| entry.target_len as u64).sum();
                let ready_entries = cache
                    .values()
                    .filter(|entry| entry.len() >= entry.target_len)
                    .count() as u64;
                let warming_entries = cache.values().filter(|entry| entry.warming).count() as u64;
                let pending_clients = cache
                    .values()
                    .map(|entry| entry.target_len.saturating_sub(entry.len()) as u64)
                    .sum();
                (
                    entries,
                    clients,
                    target_clients,
                    ready_entries,
                    warming_entries,
                    pending_clients,
                )
            })
            .unwrap_or((0, 0, 0, 0, 0, 0));
    let samples = vec![
        MetricSample::new(
            "direct_reqwest_client_cache_entries",
            "Number of cached direct reqwest clients.",
            MetricKind::Gauge,
            entries,
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_clients",
            "Number of direct reqwest clients across all cache entries.",
            MetricKind::Gauge,
            clients,
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_target_clients",
            "Target number of direct reqwest clients across all cache entries.",
            MetricKind::Gauge,
            target_clients,
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_ready_entries",
            "Number of direct reqwest client cache entries at target shard count.",
            MetricKind::Gauge,
            ready_entries,
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_warming_entries",
            "Number of direct reqwest client cache entries currently warming in the background.",
            MetricKind::Gauge,
            warming_entries,
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_pending_clients",
            "Number of direct reqwest client shards still missing from target cache size.",
            MetricKind::Gauge,
            pending_clients,
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_hits_total",
            "Number of direct reqwest client cache hits.",
            MetricKind::Counter,
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .hits
                .load(Ordering::Relaxed),
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_misses_total",
            "Number of direct reqwest client cache misses.",
            MetricKind::Counter,
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .misses
                .load(Ordering::Relaxed),
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_builds_total",
            "Number of direct reqwest clients built after cache misses.",
            MetricKind::Counter,
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .builds
                .load(Ordering::Relaxed),
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_warm_enqueue_total",
            "Number of background direct reqwest client cache warm jobs enqueued.",
            MetricKind::Counter,
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .warm_enqueues
                .load(Ordering::Relaxed),
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_warm_skipped_total",
            "Number of direct reqwest client cache warm attempts skipped before enqueue.",
            MetricKind::Counter,
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .warm_skipped_total
                .load(Ordering::Relaxed),
        ),
        MetricSample::new(
            "direct_reqwest_client_cache_evictions_total",
            "Number of least-recently-used direct reqwest client cache entries evicted at the configured capacity.",
            MetricKind::Counter,
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .evictions
                .load(Ordering::Relaxed),
        ),
        MetricSample::new(
            "direct_reqwest_client_http1_select_total",
            "Number of direct reqwest client selections using forced HTTP/1.",
            MetricKind::Counter,
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .http1_selections
                .load(Ordering::Relaxed),
        ),
        MetricSample::new(
            "direct_reqwest_client_h2c_select_total",
            "Number of direct reqwest client selections using h2c prior knowledge.",
            MetricKind::Counter,
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .h2c_selections
                .load(Ordering::Relaxed),
        ),
        MetricSample::new(
            "direct_reqwest_client_auto_select_total",
            "Number of direct reqwest client selections using reqwest automatic protocol negotiation.",
            MetricKind::Counter,
            DIRECT_REQWEST_CLIENT_CACHE_METRICS
                .auto_selections
                .load(Ordering::Relaxed),
        ),
    ];
    samples
}

fn same_origin_reqwest_redirect_policy() -> Policy {
    Policy::custom(|attempt| {
        let same_origin = attempt
            .previous()
            .last()
            .is_some_and(|previous| reqwest_urls_have_same_origin(previous, attempt.url()));
        match safe_redirect_decision(attempt.previous().len(), same_origin) {
            SafeRedirectDecision::Follow => attempt.follow(),
            SafeRedirectDecision::Stop => attempt.stop(),
            SafeRedirectDecision::TooMany => attempt.error("too many redirects"),
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Public so the gateway app's transport test tree can reach it.
pub enum SafeRedirectDecision {
    Follow,
    Stop,
    TooMany,
}

// Public so the gateway app's transport test tree can reach it.
pub fn safe_redirect_decision(previous_len: usize, same_origin: bool) -> SafeRedirectDecision {
    if previous_len > MAX_SAFE_REDIRECTS {
        SafeRedirectDecision::TooMany
    } else if same_origin {
        SafeRedirectDecision::Follow
    } else {
        SafeRedirectDecision::Stop
    }
}

fn validate_reqwest_transport_profile(
    transport_profile: Option<&ResolvedTransportProfile>,
) -> Result<(), ExecutionRuntimeTransportError> {
    let Some(profile) = transport_profile else {
        return Ok(());
    };
    if profile
        .backend
        .trim()
        .eq_ignore_ascii_case(TRANSPORT_BACKEND_REQWEST_RUSTLS)
    {
        return Ok(());
    }
    Err(ExecutionRuntimeTransportError::UnsupportedTransportProfile(
        profile.backend.clone(),
    ))
}

fn apply_transport_profile_cache_key(
    builder: reqwest::ClientBuilder,
    transport_profile: Option<&DirectReqwestTransportProfileCacheKey>,
    http1_only: bool,
) -> reqwest::ClientBuilder {
    let Some(profile) = transport_profile else {
        return builder;
    };
    if profile.profile_id.is_empty() || profile.http_mode == TRANSPORT_HTTP_MODE_H2C_PRIOR_KNOWLEDGE
    {
        return builder;
    }

    crate::tls::ensure_rustls_crypto_provider();

    builder.tls_backend_preconfigured(build_best_effort_transport_tls_config(http1_only))
}

fn build_best_effort_transport_tls_config(http1_only: bool) -> rustls::ClientConfig {
    let root_store =
        rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut config = rustls::ClientConfig::builder_with_protocol_versions(&[
        &rustls::version::TLS13,
        &rustls::version::TLS12,
    ])
    .with_root_certificates(root_store)
    .with_no_client_auth();
    config.alpn_protocols = if http1_only {
        vec![b"http/1.1".to_vec()]
    } else {
        vec![b"h2".to_vec(), b"http/1.1".to_vec()]
    };
    config
}

// Public so the gateway app's transport test tree can reach it.
pub fn resolve_proxy_url(
    proxy: Option<&ProxySnapshot>,
) -> Result<Option<String>, ExecutionRuntimeTransportError> {
    let Some(proxy) = proxy else {
        return Ok(None);
    };

    if proxy.enabled == Some(false) {
        return Ok(None);
    }

    if let Some(proxy_url) = proxy
        .url
        .as_ref()
        .map(|url| url.trim())
        .filter(|url| !url.is_empty())
    {
        return normalize_execution_proxy_url(proxy_url).map(Some);
    }

    Err(ExecutionRuntimeTransportError::ProxyUnsupported)
}

// Public so the gateway app's transport test tree (which stayed in the app,
// in `execution_runtime/transport/tests.rs`) can reach it through the shim.
pub fn validate_execution_proxy_url(raw_url: &str) -> Result<(), ExecutionRuntimeTransportError> {
    parse_execution_proxy_url(raw_url).map(|_| ())
}

/// Normalize a configured proxy URL before handing it to reqwest.
///
/// `socks5://` has a particularly dangerous ambiguity in a gateway: reqwest
/// interprets it as *local* target-name resolution, while `socks5h://`
/// delegates target resolution to the proxy.  Local resolution would bypass
/// the execution DNS guard (and could turn a rebinding hostname into a private
/// address).  Keep accepting the established `socks5` config syntax for
/// compatibility, but make its runtime semantics the safe remote DNS variant.
/// HTTP/HTTPS and already-remote `socks5h` URLs are unchanged.
///
/// The rewrite and its four origin checks are `aether_http::normalize_proxy_url`, the shared
/// implementation the admin-side proxy probe also calls. This wrapper only re-spells the failure
/// as `ProxyUnsupported`.
pub fn normalize_execution_proxy_url(
    raw_url: &str,
) -> Result<String, ExecutionRuntimeTransportError> {
    aether_http::normalize_proxy_url(raw_url)
        .map_err(|_| ExecutionRuntimeTransportError::ProxyUnsupported)
}

fn parse_execution_proxy_url(raw_url: &str) -> Result<url::Url, ExecutionRuntimeTransportError> {
    aether_http::parse_proxy_url(raw_url)
        .map(aether_http::ProxyUrl::into_url)
        .map_err(|_| ExecutionRuntimeTransportError::ProxyUnsupported)
}

pub fn build_request_headers(
    headers: &BTreeMap<String, String>,
    content_encoding: Option<&str>,
    allow_passthrough_content_encoding: bool,
) -> Result<HeaderMap, ExecutionRuntimeTransportError> {
    let mut out = HeaderMap::new();
    let connection_declared = aether_http::connection_declared_header_names(
        headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case(http::header::CONNECTION.as_str()))
            .map(|(_, value)| value.as_str()),
    );
    let normalized_content_encoding = normalize_content_encoding(content_encoding);
    if let Some(encoding) = normalized_content_encoding.as_deref() {
        if !matches!(encoding, "gzip" | "zstd") && !allow_passthrough_content_encoding {
            return Err(ExecutionRuntimeTransportError::UnsupportedContentEncoding(
                encoding.to_string(),
            ));
        }
    }
    for (key, value) in headers {
        let normalized_key = key.trim().to_ascii_lowercase();
        if aether_provider_transport::should_skip_request_header(&normalized_key)
            || is_hop_by_hop_header(&normalized_key)
            || connection_declared.contains(&normalized_key)
            || normalized_key == "content-encoding"
            || normalized_key == EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER
            || normalized_key == EXECUTION_REQUEST_HTTP1_ONLY_HEADER
            || normalized_key == EXECUTION_RESPONSE_BODY_MODE_HEADER
            || normalized_key == EXECUTION_RESPONSE_BODY_LIMIT_HEADER
        {
            continue;
        }

        let header_name = HeaderName::from_bytes(key.as_bytes())
            .map_err(|_| ExecutionRuntimeTransportError::InvalidHeaderName(key.clone()))?;
        let header_value = HeaderValue::from_str(value)
            .map_err(|_| ExecutionRuntimeTransportError::InvalidHeaderValue(key.clone()))?;
        out.insert(header_name, header_value);
    }
    if let Some(encoding) = normalized_content_encoding {
        out.insert(
            reqwest::header::CONTENT_ENCODING,
            HeaderValue::from_str(&encoding).map_err(|_| {
                ExecutionRuntimeTransportError::InvalidHeaderValue("content-encoding".into())
            })?,
        );
    }
    Ok(out)
}

fn resolve_execution_transport_controls(
    headers: &BTreeMap<String, String>,
) -> ExecutionTransportControls {
    ExecutionTransportControls {
        follow_redirects: execution_transport_header_value(
            headers,
            EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER,
        )
        .and_then(parse_execution_transport_bool),
        http1_only: execution_transport_header_value(headers, EXECUTION_REQUEST_HTTP1_ONLY_HEADER)
            .and_then(parse_execution_transport_bool)
            .unwrap_or(false),
    }
}

pub fn collect_response_headers(headers: &HeaderMap) -> BTreeMap<String, String> {
    let connection_declared = aether_http::connection_declared_header_names(
        headers
            .get_all(http::header::CONNECTION)
            .iter()
            .filter_map(|value| value.to_str().ok()),
    );
    header_map_to_string_map(headers)
        .into_iter()
        .filter(|(name, _)| {
            !aether_http::should_skip_response_header(name)
                && !connection_declared.contains(&name.to_ascii_lowercase())
        })
        .collect()
}

pub fn validate_execution_upstream_url(
    raw_url: &str,
) -> Result<url::Url, ExecutionRuntimeTransportError> {
    let url = url::Url::parse(raw_url).map_err(|_| {
        ExecutionRuntimeTransportError::UpstreamRequest("invalid upstream URL".to_string())
    })?;
    if url.host().is_none() || !matches!(url.scheme(), "http" | "https") {
        return Err(ExecutionRuntimeTransportError::UpstreamRequest(
            "upstream URL must use HTTP or HTTPS and include a host".to_string(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ExecutionRuntimeTransportError::UpstreamRequest(
            "upstream URL must not include credentials".to_string(),
        ));
    }
    if url.fragment().is_some() {
        return Err(ExecutionRuntimeTransportError::UpstreamRequest(
            "upstream URL must not include a fragment".to_string(),
        ));
    }
    let literal_ip = match url.host() {
        Some(url::Host::Ipv4(address)) => Some(IpAddr::V4(address)),
        Some(url::Host::Ipv6(address)) => Some(IpAddr::V6(address)),
        _ => None,
    };
    if literal_ip.is_some_and(|ip| {
        is_private_or_reserved_ip(ip) && !(url.scheme() == "http" && ip.is_loopback())
    }) {
        return Err(ExecutionRuntimeTransportError::UpstreamRequest(
            "upstream URL must not target a private or reserved address".to_string(),
        ));
    }
    Ok(url)
}

pub fn decode_response_body_bytes<'a>(
    headers: &BTreeMap<String, String>,
    body_bytes: &'a [u8],
) -> Result<Cow<'a, [u8]>, ExecutionRuntimeTransportError> {
    decode_response_body_bytes_with_limit(
        headers,
        body_bytes,
        aether_http::max_internal_buffered_body_bytes(),
    )
}

/// [`aether_http::decode_response_body_bytes_with_limit`] with this crate's error vocabulary.
///
/// The one-layer gzip/deflate/br undo and its read limit live in `aether-http`; only the two
/// failure shapes are re-spelled here, because the transport's callers classify on
/// `UpstreamResponseDecode` versus `UpstreamResponseTooLarge` (decoded phase) and both carry the
/// phase/limit the app's fallback map keys on.
pub fn decode_response_body_bytes_with_limit<'a>(
    headers: &BTreeMap<String, String>,
    body_bytes: &'a [u8],
    limit_bytes: usize,
) -> Result<Cow<'a, [u8]>, ExecutionRuntimeTransportError> {
    aether_http::decode_response_body_bytes_with_limit(headers, body_bytes, limit_bytes).map_err(
        |error| match error {
            aether_http::ResponseContentDecodeError::Decode { encoding, message } => {
                ExecutionRuntimeTransportError::UpstreamResponseDecode { encoding, message }
            }
            aether_http::ResponseContentDecodeError::TooLarge { limit_bytes } => {
                ExecutionRuntimeTransportError::UpstreamResponseTooLarge {
                    phase: UpstreamResponseBodyPhase::Decoded,
                    limit_bytes,
                }
            }
        },
    )
}

pub fn build_execution_response_body(
    headers: &BTreeMap<String, String>,
    body_bytes: &[u8],
    decoded_body_bytes: &[u8],
    stream: bool,
    response_body_mode: ExecutionResponseBodyMode,
) -> Result<Option<ResponseBody>, ExecutionRuntimeTransportError> {
    if body_bytes.is_empty() {
        return Ok(None);
    }

    if !stream && response_body_is_json(headers, decoded_body_bytes) {
        let body_json: Value = serde_json::from_slice(decoded_body_bytes)
            .map_err(ExecutionRuntimeTransportError::InvalidJson)?;
        return Ok(Some(ResponseBody {
            json_body: Some(body_json),
            body_bytes_b64: (response_body_mode == ExecutionResponseBodyMode::PreserveBytes)
                .then(|| base64::engine::general_purpose::STANDARD.encode(body_bytes)),
        }));
    }

    if let Some(body_json) = extract_provider_private_stream_error_body(None, decoded_body_bytes)
        .or_else(|| extract_provider_private_stream_error_body(None, body_bytes))
    {
        return Ok(Some(ResponseBody {
            json_body: Some(body_json),
            body_bytes_b64: None,
        }));
    }

    if stream {
        return Ok(Some(ResponseBody {
            json_body: None,
            body_bytes_b64: Some(base64::engine::general_purpose::STANDARD.encode(body_bytes)),
        }));
    }

    Ok(Some(ResponseBody {
        json_body: None,
        body_bytes_b64: Some(base64::engine::general_purpose::STANDARD.encode(body_bytes)),
    }))
}
