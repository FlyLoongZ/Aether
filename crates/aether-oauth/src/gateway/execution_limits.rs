//! Bounded-body helpers the OAuth HTTP executor needs when it goes through the host execution
//! runtime.
//!
//! `aether-provider-transport`, where the shared copies live, depends on this crate, so importing
//! it back would close a dependency cycle, and `aether-http` does not carry these three helpers
//! either.
//!
//! The bodies here must stay identical to the shared ones.
//! [`with_upstream_response_body_limit`] writes the same
//! `x-aether-execution-response-body-limit-bytes` header with the same clamp, and
//! [`crate::oauth_pure::OAUTH_RESPONSE_BODY_LIMIT_BYTES`] (4 MiB) sits inside the accepted range,
//! so the value is never clamped. [`maximum_base64_len_for_decoded_limit`] is the same integer
//! arithmetic; [`decode_base64_body_with_limit`] is the same pre-decode length check, the same
//! `STANDARD` alphabet and the same post-decode check.
//!
//! Nothing here touches host state, so none of it belongs on
//! [`super::ports::ExecutionRuntimeHost`].

use aether_contracts::ExecutionPlan;
use base64::{engine::general_purpose::STANDARD, Engine as _};

use crate::core::OAuthError;

/// Execution header carrying a scoped upstream response-body limit.
///
/// Mirrors `aether_provider_transport::execution_pure::EXECUTION_RESPONSE_BODY_LIMIT_HEADER`;
/// it cannot be imported from there (cycle) and is not in `aether-contracts`.
pub const EXECUTION_RESPONSE_BODY_LIMIT_HEADER: &str =
    "x-aether-execution-response-body-limit-bytes";

/// Default scoped limit used when a caller passes `0`.
const DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES: usize = 8 * 1024 * 1024;
/// Smallest accepted scoped limit.
const MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES: usize = 64 * 1024;
/// Largest accepted scoped limit.
const MAX_SCOPED_RESPONSE_BODY_LIMIT_BYTES: usize = 64 * 1024 * 1024;

/// Clone `plan` with its scoped upstream response-body limit replaced by
/// `limit_bytes`.
pub fn with_upstream_response_body_limit(
    plan: &ExecutionPlan,
    limit_bytes: usize,
) -> ExecutionPlan {
    let mut bounded_plan = plan.clone();
    bounded_plan
        .headers
        .retain(|name, _| !name.eq_ignore_ascii_case(EXECUTION_RESPONSE_BODY_LIMIT_HEADER));
    bounded_plan.headers.insert(
        EXECUTION_RESPONSE_BODY_LIMIT_HEADER.to_string(),
        normalize_scoped_response_body_limit(limit_bytes)
            .unwrap_or(DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES)
            .to_string(),
    );
    bounded_plan
}

fn normalize_scoped_response_body_limit(limit_bytes: usize) -> Option<usize> {
    (limit_bytes > 0).then_some(limit_bytes.clamp(
        MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
        MAX_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
    ))
}

/// The longest base64 text that can decode to at most `decoded_limit` bytes.
///
/// Checked *before* decoding, because the decoder sizes its allocation from the
/// input text length.
pub fn maximum_base64_len_for_decoded_limit(decoded_limit: usize) -> usize {
    decoded_limit
        .checked_add(2)
        .and_then(|value| value.checked_div(3))
        .and_then(|value| value.checked_mul(4))
        .unwrap_or(usize::MAX)
}

/// Decode a base64 body only after enforcing `decoded_limit`.
///
/// Both boundaries are checked: the encoded length prevents an
/// attacker-controlled allocation, and the decoded length covers padding and
/// decoder edge cases.
pub fn decode_base64_body_with_limit(
    body_base64: &str,
    decoded_limit: usize,
) -> Result<Vec<u8>, OAuthError> {
    if body_base64.len() > maximum_base64_len_for_decoded_limit(decoded_limit) {
        return Err(OAuthError::Transport(format!(
            "OAuth execution body exceeds {decoded_limit} bytes"
        )));
    }

    let bytes = STANDARD
        .decode(body_base64)
        .map_err(|_| OAuthError::transport("OAuth execution body is not valid base64"))?;
    if bytes.len() > decoded_limit {
        return Err(OAuthError::Transport(format!(
            "OAuth execution body exceeds {decoded_limit} bytes"
        )));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{
        decode_base64_body_with_limit, maximum_base64_len_for_decoded_limit,
        with_upstream_response_body_limit, EXECUTION_RESPONSE_BODY_LIMIT_HEADER,
    };
    use crate::oauth_pure::OAUTH_RESPONSE_BODY_LIMIT_BYTES;

    fn unbounded_plan() -> aether_contracts::ExecutionPlan {
        aether_contracts::ExecutionPlan {
            request_id: "plan".to_string(),
            candidate_id: None,
            provider_name: Some("oauth".to_string()),
            provider_id: String::new(),
            endpoint_id: String::new(),
            key_id: String::new(),
            method: "POST".to_string(),
            url: "https://oauth.example.test/token".to_string(),
            headers: Default::default(),
            content_type: None,
            content_encoding: None,
            body: aether_contracts::RequestBody::from_json(serde_json::json!({})),
            stream: false,
            client_api_format: "oauth:exchange".to_string(),
            provider_api_format: "oauth:exchange".to_string(),
            model_name: None,
            proxy: None,
            transport_profile: None,
            timeouts: None,
        }
    }

    #[test]
    fn scoped_body_limit_header_is_replaced_not_appended() {
        let mut plan = unbounded_plan();
        plan.headers.insert(
            EXECUTION_RESPONSE_BODY_LIMIT_HEADER.to_string(),
            "1".to_string(),
        );

        let bounded = with_upstream_response_body_limit(&plan, OAUTH_RESPONSE_BODY_LIMIT_BYTES);

        // 4 MiB is inside the accepted range, so it is written verbatim.
        assert_eq!(
            bounded.headers.get(EXECUTION_RESPONSE_BODY_LIMIT_HEADER),
            Some(&OAUTH_RESPONSE_BODY_LIMIT_BYTES.to_string())
        );
        assert_eq!(
            bounded
                .headers
                .keys()
                .filter(|name| name.eq_ignore_ascii_case(EXECUTION_RESPONSE_BODY_LIMIT_HEADER))
                .count(),
            1
        );
    }

    #[test]
    fn base64_decode_rejects_oversized_encoded_and_decoded_bodies() {
        let exact = "AAAA";
        assert_eq!(
            decode_base64_body_with_limit(exact, 3).expect("exact decoded limit should pass"),
            vec![0u8; 3]
        );

        let encoded_limit = maximum_base64_len_for_decoded_limit(2);
        let encoded_too_large = "A".repeat(encoded_limit + 1);
        assert!(decode_base64_body_with_limit(&encoded_too_large, 2).is_err());

        assert!(decode_base64_body_with_limit(exact, 2).is_err());
        assert!(decode_base64_body_with_limit("!!!!", 3).is_err());
    }
}
