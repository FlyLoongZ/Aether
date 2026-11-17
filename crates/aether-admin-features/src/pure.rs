//! Pure helpers this family needs that have no host dependency.
//!
//! `decode_base64_body_with_limit` keeps only the `Option` shape its callers match on; the
//! bounds themselves come from [`aether_http::scoped_body_limit`], which owns the protocol.

/// Decode a bounded base64 body; the caller only asks "can this be read", so both failures are
/// `None`.
pub(crate) fn decode_base64_body_with_limit(
    body_base64: &str,
    decoded_limit: usize,
) -> Option<Vec<u8>> {
    aether_http::scoped_body_limit::decode_base64_body_with_limit(body_base64, decoded_limit).ok()
}

#[cfg(test)]
mod tests {
    use super::decode_base64_body_with_limit;

    #[test]
    fn base64_body_is_rejected_before_an_oversized_allocation() {
        let limit = 8;
        let encoded_limit =
            aether_provider_transport::execution_pure::maximum_base64_len_for_decoded_limit(limit);
        assert_eq!(
            decode_base64_body_with_limit(&"A".repeat(encoded_limit + 1), limit),
            None
        );
        assert_eq!(
            decode_base64_body_with_limit("AQID", limit),
            Some(vec![1, 2, 3])
        );
    }

    #[test]
    fn base64_body_is_rejected_when_the_decoded_length_exceeds_the_limit() {
        // "AQIDBA==" decodes to four bytes; the encoded text is short enough to
        // pass the pre-check, so only the post-check can reject it.
        assert_eq!(decode_base64_body_with_limit("AQIDBA==", 3), None);
        assert_eq!(
            decode_base64_body_with_limit("AQIDBA==", 4),
            Some(vec![1, 2, 3, 4])
        );
    }
}
