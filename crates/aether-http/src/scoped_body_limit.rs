//! The scoped upstream response-body limit and the base64 arithmetic that bounds it.
//!
//! One header carries a per-plan body limit from whoever builds the plan to whoever
//! performs the request. Writer and reader must agree on three things: the header name,
//! the accepted range, and the rule that `0` means the default. Divergence does not fail
//! loudly — the reader would fall back to the global limit, and the header would stop
//! being filtered out of the upstream request. So both ends take these values from here.
//!
//! The two base64 helpers bound a body before and after decoding. The pre-decode check
//! exists because the decoder sizes its allocation from the input text length, so the
//! text length has to be capped first; the post-decode check covers padding and decoder
//! edge cases that make the first bound optimistic.

use aether_contracts::ExecutionPlan;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

/// Execution header carrying a scoped upstream response-body limit.
pub const EXECUTION_RESPONSE_BODY_LIMIT_HEADER: &str =
    "x-aether-execution-response-body-limit-bytes";

/// Limit used when a caller asks for `0`.
pub const DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES: usize = 8 * 1024 * 1024;
/// Smallest limit we accept.
pub const MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES: usize = 64 * 1024;
/// Largest limit we accept.
pub const MAX_SCOPED_RESPONSE_BODY_LIMIT_BYTES: usize = 64 * 1024 * 1024;

/// Failure of [`decode_base64_body_with_limit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopedBodyLimitError {
    /// The body, encoded or decoded, is larger than the limit.
    TooLarge { limit_bytes: usize },
    /// The text is not standard base64; the payload is the decoder's own diagnosis.
    NotBase64(base64::DecodeError),
}

impl std::fmt::Display for ScopedBodyLimitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { limit_bytes } => {
                write!(formatter, "response body exceeds {limit_bytes} bytes")
            }
            Self::NotBase64(error) => {
                write!(formatter, "response body is not valid base64: {error}")
            }
        }
    }
}

impl std::error::Error for ScopedBodyLimitError {}

/// Clamp a requested limit into the accepted range; `0` means "no preference".
pub fn normalize_scoped_response_body_limit(limit_bytes: usize) -> Option<usize> {
    (limit_bytes > 0).then_some(limit_bytes.clamp(
        MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
        MAX_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
    ))
}

/// Read a limit back from a header value: parse, convert, clamp.
pub fn parse_scoped_response_body_limit(value: &str) -> Option<usize> {
    let raw_limit = value.trim().parse::<u64>().ok()?;
    usize::try_from(raw_limit)
        .ok()
        .and_then(normalize_scoped_response_body_limit)
}

/// Write the limit into `plan`'s headers, replacing any existing value.
pub fn apply_upstream_response_body_limit(plan: &mut ExecutionPlan, limit_bytes: usize) {
    plan.headers
        .retain(|name, _| !name.eq_ignore_ascii_case(EXECUTION_RESPONSE_BODY_LIMIT_HEADER));
    plan.headers.insert(
        EXECUTION_RESPONSE_BODY_LIMIT_HEADER.to_string(),
        normalize_scoped_response_body_limit(limit_bytes)
            .unwrap_or(DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES)
            .to_string(),
    );
}

/// [`apply_upstream_response_body_limit`] on a copy of `plan`.
pub fn with_upstream_response_body_limit(
    plan: &ExecutionPlan,
    limit_bytes: usize,
) -> ExecutionPlan {
    let mut bounded_plan = plan.clone();
    apply_upstream_response_body_limit(&mut bounded_plan, limit_bytes);
    bounded_plan
}

/// The limit a request actually gets: the plan's scoped value, or `global_limit` when
/// the plan carries none. The scoped value can only lower the global one.
pub fn effective_response_body_limit_bytes(
    raw_scoped_limit: Option<&str>,
    global_limit: usize,
) -> usize {
    let Some(raw_scoped_limit) = raw_scoped_limit else {
        return global_limit;
    };
    parse_scoped_response_body_limit(raw_scoped_limit)
        .unwrap_or(DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES)
        .min(global_limit)
}

/// The longest base64 text that can decode to at most `decoded_limit` bytes.
pub fn maximum_base64_len_for_decoded_limit(decoded_limit: usize) -> usize {
    decoded_limit
        .checked_add(2)
        .and_then(|value| value.checked_div(3))
        .and_then(|value| value.checked_mul(4))
        .unwrap_or(usize::MAX)
}

/// Decode standard base64 only after both the encoded and the decoded length are bounded.
pub fn decode_base64_body_with_limit(
    body_base64: &str,
    decoded_limit: usize,
) -> Result<Vec<u8>, ScopedBodyLimitError> {
    if body_base64.len() > maximum_base64_len_for_decoded_limit(decoded_limit) {
        return Err(ScopedBodyLimitError::TooLarge {
            limit_bytes: decoded_limit,
        });
    }
    let bytes = STANDARD
        .decode(body_base64)
        .map_err(ScopedBodyLimitError::NotBase64)?;
    if bytes.len() > decoded_limit {
        return Err(ScopedBodyLimitError::TooLarge {
            limit_bytes: decoded_limit,
        });
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{
        decode_base64_body_with_limit, effective_response_body_limit_bytes,
        maximum_base64_len_for_decoded_limit, normalize_scoped_response_body_limit,
        parse_scoped_response_body_limit, ScopedBodyLimitError,
        DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES, MAX_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
        MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
    };

    #[test]
    fn zero_asks_for_the_default_and_out_of_range_values_are_clamped() {
        assert_eq!(normalize_scoped_response_body_limit(0), None);
        assert_eq!(
            normalize_scoped_response_body_limit(1),
            Some(MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES)
        );
        assert_eq!(
            normalize_scoped_response_body_limit(usize::MAX),
            Some(MAX_SCOPED_RESPONSE_BODY_LIMIT_BYTES)
        );
        assert_eq!(
            parse_scoped_response_body_limit(" 0 "),
            None,
            "a written 0 is not a limit"
        );
        assert_eq!(parse_scoped_response_body_limit("not a number"), None);
    }

    #[test]
    fn a_scoped_limit_may_only_lower_the_global_one() {
        let raw = DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES;
        assert_eq!(
            effective_response_body_limit_bytes(None, raw),
            raw,
            "no header means the global limit"
        );
        assert_eq!(
            effective_response_body_limit_bytes(Some("4194304"), raw),
            4194304
        );
        assert_eq!(
            effective_response_body_limit_bytes(Some("1"), raw),
            MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
            "a scoped value below the floor is raised, not honoured"
        );
        assert_eq!(
            effective_response_body_limit_bytes(Some(&raw.to_string()), 1024),
            1024,
            "the global limit wins when it is smaller"
        );
    }

    #[test]
    fn base64_decode_rejects_oversized_encoded_and_decoded_bodies() {
        assert_eq!(
            decode_base64_body_with_limit("AAAA", 3).expect("exact limit should pass"),
            vec![0u8; 3]
        );

        let encoded_limit = maximum_base64_len_for_decoded_limit(2);
        let encoded_too_large = "A".repeat(encoded_limit + 1);
        assert_eq!(
            decode_base64_body_with_limit(&encoded_too_large, 2),
            Err(ScopedBodyLimitError::TooLarge { limit_bytes: 2 })
        );
        assert_eq!(
            decode_base64_body_with_limit("AAAA", 2),
            Err(ScopedBodyLimitError::TooLarge { limit_bytes: 2 }),
            "the encoded length passes but the decoded length does not"
        );
        assert!(matches!(
            decode_base64_body_with_limit("!!!!", 3),
            Err(ScopedBodyLimitError::NotBase64(_))
        ));
    }
}
