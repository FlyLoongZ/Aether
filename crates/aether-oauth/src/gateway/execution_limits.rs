//! The bounded-body helpers the OAuth HTTP executor uses when it goes through the host
//! execution runtime.
//!
//! The limit protocol itself lives in [`aether_http::scoped_body_limit`], so the header this
//! executor writes is read back by the same functions that the provider path uses. Only the
//! error type stays local: an OAuth transport failure is what its callers match on, and the
//! shared helper has no business knowing that.

use crate::core::OAuthError;

pub use aether_http::scoped_body_limit::{
    maximum_base64_len_for_decoded_limit, with_upstream_response_body_limit, ScopedBodyLimitError,
    EXECUTION_RESPONSE_BODY_LIMIT_HEADER,
};

/// [`aether_http::scoped_body_limit::decode_base64_body_with_limit`] with OAuth wording.
pub fn decode_base64_body_with_limit(
    body_base64: &str,
    decoded_limit: usize,
) -> Result<Vec<u8>, OAuthError> {
    aether_http::scoped_body_limit::decode_base64_body_with_limit(body_base64, decoded_limit)
        .map_err(|error| match error {
            ScopedBodyLimitError::TooLarge { limit_bytes } => {
                OAuthError::Transport(format!("OAuth execution body exceeds {limit_bytes} bytes"))
            }
            ScopedBodyLimitError::NotBase64(_) => {
                OAuthError::transport("OAuth execution body is not valid base64")
            }
        })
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
