//! Pure helpers this family needs that have no host dependency.
//!
//! `decode_base64_body_with_limit` is copied from
//! `apps/aether-gateway/src/execution_runtime/transport.rs`, which keeps its copy
//! for the stream path. The length arithmetic is not copied:
//! `aether_provider_transport::execution_pure::maximum_base64_len_for_decoded_limit`
//! is its single source, so the copies cannot disagree about how much text fits a
//! limit. Both copies should move next to that arithmetic in
//! `aether-provider-transport`.

use base64::Engine as _;

/// Decode a body carried in an execution result only after enforcing a decoded-size bound.
/// Both representations are checked: the encoded check prevents an attacker-controlled
/// allocation (a base64 decoder sizes its allocation from the *text* length), the decoded one
/// covers padding; `None` is both failures, since the caller only asks "can this be read".
pub(crate) fn decode_base64_body_with_limit(
    body_base64: &str,
    decoded_limit: usize,
) -> Option<Vec<u8>> {
    if body_base64.len()
        > aether_provider_transport::execution_pure::maximum_base64_len_for_decoded_limit(
            decoded_limit,
        )
    {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(body_base64)
        .ok()?;
    (bytes.len() <= decoded_limit).then_some(bytes)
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
