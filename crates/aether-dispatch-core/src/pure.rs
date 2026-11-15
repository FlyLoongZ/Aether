//! Pure dispatch and orchestration arithmetic.
//!
//! Everything here is deliberately non-`async` and state-free: no `AppState`, no runtime
//! handles, no I/O, and no environment reads. The gateway binary keeps the stateful halves and
//! re-exports these items with `pub(crate) use`, so its call sites stay unchanged.
//!
//! Sections:
//!
//! * failover classification, failure dispositions and the decisions derived from them,
//! * key-health and circuit-breaker deadline arithmetic,
//! * adaptive rate-limit arithmetic and history shaping, and local failover policy parsing,
//! * attempt identity and same-key retry indexing, and codex quota-breaker key derivation,
//! * pool, score and report-context classifiers,
//! * upstream-response report context and header masking.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------------------
// Failover classification
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct ParsedLocalErrorResponse {
    message: Option<String>,
    reason: Option<String>,
    raw: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalFailoverInput<'a> {
    pub status_code: u16,
    pub response_text: Option<&'a str>,
}

impl<'a> LocalFailoverInput<'a> {
    pub fn new(status_code: u16, response_text: Option<&'a str>) -> Self {
        Self {
            status_code,
            response_text: response_text
                .map(str::trim)
                .filter(|value| !value.is_empty()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalFailoverClassification {
    UseDefault,
    StopStatusCode,
    StopErrorPattern,
    StopExecutionError,
    StopCyberPolicy,
    RetrySuccessPattern,
    RetryStatusCode,
    RetryUpstreamFailure,
}

impl LocalFailoverClassification {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UseDefault => "use_default",
            Self::StopStatusCode => "stop_status_code",
            Self::StopErrorPattern => "stop_error_pattern",
            Self::StopExecutionError => "stop_execution_error",
            Self::StopCyberPolicy => "stop_cyber_policy",
            Self::RetrySuccessPattern => "retry_success_pattern",
            Self::RetryStatusCode => "retry_status_code",
            Self::RetryUpstreamFailure => "retry_upstream_failure",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalTransportFailoverClassification {
    StopTransportError,
    RetryTransportError,
}

impl LocalTransportFailoverClassification {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StopTransportError => "stop_transport_error",
            Self::RetryTransportError => "retry_transport_error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureRetryAction {
    Stop,
    NextCandidate,
    NextCredential,
    NextEndpoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureScope {
    None,
    Credential,
    CredentialModel,
    Endpoint,
    Provider,
}

impl FailureScope {
    // NOTE: these two helpers were `#[cfg(test)]` in the binary crate, but the
    // gateway's test modules call them through the re-export below and Rust
    // forbids an inherent `impl` for a foreign type outside its crate, so they
    // live here as regular (const) methods.
    pub const fn affects_credential(self) -> bool {
        matches!(self, Self::Credential | Self::CredentialModel)
    }

    pub const fn allows_key_wide_effects(self) -> bool {
        matches!(self, Self::None | Self::Credential)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureTokenAction {
    None,
    ForceRefresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureDisposition {
    pub retry_action: FailureRetryAction,
    pub failure_scope: FailureScope,
    pub token_action: FailureTokenAction,
    pub preserve_upstream_error: bool,
}

impl FailureDisposition {
    pub const fn new(
        retry_action: FailureRetryAction,
        failure_scope: FailureScope,
        token_action: FailureTokenAction,
        preserve_upstream_error: bool,
    ) -> Self {
        Self {
            retry_action,
            failure_scope,
            token_action,
            preserve_upstream_error,
        }
    }
}

pub const fn failure_disposition_from_local_classification(
    classification: LocalFailoverClassification,
    status_code: u16,
    preserve_on_exhaustion: bool,
) -> FailureDisposition {
    match classification {
        LocalFailoverClassification::StopStatusCode
        | LocalFailoverClassification::StopErrorPattern
        | LocalFailoverClassification::StopExecutionError
        | LocalFailoverClassification::StopCyberPolicy => FailureDisposition::new(
            FailureRetryAction::Stop,
            FailureScope::None,
            FailureTokenAction::None,
            true,
        ),
        LocalFailoverClassification::UseDefault => FailureDisposition::new(
            FailureRetryAction::Stop,
            FailureScope::None,
            FailureTokenAction::None,
            status_code >= 400,
        ),
        LocalFailoverClassification::RetrySuccessPattern => FailureDisposition::new(
            FailureRetryAction::NextCandidate,
            FailureScope::None,
            FailureTokenAction::None,
            false,
        ),
        // Retryable upstream errors keep their response as the exhaustion
        // fallback: when every candidate fails the client receives the last
        // upstream error instead of a synthesized gateway error. Non-error
        // statuses (for example a 200 in `continue_status_codes`) are never
        // preserved, and the policy switch can restore the old behavior.
        LocalFailoverClassification::RetryStatusCode
        | LocalFailoverClassification::RetryUpstreamFailure => FailureDisposition::new(
            FailureRetryAction::NextCandidate,
            FailureScope::None,
            FailureTokenAction::None,
            preserve_on_exhaustion && status_code >= 400,
        ),
    }
}

pub const fn classify_anthropic_failure_disposition(
    classification: LocalFailoverClassification,
    status_code: u16,
    preserve_on_exhaustion: bool,
) -> FailureDisposition {
    if matches!(
        classification,
        LocalFailoverClassification::StopStatusCode
            | LocalFailoverClassification::StopErrorPattern
            | LocalFailoverClassification::StopExecutionError
            | LocalFailoverClassification::StopCyberPolicy
    ) {
        let generic = failure_disposition_from_local_classification(
            classification,
            status_code,
            preserve_on_exhaustion,
        );
        return match status_code {
            401 => FailureDisposition::new(
                generic.retry_action,
                FailureScope::Credential,
                FailureTokenAction::ForceRefresh,
                generic.preserve_upstream_error,
            ),
            403 => FailureDisposition::new(
                generic.retry_action,
                FailureScope::Credential,
                FailureTokenAction::None,
                generic.preserve_upstream_error,
            ),
            404 => FailureDisposition::new(
                generic.retry_action,
                FailureScope::Endpoint,
                FailureTokenAction::None,
                generic.preserve_upstream_error,
            ),
            429 => FailureDisposition::new(
                generic.retry_action,
                FailureScope::CredentialModel,
                FailureTokenAction::None,
                generic.preserve_upstream_error,
            ),
            529 => FailureDisposition::new(
                generic.retry_action,
                FailureScope::Provider,
                FailureTokenAction::None,
                generic.preserve_upstream_error,
            ),
            500..=599 => FailureDisposition::new(
                generic.retry_action,
                FailureScope::Endpoint,
                FailureTokenAction::None,
                generic.preserve_upstream_error,
            ),
            _ => generic,
        };
    }

    // Retry-class failures are only preserved when the exhaustion switch is
    // on. Explicit stop classifications above are handled separately and keep
    // their passthrough behavior.
    let preserve_retry_error = preserve_on_exhaustion && status_code >= 400;

    match status_code {
        400 => FailureDisposition::new(
            FailureRetryAction::Stop,
            FailureScope::None,
            FailureTokenAction::None,
            true,
        ),
        401 => FailureDisposition::new(
            FailureRetryAction::NextCredential,
            FailureScope::Credential,
            FailureTokenAction::ForceRefresh,
            preserve_retry_error,
        ),
        403 => FailureDisposition::new(
            FailureRetryAction::NextCredential,
            FailureScope::Credential,
            FailureTokenAction::None,
            preserve_retry_error,
        ),
        404 => FailureDisposition::new(
            FailureRetryAction::NextEndpoint,
            FailureScope::Endpoint,
            FailureTokenAction::None,
            preserve_retry_error,
        ),
        413 => FailureDisposition::new(
            FailureRetryAction::Stop,
            FailureScope::None,
            FailureTokenAction::None,
            true,
        ),
        429 => FailureDisposition::new(
            FailureRetryAction::NextCredential,
            FailureScope::CredentialModel,
            FailureTokenAction::None,
            preserve_retry_error,
        ),
        529 => FailureDisposition::new(
            FailureRetryAction::NextEndpoint,
            FailureScope::Provider,
            FailureTokenAction::None,
            preserve_retry_error,
        ),
        500..=599 => FailureDisposition::new(
            FailureRetryAction::NextEndpoint,
            FailureScope::Endpoint,
            FailureTokenAction::None,
            preserve_retry_error,
        ),
        _ => failure_disposition_from_local_classification(
            classification,
            status_code,
            preserve_on_exhaustion,
        ),
    }
}

pub fn classify_failure_disposition(
    provider_api_format: &str,
    classification: LocalFailoverClassification,
    status_code: u16,
    preserve_on_exhaustion: bool,
) -> FailureDisposition {
    if provider_api_format
        .trim()
        .eq_ignore_ascii_case("claude:messages")
    {
        classify_anthropic_failure_disposition(classification, status_code, preserve_on_exhaustion)
    } else {
        failure_disposition_from_local_classification(
            classification,
            status_code,
            preserve_on_exhaustion,
        )
    }
}

pub fn local_failover_error_message(response_text: Option<&str>) -> Option<String> {
    let parsed = parse_local_error_response(response_text);
    parsed
        .message
        .or(parsed.reason)
        .or(parsed.raw)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub fn should_failover_local_upstream_status(
    status_code: u16,
    retry_client_errors_by_default: bool,
) -> bool {
    status_code >= 500 || status_code >= 400 && retry_client_errors_by_default
}

pub fn local_error_response_has_cyber_policy_code(response_text: Option<&str>) -> bool {
    let Some(response_text) = response_text else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(response_text) else {
        return false;
    };
    json_value_has_cyber_policy_code(&value, 0)
}

fn json_value_has_cyber_policy_code(value: &Value, depth: usize) -> bool {
    if depth > 16 {
        return false;
    }
    match value {
        Value::Object(object) => object.iter().any(|(key, value)| {
            (key.eq_ignore_ascii_case("code") && value.as_str().is_some_and(is_cyber_policy_code))
                || json_value_has_cyber_policy_code(value, depth + 1)
        }),
        Value::Array(values) => values
            .iter()
            .any(|value| json_value_has_cyber_policy_code(value, depth + 1)),
        Value::String(text) => {
            let text = text.trim_start();
            if !text.starts_with('{') && !text.starts_with('[') {
                return false;
            }
            serde_json::from_str::<Value>(text)
                .ok()
                .is_some_and(|value| json_value_has_cyber_policy_code(&value, depth + 1))
        }
        _ => false,
    }
}

fn is_cyber_policy_code(code: &str) -> bool {
    let code = code.trim();
    code.eq_ignore_ascii_case("cyber_policy") || code.eq_ignore_ascii_case("cyber_policy_violation")
}

fn parse_local_error_response(response_text: Option<&str>) -> ParsedLocalErrorResponse {
    let raw = response_text
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let Some(raw_text) = raw.clone() else {
        return ParsedLocalErrorResponse::default();
    };

    let mut parsed = ParsedLocalErrorResponse {
        raw: Some(raw_text.clone()),
        ..ParsedLocalErrorResponse::default()
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw_text) else {
        parsed.message = Some(raw_text);
        return parsed;
    };

    let body_object = value.as_object();
    let error_object = body_object
        .and_then(|object| object.get("error"))
        .and_then(Value::as_object);

    parsed.message = first_non_empty_json_text(error_object, &["message", "detail", "reason"])
        .or_else(|| first_non_empty_json_text(body_object, &["errorMessage"]))
        .or_else(|| {
            body_object
                .and_then(|object| object.get("error"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned)
        })
        .or_else(|| first_non_empty_json_text(body_object, &["message", "detail", "reason"]));
    parsed.reason = first_non_empty_json_text(error_object, &["reason", "code", "status"])
        .or_else(|| first_non_empty_json_text(body_object, &["reason", "code", "status"]));

    let Some(message) = parsed.message.clone() else {
        return parsed;
    };
    if !message.starts_with('{') {
        return parsed;
    }

    let Ok(nested) = serde_json::from_str::<Value>(&message) else {
        return parsed;
    };
    let nested_object = nested.as_object();
    let nested_error_object = nested_object
        .and_then(|object| object.get("error"))
        .and_then(Value::as_object);
    parsed.message =
        first_non_empty_json_text(nested_error_object, &["message", "detail", "reason"])
            .or_else(|| first_non_empty_json_text(nested_object, &["message", "detail", "reason"]))
            .or(parsed.message);
    parsed.reason = parsed
        .reason
        .or_else(|| first_non_empty_json_text(nested_error_object, &["reason", "code", "status"]))
        .or_else(|| first_non_empty_json_text(nested_object, &["reason", "code", "status"]));

    parsed
}

fn first_non_empty_json_text(
    object: Option<&serde_json::Map<String, Value>>,
    keys: &[&str],
) -> Option<String> {
    let object = object?;
    for key in keys {
        let Some(value) = object.get(*key) else {
            continue;
        };
        match value {
            Value::String(text) if !text.trim().is_empty() => return Some(text.trim().to_string()),
            Value::Number(number) => return Some(number.to_string()),
            _ => {}
        }
    }
    None
}

pub fn failover_pattern_matches(
    pattern: &str,
    status_codes: &BTreeSet<u16>,
    response_text: Option<&str>,
    status_code: u16,
) -> bool {
    if !status_codes.is_empty() && !status_codes.contains(&status_code) {
        return false;
    }

    let pattern = pattern.trim();
    if pattern.is_empty() {
        return !status_codes.is_empty();
    }

    let Some(response_text) = response_text else {
        return false;
    };

    Regex::new(pattern)
        .ok()
        .is_some_and(|regex| regex.is_match(response_text))
}

// ---------------------------------------------------------------------------
// Failover decisions
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalFailoverDecision {
    UseDefault,
    RetryNextCandidate,
    StopLocalFailover,
}

impl LocalFailoverDecision {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UseDefault => "use_default",
            Self::RetryNextCandidate => "retry_next_candidate",
            Self::StopLocalFailover => "stop_local_failover",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalFailoverAnalysis {
    pub classification: LocalFailoverClassification,
    pub decision: LocalFailoverDecision,
    /// Whether a retryable upstream error should still be kept as the client
    /// visible response once every candidate is exhausted.
    pub preserve_on_exhaustion: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTransportFailoverAnalysis {
    pub classification: LocalTransportFailoverClassification,
    pub decision: LocalFailoverDecision,
}

impl LocalFailoverAnalysis {
    pub const fn use_default() -> Self {
        Self {
            classification: LocalFailoverClassification::UseDefault,
            decision: LocalFailoverDecision::UseDefault,
            preserve_on_exhaustion: true,
        }
    }
}

pub fn apply_provider_failure_disposition(
    provider_api_format: &str,
    status_code: u16,
    analysis: LocalFailoverAnalysis,
) -> LocalFailoverAnalysis {
    if status_code < 400
        && matches!(
            analysis.classification,
            LocalFailoverClassification::UseDefault
        )
    {
        return analysis;
    }

    let disposition = classify_failure_disposition(
        provider_api_format,
        analysis.classification,
        status_code,
        analysis.preserve_on_exhaustion,
    );
    let decision = match disposition.retry_action {
        FailureRetryAction::Stop => LocalFailoverDecision::StopLocalFailover,
        FailureRetryAction::NextCandidate
        | FailureRetryAction::NextCredential
        | FailureRetryAction::NextEndpoint => LocalFailoverDecision::RetryNextCandidate,
    };

    LocalFailoverAnalysis {
        classification: analysis.classification,
        decision,
        preserve_on_exhaustion: analysis.preserve_on_exhaustion,
    }
}

pub const fn decision_from_classification(
    classification: LocalFailoverClassification,
) -> LocalFailoverDecision {
    match classification {
        LocalFailoverClassification::UseDefault => LocalFailoverDecision::UseDefault,
        LocalFailoverClassification::StopStatusCode
        | LocalFailoverClassification::StopErrorPattern
        | LocalFailoverClassification::StopExecutionError
        | LocalFailoverClassification::StopCyberPolicy => LocalFailoverDecision::StopLocalFailover,
        LocalFailoverClassification::RetrySuccessPattern
        | LocalFailoverClassification::RetryStatusCode
        | LocalFailoverClassification::RetryUpstreamFailure => {
            LocalFailoverDecision::RetryNextCandidate
        }
    }
}

// ---------------------------------------------------------------------------
// OAuth invalidation classification
// ---------------------------------------------------------------------------

pub fn oauth_status_may_be_invalid(status_code: u16, response_text: Option<&str>) -> bool {
    if status_code == 401 {
        return true;
    }
    if status_code != 403 {
        return false;
    }

    let Some(response_text) = response_text else {
        return false;
    };
    if let Ok(body) = serde_json::from_str::<Value>(response_text) {
        let error_type = body
            .get("error")
            .and_then(|error| error.get("type"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                body.get("type")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("error"))
            });
        if let Some(error_type) = error_type {
            return is_oauth_invalid_error_taxonomy(error_type);
        }

        let error_code = body
            .get("error")
            .and_then(|error| error.get("code"))
            .or_else(|| body.get("code"))
            .or_else(|| body.get("error").filter(|error| error.is_string()))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if error_code.is_some_and(is_oauth_invalid_error_taxonomy) {
            return true;
        }

        return response_has_oauth_invalid_phrase(response_text);
    }

    response_has_oauth_invalid_phrase(response_text)
}

pub fn oauth_status_proves_access_token_invalid(
    status_code: u16,
    response_text: Option<&str>,
) -> bool {
    if status_code == 401 {
        return true;
    }
    if status_code != 403 {
        return false;
    }

    response_text.is_some_and(response_has_oauth_invalid_phrase)
}

fn is_oauth_invalid_error_taxonomy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "authentication_error"
            | "invalid_authentication_token"
            | "invalid_token"
            | "oauth_token_invalid"
            | "token_invalid"
            | "token_expired"
            | "unauthenticated"
            | "biscuit_baker_service_auth_credential_error_status"
    )
}

fn response_has_oauth_invalid_phrase(response_text: &str) -> bool {
    let response_text = response_text.to_ascii_lowercase();
    if [
        "oauth_token_invalid",
        "invalid_token",
        "biscuit_baker_service_auth_credential_error_status",
    ]
    .iter()
    .any(|taxonomy| contains_ascii_taxonomy_token(&response_text, taxonomy))
    {
        return true;
    }

    [
        "oauth token is invalid",
        "oauth token is expired",
        "oauth token has expired",
        "invalid access token",
        "access token invalid",
        "access token expired",
        "expired access token",
        "authentication token has been invalidated",
        "token has been invalidated",
        "personal access token owner is inactive",
        "security token included in the request is expired",
    ]
    .iter()
    .any(|needle| response_text.contains(needle))
}

fn contains_ascii_taxonomy_token(text: &str, taxonomy: &str) -> bool {
    text.match_indices(taxonomy).any(|(start, matched)| {
        let end = start + matched.len();
        let is_identifier_byte = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
        let has_left_boundary = start == 0 || !is_identifier_byte(text.as_bytes()[start - 1]);
        let has_right_boundary = end == text.len() || !is_identifier_byte(text.as_bytes()[end]);
        has_left_boundary && has_right_boundary
    })
}

// ---------------------------------------------------------------------------
// Key health and circuit-breaker deadline arithmetic
// ---------------------------------------------------------------------------

const LOCAL_HEALTH_SCORE_FLOOR: f64 = 0.2;
pub const LOCAL_KEY_CIRCUIT_FAILURE_THRESHOLD: u64 = 8;
const LOCAL_KEY_CIRCUIT_MAX_PROBE_INTERVAL_MINUTES: u64 = 32;

pub fn current_bool(current: &serde_json::Map<String, Value>, field: &str) -> bool {
    current.get(field).and_then(Value::as_bool).unwrap_or(false)
}

pub fn normalize_max_probe_interval_minutes(value: i32) -> u64 {
    value.clamp(0, LOCAL_KEY_CIRCUIT_MAX_PROBE_INTERVAL_MINUTES as i32) as u64
}

pub fn next_circuit_probe_interval_minutes(
    current: &serde_json::Map<String, Value>,
    max_probe_interval_minutes: u64,
) -> u64 {
    if max_probe_interval_minutes == 0 {
        return 0;
    }
    if !current_bool(current, "open") {
        return 1.min(max_probe_interval_minutes);
    }
    current
        .get("probe_interval_minutes")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1)
        .saturating_mul(2)
        .min(max_probe_interval_minutes)
}

pub fn next_probe_at_unix_secs(observed_at_unix_secs: u64, interval_minutes: u64) -> u64 {
    observed_at_unix_secs.saturating_add(interval_minutes.saturating_mul(60))
}

pub fn append_request_result_window(
    current: &serde_json::Map<String, Value>,
    observed_at_unix_secs: u64,
    ok: bool,
) -> Value {
    let mut window = current
        .get("request_results_window")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    window.push(json!({
        "ts": observed_at_unix_secs,
        "ok": ok,
    }));
    let keep = usize::try_from(LOCAL_KEY_CIRCUIT_FAILURE_THRESHOLD)
        .unwrap_or(8)
        .max(1);
    if window.len() > keep {
        window = window.split_off(window.len() - keep);
    }
    Value::Array(window)
}

pub fn local_candidate_failure_should_project_health(
    classification: LocalFailoverClassification,
    status_code: u16,
) -> bool {
    if status_code < 400 {
        return false;
    }
    if status_code == 400 {
        return false;
    }

    match classification {
        LocalFailoverClassification::RetrySuccessPattern
        | LocalFailoverClassification::RetryStatusCode
        | LocalFailoverClassification::RetryUpstreamFailure => true,
        LocalFailoverClassification::UseDefault | LocalFailoverClassification::StopStatusCode => {
            status_code >= 500
        }
        LocalFailoverClassification::StopErrorPattern
        | LocalFailoverClassification::StopExecutionError
        | LocalFailoverClassification::StopCyberPolicy => false,
    }
}

pub fn projected_failure_health_score(
    classification: LocalFailoverClassification,
    status_code: u16,
    consecutive_failures: u64,
) -> f64 {
    let base_score = match classification {
        LocalFailoverClassification::RetrySuccessPattern => 0.75,
        _ if status_code >= 500 => 0.6,
        _ => 0.7,
    };

    let penalty = consecutive_failures.saturating_sub(1) as f64 * 0.15;
    let normalized = (base_score - penalty).max(LOCAL_HEALTH_SCORE_FLOOR);
    (normalized * 1000.0).round() / 1000.0
}

// ---------------------------------------------------------------------------
// Adaptive rate-limit arithmetic
// ---------------------------------------------------------------------------

const MIN_RPM_LIMIT: u32 = 5;
const MAX_RPM_LIMIT: u32 = 10_000;
const INCREASE_STEP: u32 = 5;
const UTILIZATION_WINDOW_SIZE: usize = 20;
const UTILIZATION_WINDOW_SECONDS: u64 = 120;
const UTILIZATION_THRESHOLD: f64 = 0.7;
const MAX_HISTORY_RECORDS: usize = 20;
const MIN_CONSISTENT_OBSERVATIONS: usize = 3;
const MIN_HEADER_CONFIRMATIONS: usize = 2;
const OBSERVATION_CONSISTENCY_THRESHOLD: f64 = 0.3;
const HEADER_LIMIT_SAFETY_MARGIN: f64 = 0.95;
const OBSERVATION_LIMIT_SAFETY_MARGIN: f64 = 0.90;
pub const ENFORCEMENT_CONFIDENCE_THRESHOLD: f64 = 0.6;
const CONFIDENCE_DECAY_PER_MINUTE: f64 = 0.005;
const COOLDOWN_AFTER_429_SECS: u64 = 5 * 60;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UtilizationSample {
    pub ts: u64,
    pub util: f64,
}

pub fn evaluate_observations(history: &[Map<String, Value>]) -> (Option<u32>, f64) {
    let observations = history
        .iter()
        .filter(|record| record_type(record) == Some("429_observation"))
        .collect::<Vec<_>>();
    if observations.is_empty() {
        return (None, 0.0);
    }

    let header_values = observations
        .iter()
        .filter_map(|record| record_u32(record, "upstream_limit"))
        .collect::<Vec<_>>();
    if header_values.len() >= MIN_HEADER_CONFIRMATIONS {
        let recent = recent_tail(&header_values, MIN_HEADER_CONFIRMATIONS * 2);
        let last_n = recent_tail(recent, MIN_HEADER_CONFIRMATIONS);
        if check_consistency(last_n) {
            let limit = clamp_limit(median(last_n) * HEADER_LIMIT_SAFETY_MARGIN);
            return (Some(limit), 0.8);
        }
    }

    let local_values = observations
        .iter()
        .filter_map(|record| record_u32(record, "current_rpm"))
        .collect::<Vec<_>>();
    if local_values.len() >= MIN_CONSISTENT_OBSERVATIONS {
        let recent = recent_tail(&local_values, MIN_CONSISTENT_OBSERVATIONS * 2);
        let last_n = recent_tail(recent, MIN_CONSISTENT_OBSERVATIONS);
        if check_consistency(last_n) {
            let limit = clamp_limit(median(last_n) * OBSERVATION_LIMIT_SAFETY_MARGIN);
            return (Some(limit), 0.6);
        }
    }

    (None, 0.0)
}

pub fn learning_confidence(
    learned_rpm_limit: Option<u32>,
    last_429_at_unix_secs: Option<u64>,
    history: &[Map<String, Value>],
    now_unix_secs: u64,
) -> f64 {
    if learned_rpm_limit.is_none() {
        return 0.0;
    }

    let base_confidence = base_learning_confidence(learned_rpm_limit, history);
    if base_confidence <= 0.0 {
        return 0.0;
    }

    let time_decay = match last_429_at_unix_secs {
        Some(last_429_at_unix_secs) => {
            now_unix_secs.saturating_sub(last_429_at_unix_secs) as f64 / 60.0
                * CONFIDENCE_DECAY_PER_MINUTE
        }
        None => 1.0,
    };

    (base_confidence - time_decay).clamp(0.0, 1.0)
}

pub fn base_learning_confidence(
    learned_rpm_limit: Option<u32>,
    history: &[Map<String, Value>],
) -> f64 {
    for record in history.iter().rev() {
        if record_type(record) == Some("429_observation") {
            continue;
        }
        if let Some(confidence) = record.get("confidence").and_then(json_value_as_f64) {
            return confidence.clamp(0.0, 1.0);
        }
    }

    let (_, confidence) = evaluate_observations(history);
    if confidence > 0.0 {
        return confidence;
    }

    if learned_rpm_limit.is_some() {
        return 0.3;
    }

    0.0
}

pub fn local_candidate_failure_should_record_adaptive_rate_limit(
    _classification: LocalFailoverClassification,
    status_code: u16,
) -> bool {
    status_code == 429
}

/// Keeps only the fields owned by the adaptive projection when patching a
/// provider-key status snapshot.
pub fn adaptive_status_snapshot_patch(status_snapshot: &Value) -> Value {
    const OWNED_FIELDS: [&str; 6] = [
        "observation_count",
        "header_observation_count",
        "latest_upstream_limit",
        "learning_confidence",
        "enforcement_active",
        "known_boundary",
    ];
    let Some(snapshot) = status_snapshot.as_object() else {
        return json!({});
    };
    Value::Object(
        OWNED_FIELDS
            .into_iter()
            .filter_map(|field| {
                snapshot
                    .get(field)
                    .cloned()
                    .map(|value| (field.to_string(), value))
            })
            .collect(),
    )
}

pub fn adaptive_enforcement_active(
    learned_rpm_limit: Option<u32>,
    learning_confidence: f64,
) -> bool {
    learned_rpm_limit.is_some() && learning_confidence >= ENFORCEMENT_CONFIDENCE_THRESHOLD
}

pub fn update_utilization_window(
    current_samples: Option<&Value>,
    observed_at_unix_secs: u64,
    utilization: f64,
) -> Vec<UtilizationSample> {
    let mut samples = utilization_samples(current_samples);
    samples.push(UtilizationSample {
        ts: observed_at_unix_secs,
        util: round3(utilization),
    });

    let cutoff_ts = observed_at_unix_secs.saturating_sub(UTILIZATION_WINDOW_SECONDS);
    samples.retain(|sample| sample.ts > cutoff_ts);
    if samples.len() > UTILIZATION_WINDOW_SIZE {
        let keep_from = samples.len() - UTILIZATION_WINDOW_SIZE;
        samples = samples.split_off(keep_from);
    }

    samples
}

pub fn is_in_cooldown(last_429_at_unix_secs: Option<u64>, now_unix_secs: u64) -> bool {
    last_429_at_unix_secs.is_some_and(|last_429_at| {
        now_unix_secs.saturating_sub(last_429_at) < COOLDOWN_AFTER_429_SECS
    })
}

pub fn increase_limit(current_limit: u32, known_boundary: Option<u32>, is_probe: bool) -> u32 {
    let mut new_limit = if is_probe {
        current_limit.saturating_add(1)
    } else {
        current_limit.saturating_add(INCREASE_STEP)
    };
    if let Some(known_boundary) = known_boundary.filter(|_| !is_probe) {
        new_limit = new_limit.min(known_boundary);
    }
    new_limit.min(MAX_RPM_LIMIT).max(current_limit)
}

pub fn trim_history(history: &mut Vec<Map<String, Value>>) {
    if history.len() <= MAX_HISTORY_RECORDS {
        return;
    }

    let mut observations = history
        .iter()
        .filter(|record| record_type(record) == Some("429_observation"))
        .cloned()
        .collect::<Vec<_>>();
    let mut adjustments = history
        .iter()
        .filter(|record| record_type(record) != Some("429_observation"))
        .cloned()
        .collect::<Vec<_>>();

    sort_history_by_timestamp(&mut observations);
    sort_history_by_timestamp(&mut adjustments);

    let mut overflow = history.len() - MAX_HISTORY_RECORDS;
    let trim_adjustments = overflow.min(adjustments.len());
    adjustments.drain(0..trim_adjustments);
    overflow -= trim_adjustments;

    if overflow > 0 {
        observations.drain(0..overflow.min(observations.len()));
    }

    history.clear();
    history.extend(observations);
    history.extend(adjustments);
    sort_history_by_timestamp(history);
}

pub fn sort_history_by_timestamp(history: &mut [Map<String, Value>]) {
    history.sort_by(|left, right| {
        left.get("timestamp")
            .and_then(Value::as_str)
            .cmp(&right.get("timestamp").and_then(Value::as_str))
    });
}

pub fn adaptive_history_records(value: Option<&Value>) -> Vec<Map<String, Value>> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .cloned()
        .collect()
}

pub fn adaptive_history_value(history: &[Map<String, Value>]) -> Option<Value> {
    (!history.is_empty()).then(|| {
        Value::Array(
            history
                .iter()
                .cloned()
                .map(Value::Object)
                .collect::<Vec<_>>(),
        )
    })
}

pub fn utilization_samples(value: Option<&Value>) -> Vec<UtilizationSample> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(|record| {
            Some(UtilizationSample {
                ts: record_u64(record, "ts")?,
                util: record
                    .get("util")
                    .and_then(json_value_as_f64)?
                    .clamp(0.0, 10.0),
            })
        })
        .collect()
}

pub fn utilization_sample_values(samples: &[UtilizationSample]) -> Vec<Value> {
    samples
        .iter()
        .map(|sample| {
            json!({
                "ts": sample.ts,
                "util": round3(sample.util),
            })
        })
        .collect()
}

pub fn average_utilization(samples: &[UtilizationSample]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }

    samples.iter().map(|sample| sample.util).sum::<f64>() / samples.len() as f64
}

pub fn high_utilization_ratio(samples: &[UtilizationSample]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }

    samples
        .iter()
        .filter(|sample| sample.util >= UTILIZATION_THRESHOLD)
        .count() as f64
        / samples.len() as f64
}

pub fn check_consistency(values: &[u32]) -> bool {
    let med = median(values);
    med > 0.0
        && values
            .iter()
            .all(|value| (*value as f64 - med).abs() / med <= OBSERVATION_CONSISTENCY_THRESHOLD)
}

pub fn median(values: &[u32]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }

    let mut sorted = values.iter().map(|value| *value as f64).collect::<Vec<_>>();
    sorted.sort_by(|left, right| left.partial_cmp(right).unwrap_or(Ordering::Equal));
    let midpoint = sorted.len() / 2;
    if sorted.len() % 2 == 0 {
        (sorted[midpoint - 1] + sorted[midpoint]) / 2.0
    } else {
        sorted[midpoint]
    }
}

pub fn clamp_limit(value: f64) -> u32 {
    value
        .floor()
        .clamp(MIN_RPM_LIMIT as f64, MAX_RPM_LIMIT as f64) as u32
}

pub fn record_type(record: &Map<String, Value>) -> Option<&str> {
    record.get("type").and_then(Value::as_str)
}

pub fn record_u32(record: &Map<String, Value>, field: &str) -> Option<u32> {
    record
        .get(field)
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
}

pub fn record_u64(record: &Map<String, Value>, field: &str) -> Option<u64> {
    record.get(field).and_then(Value::as_u64)
}

pub fn json_value_as_f64(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_i64().map(|raw| raw as f64))
        .or_else(|| value.as_u64().map(|raw| raw as f64))
}

pub fn recent_tail<T>(values: &[T], limit: usize) -> &[T] {
    let keep_from = values.len().saturating_sub(limit);
    &values[keep_from..]
}

pub fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

pub fn parse_latest_upstream_limit(headers: Option<&BTreeMap<String, String>>) -> Option<u64> {
    let normalized = headers?
        .iter()
        .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect::<BTreeMap<_, _>>();

    const CANDIDATE_KEYS: &[&str] = &[
        "x-ratelimit-limit-requests",
        "x-ratelimit-limit-request",
        "x-ratelimit-limit",
        "x-rate-limit-limit",
        "ratelimit-limit",
    ];

    for key in CANDIDATE_KEYS {
        if let Some(limit) = normalized
            .get(*key)
            .and_then(|value| parse_limit_header_value(value))
        {
            return Some(limit);
        }
    }

    normalized.iter().find_map(|(key, value)| {
        if !key.contains("ratelimit") || !key.contains("limit") {
            return None;
        }
        if key.contains("token") {
            return None;
        }
        parse_limit_header_value(value)
    })
}

pub fn parse_limit_header_value(raw: &str) -> Option<u64> {
    raw.split([',', ';'])
        .find_map(|part| {
            let digits = part
                .trim()
                .chars()
                .take_while(|ch| ch.is_ascii_digit())
                .collect::<String>();
            (!digits.is_empty())
                .then(|| digits.parse::<u64>().ok())
                .flatten()
        })
        .filter(|value| *value > 0)
}

// ---------------------------------------------------------------------------
// Local failover policy parsing
// ---------------------------------------------------------------------------

pub const RESPONSES_WEBSOCKET_CONFIG_KEY: &str = "responses_websocket";
pub const ROUTING_EXECUTION_POLICY_REPORT_FIELD: &str = "routing_execution_policy";

pub fn routing_execution_policy_from_report_context(
    report_context: Option<&Value>,
) -> Option<aether_routing_core::RoutingExecutionPolicy> {
    report_context
        .and_then(Value::as_object)
        .and_then(|object| object.get(ROUTING_EXECUTION_POLICY_REPORT_FIELD))
        .and_then(|value| serde_json::from_value(value.clone()).ok())
}

pub fn codex_cyber_flag_passthrough_enabled(
    provider_type: &str,
    provider_config: Option<&Value>,
) -> bool {
    if !provider_type.trim().eq_ignore_ascii_case("codex") {
        return false;
    }
    provider_config
        .and_then(|config| config.get("codex"))
        .and_then(Value::as_object)
        .and_then(|codex| {
            codex
                .get("pass_through_cyber_flag_interrupt")
                .or_else(|| codex.get("passthrough_cyber_flag_interrupt"))
                .and_then(Value::as_bool)
        })
        .unwrap_or(true)
}

/// Whether a provider explicitly enables the standard Responses WebSocket
/// bridge. The setting is provider-scoped so rollout remains opt-in per
/// verified upstream.
pub fn responses_websocket_enabled(provider_config: Option<&Value>) -> bool {
    provider_config
        .and_then(|config| config.get(RESPONSES_WEBSOCKET_CONFIG_KEY))
        .and_then(Value::as_object)
        .and_then(|responses| responses.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

pub fn parse_status_code_list(value: &Value) -> BTreeSet<u16> {
    value
        .as_array()
        .into_iter()
        .flat_map(|values| values.iter())
        .filter_map(|value| parse_u64_value(value).and_then(|value| u16::try_from(value).ok()))
        .collect()
}

pub fn parse_status_code_set(rules: &Map<String, Value>, keys: &[&str]) -> BTreeSet<u16> {
    keys.iter()
        .filter_map(|key| rules.get(*key))
        .filter_map(Value::as_array)
        .flat_map(|values| values.iter())
        .filter_map(|value| parse_u64_value(value).and_then(|value| u16::try_from(value).ok()))
        .collect()
}

pub fn parse_u64_value(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|value| u64::try_from(value).ok()))
}

// ---------------------------------------------------------------------------
// Attempt identity and same-key retry indexing
// ---------------------------------------------------------------------------

pub const SCHEDULER_AFFINITY_EPOCH_REPORT_FIELD: &str = "scheduler_affinity_epoch";
pub const ROUTING_POOL_POLICY_OVERRIDE_REPORT_FIELD: &str = "routing_pool_policy_override";
pub const POOL_KEY_LEASE_KEY_REPORT_FIELD: &str = "pool_key_lease_key";
pub const POOL_KEY_LEASE_OWNER_REPORT_FIELD: &str = "pool_key_lease_owner";
pub const POOL_KEY_LEASE_TOKEN_REPORT_FIELD: &str = "pool_key_lease_token";
pub const POOL_KEY_LEASE_FENCING_REPORT_FIELD: &str = "pool_key_lease_fencing_token";
pub const POOL_KEY_LEASE_TTL_MS_REPORT_FIELD: &str = "pool_key_lease_ttl_ms";

/// Pool-expanded keys encode `pool_key_index * STRIDE + retry_index` into the
/// persisted `retry_index` so a pool group's keys stay ordered in one candidate
/// slot. Same-key retries on a pool key are therefore bounded by the stride.
pub const POOL_KEY_RETRY_INDEX_STRIDE: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionAttemptIdentity {
    pub candidate_index: u32,
    pub retry_index: u32,
    pub pool_key_index: Option<u32>,
}

impl ExecutionAttemptIdentity {
    pub const fn new(candidate_index: u32, retry_index: u32) -> Self {
        Self {
            candidate_index,
            retry_index,
            pool_key_index: None,
        }
    }

    pub const fn with_pool_key_index(mut self, pool_key_index: Option<u32>) -> Self {
        self.pool_key_index = pool_key_index;
        self
    }
}

/// Retry index of the next same-key attempt, or `None` when the sticky-key budget for
/// this candidate is used up.
///
/// Only the first-ranked candidate (index `0`, the cache-affinity sticky key) is retried
/// on the same key; every later candidate gets exactly one attempt so that failover keeps
/// advancing. `sticky_key_attempts` is the total attempt count on that key: `2` means one
/// retry, `0` and `1` mean none. There is no upper bound, because attempts are derived one
/// at a time after each failure and never materialized ahead of time.
///
/// Inside a pool group only the first key (`pool_key_index == 0`) is sticky, and its
/// retries stay below `POOL_KEY_RETRY_INDEX_STRIDE` so the encoded retry index never
/// collides with the next pool key.
pub fn next_same_key_retry_index(
    identity: ExecutionAttemptIdentity,
    sticky_key_attempts: Option<u32>,
) -> Option<u32> {
    if identity.candidate_index != 0 {
        return None;
    }
    let pool_limit = match identity.pool_key_index {
        None => u32::MAX,
        Some(0) => POOL_KEY_RETRY_INDEX_STRIDE,
        Some(_) => return None,
    };
    let budget = sticky_key_attempts.unwrap_or(aether_routing_core::DEFAULT_STICKY_KEY_ATTEMPTS);
    let attempts_so_far = identity.retry_index.checked_add(1)?;
    if attempts_so_far >= budget || attempts_so_far >= pool_limit {
        return None;
    }
    Some(attempts_so_far)
}

// ---------------------------------------------------------------------------
// Pool, score and report-context classifiers
// ---------------------------------------------------------------------------

const CODEX_WEBSOCKET_RATE_LIMITS_REPORT_CONTEXT_FIELD: &str = "codex_websocket_rate_limits";

pub fn pool_distribution_mode_preset(preset: &str) -> bool {
    matches!(preset, "cache_affinity" | "load_balance" | "single_account")
}

pub fn pool_oauth_reason_has_tag(reason: &str, tag: &str) -> bool {
    reason
        .lines()
        .map(str::trim)
        .any(|line| line.starts_with(tag))
}

pub fn pool_score_delta_for_status(status_code: u16) -> i32 {
    match status_code {
        401 | 403 => -2_000,
        402 => -1_000,
        429 => -500,
        500..=599 => -300,
        _ => -100,
    }
}

pub fn error_body_indicates_quota_exhaustion(error_body: Option<&str>) -> bool {
    let body = error_body.unwrap_or_default().to_ascii_lowercase();
    [
        "quota exhausted",
        "quota_exhausted",
        "quota exceeded",
        "quota_exceeded",
        "insufficient_quota",
        "resource exhausted",
        "resource has been exhausted",
        "resource_exhausted",
        "usage_limit_reached",
        "limit_reached",
        "quota limit reached",
        "credits exhausted",
        "insufficient credits",
    ]
    .iter()
    .any(|marker| body.contains(marker))
}

pub fn bearer_access_token(authorization: &str) -> Option<&str> {
    let mut parts = authorization.split_ascii_whitespace();
    let scheme = parts.next()?;
    let token = parts.next()?;
    (scheme.eq_ignore_ascii_case("bearer") && parts.next().is_none()).then_some(token)
}

pub fn local_candidate_failure_should_invalidate_affinity(
    classification: LocalFailoverClassification,
    status_code: u16,
) -> bool {
    if status_code < 400 {
        return false;
    }

    match classification {
        LocalFailoverClassification::RetrySuccessPattern
        | LocalFailoverClassification::RetryStatusCode
        | LocalFailoverClassification::RetryUpstreamFailure => true,
        LocalFailoverClassification::UseDefault | LocalFailoverClassification::StopStatusCode => {
            status_code >= 500
        }
        LocalFailoverClassification::StopErrorPattern
        | LocalFailoverClassification::StopExecutionError
        | LocalFailoverClassification::StopCyberPolicy => false,
    }
}

pub fn local_candidate_failure_should_invalidate_affinity_for_provider(
    provider_api_format: &str,
    classification: LocalFailoverClassification,
    status_code: u16,
) -> bool {
    if !local_candidate_failure_should_invalidate_affinity(classification, status_code) {
        return false;
    }
    if !provider_api_format
        .trim()
        .eq_ignore_ascii_case("claude:messages")
    {
        return true;
    }

    // Only `retry_action` and `failure_scope` are read here, so the exhaustion
    // switch is irrelevant to this decision.
    let disposition =
        classify_failure_disposition(provider_api_format, classification, status_code, true);
    !(disposition.retry_action == FailureRetryAction::Stop
        && disposition.failure_scope == FailureScope::None)
}

pub fn local_candidate_failure_should_apply_key_effects(
    provider_api_format: &str,
    classification: LocalFailoverClassification,
    status_code: u16,
) -> bool {
    if !provider_api_format
        .trim()
        .eq_ignore_ascii_case("claude:messages")
    {
        return true;
    }

    matches!(
        classify_failure_disposition(provider_api_format, classification, status_code, true)
            .failure_scope,
        FailureScope::Credential
    )
}

pub fn local_candidate_failure_should_record_pool_error(
    classification: LocalFailoverClassification,
    status_code: u16,
) -> bool {
    if status_code == 400 {
        return false;
    }

    local_candidate_failure_should_invalidate_affinity(classification, status_code)
}

pub fn claude_code_quota_headers_reportable(status_code: u16) -> bool {
    // Real limit 429s carry the unified headers (fingerprint-rejection 429s do not, and then
    // the parser finds nothing to record).
    (200..300).contains(&status_code) || status_code == 429
}

pub fn upstream_metadata_namespace_value(
    upstream_metadata: Option<&Value>,
    namespace: &str,
) -> Option<Value> {
    upstream_metadata
        .and_then(Value::as_object)
        .and_then(|metadata| metadata.get(namespace))
        .cloned()
}

pub fn report_context_key_id(report_context: Option<&Value>) -> Option<String> {
    report_context
        .and_then(|context| context.get("key_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

pub fn report_context_string<'a>(report_context: Option<&'a Value>, key: &str) -> Option<&'a str> {
    report_context_string_field(report_context, key)
}

pub fn report_context_string_field<'a>(
    report_context: Option<&'a Value>,
    field: &str,
) -> Option<&'a str> {
    report_context
        .and_then(|context| context.get(field))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub fn report_context_u64_field(report_context: Option<&Value>, field: &str) -> Option<u64> {
    report_context
        .and_then(|context| context.get(field))
        .and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_str().and_then(|value| value.parse::<u64>().ok()))
        })
}

pub fn report_context_provider_response_headers(
    report_context: Option<&Value>,
) -> Option<BTreeMap<String, String>> {
    let headers = report_context
        .and_then(|context| context.get("provider_response_headers"))
        .and_then(Value::as_object)?;
    let mut out = BTreeMap::new();
    for (key, value) in headers {
        let Some(value) = value.as_str() else {
            continue;
        };
        out.insert(key.clone(), value.to_string());
    }
    (!out.is_empty()).then_some(out)
}

pub fn codex_websocket_quota_from_report_context(report_context: Option<&Value>) -> Option<Value> {
    report_context
        .and_then(|context| context.get(CODEX_WEBSOCKET_RATE_LIMITS_REPORT_CONTEXT_FIELD))
        .filter(|value| value.as_object().is_some_and(|object| !object.is_empty()))
        .cloned()
}

pub fn merge_metadata_object(
    current: Option<&Value>,
    section_key: &str,
    section_value: Value,
) -> Option<Value> {
    let mut merged = current
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    merged.insert(section_key.to_string(), section_value);
    Some(Value::Object(merged))
}

pub fn quota_status_snapshot_patch(status_snapshot: Option<&Value>) -> Value {
    let mut patch = serde_json::Map::new();
    if let Some(quota) = status_snapshot
        .and_then(Value::as_object)
        .and_then(|snapshot| snapshot.get("quota"))
        .cloned()
    {
        patch.insert("quota".to_string(), quota);
    }
    Value::Object(patch)
}

// ---------------------------------------------------------------------------
// Codex quota breaker key derivation
// ---------------------------------------------------------------------------

const CODEX_QUOTA_BREAKER_KEY_PREFIX: &str = "aether:codex:quota-breaker:v1";

pub fn codex_quota_breaker_keys_from_report_context(report_context: Option<&Value>) -> Vec<String> {
    let key_id = report_context
        .and_then(|context| context.get("key_id"))
        .and_then(Value::as_str);
    let account_id = report_context
        .and_then(|context| context.get("provider_request_headers"))
        .and_then(Value::as_object)
        .and_then(account_id_from_header_object);
    codex_quota_breaker_keys(key_id, account_id)
}

pub fn codex_quota_breaker_keys(key_id: Option<&str>, account_id: Option<&str>) -> Vec<String> {
    let mut keys = Vec::with_capacity(2);
    if let Some(account_id) = normalize_identifier(account_id) {
        keys.push(codex_quota_breaker_runtime_key("account", account_id));
    }
    if let Some(key_id) = normalize_identifier(key_id) {
        keys.push(codex_quota_breaker_runtime_key("key", key_id));
    }
    keys
}

pub fn codex_quota_breaker_runtime_key(scope: &str, identifier: &str) -> String {
    format!(
        "{CODEX_QUOTA_BREAKER_KEY_PREFIX}:{scope}:{}",
        opaque_identifier(identifier)
    )
}

pub fn opaque_identifier(identifier: &str) -> String {
    let digest = Sha256::digest(identifier.as_bytes());
    let mut encoded = String::with_capacity(digest.len().saturating_mul(2));
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

pub fn normalize_identifier(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

pub fn codex_account_id_from_headers(headers: &BTreeMap<String, String>) -> Option<&str> {
    headers.iter().find_map(|(name, value)| {
        name.trim()
            .eq_ignore_ascii_case("chatgpt-account-id")
            .then_some(value.as_str())
            .and_then(|value| normalize_identifier(Some(value)))
    })
}

pub fn account_id_from_header_object(headers: &Map<String, Value>) -> Option<&str> {
    headers.iter().find_map(|(name, value)| {
        name.trim()
            .eq_ignore_ascii_case("chatgpt-account-id")
            .then(|| value.as_str())
            .flatten()
            .and_then(|value| normalize_identifier(Some(value)))
    })
}

// ---------------------------------------------------------------------------
// Upstream-response report context and header masking
// ---------------------------------------------------------------------------

pub fn build_local_error_flow_metadata(
    status_code: u16,
    response_text: Option<&str>,
    analysis: LocalFailoverAnalysis,
) -> Value {
    let safe_to_expose = matches!(
        analysis.classification,
        LocalFailoverClassification::StopStatusCode
            | LocalFailoverClassification::StopErrorPattern
            | LocalFailoverClassification::StopExecutionError
            | LocalFailoverClassification::StopCyberPolicy
    );
    let propagation = match analysis.decision {
        LocalFailoverDecision::RetryNextCandidate => "suppressed",
        LocalFailoverDecision::StopLocalFailover if safe_to_expose => "converted",
        LocalFailoverDecision::StopLocalFailover => "suppressed",
        LocalFailoverDecision::UseDefault if status_code >= 400 => "passthrough",
        LocalFailoverDecision::UseDefault => "none",
    };
    json!({
        "stage": "candidate",
        "source": "upstream_response",
        "status_code": status_code,
        "classification": analysis.classification.as_str(),
        "decision": analysis.decision.as_str(),
        "retryable": matches!(analysis.decision, LocalFailoverDecision::RetryNextCandidate),
        "safe_to_expose": safe_to_expose,
        "propagation": propagation,
        "message": local_failover_error_message(response_text),
    })
}

pub fn with_error_flow_report_context(
    report_context: Option<&Value>,
    error_flow: Value,
) -> Option<Value> {
    let mut object = report_context?.as_object()?.clone();
    if !object.contains_key("analytics_failure")
        && error_flow.get("source").and_then(Value::as_str) == Some("upstream_response")
        && error_flow
            .get("status_code")
            .and_then(Value::as_u64)
            .is_some_and(|status| status >= 400)
    {
        object.insert("analytics_failure".into(), json!({
            "origin": "upstream", "stage": "response", "reason": "upstream_response_error", "schema_version": 1,
        }));
    }
    object.insert("error_flow".to_string(), error_flow);
    Some(Value::Object(object))
}

pub fn with_upstream_response_report_context(
    report_context: Option<&Value>,
    status_code: u16,
    headers: Option<&BTreeMap<String, String>>,
    body: Option<&Value>,
    body_ref: Option<&str>,
    body_state: Option<&str>,
) -> Option<Value> {
    let mut object = report_context?.as_object()?.clone();
    let mut upstream_response = serde_json::Map::new();
    upstream_response.insert("status_code".to_string(), json!(status_code));
    if let Some(headers) = headers {
        upstream_response.insert("headers".to_string(), trace_headers_to_json(headers));
    }
    if let Some(body) = body {
        upstream_response.insert("body".to_string(), body.clone());
    }
    if let Some(body_ref) = body_ref {
        upstream_response.insert("body_ref".to_string(), json!(body_ref));
    }
    if let Some(body_state) = body_state {
        upstream_response.insert("body_state".to_string(), json!(body_state));
    }
    object.insert(
        "upstream_response".to_string(),
        Value::Object(upstream_response),
    );
    Some(Value::Object(object))
}

pub fn trace_headers_to_json(headers: &BTreeMap<String, String>) -> Value {
    Value::Object(Map::from_iter(headers.iter().map(|(key, value)| {
        (
            key.clone(),
            Value::String(mask_trace_header_value(key, value)),
        )
    })))
}

pub fn mask_trace_header_value(name: &str, value: &str) -> String {
    if !trace_header_is_sensitive(name) {
        return value.to_string();
    }
    if value.len() <= 8 {
        return "****".to_string();
    }
    let prefix = value.chars().take(4).collect::<String>();
    let suffix = value
        .chars()
        .rev()
        .take(4)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    format!("{prefix}****{suffix}")
}

pub fn trace_header_is_sensitive(name: &str) -> bool {
    [
        "authorization",
        "x-api-key",
        "api-key",
        "x-goog-api-key",
        "cookie",
        "set-cookie",
        "proxy-authorization",
    ]
    .iter()
    .any(|candidate| name.trim().eq_ignore_ascii_case(candidate))
}
