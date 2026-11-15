//! The final client response header pipeline now lives in
//! `aether-provider-transport`, so `ai_serving` and `execution_runtime` no
//! longer have to reference each other to reach it.
//!
//! What remains here is the app-side import path (`execution_runtime::...`) and
//! the tests that need a real [`crate::AppState`] as the endpoint rules source.

pub(crate) use aether_provider_transport::client_response_headers::{
    prepare_client_response_headers, prepare_final_client_headers, ClientResponseBodyMode,
    ResponseHeaderContext,
};
// Only the representation-normalization tests below call this directly; every
// production path reaches it through `prepare_client_response_headers`.
#[cfg(test)]
pub(crate) use aether_provider_transport::client_response_headers::normalize_content_headers;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn headers() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("content-type".to_string(), "application/json".to_string()),
            ("content-encoding".to_string(), "gzip".to_string()),
            ("content-length".to_string(), "999".to_string()),
            ("x-provider-id".to_string(), "abc".to_string()),
        ])
    }

    #[test]
    fn upstream_bytes_keep_representation_headers() {
        let mut value = headers();
        normalize_content_headers(&mut value, ClientResponseBodyMode::UpstreamBytes);
        assert_eq!(value, headers());
    }

    #[test]
    fn rebuilt_json_drops_stale_encoding_and_length() {
        let mut value = headers();
        normalize_content_headers(&mut value, ClientResponseBodyMode::RebuiltJson);
        assert_eq!(value["content-type"], "application/json");
        assert!(!value.contains_key("content-encoding"));
        assert!(!value.contains_key("content-length"));
        assert_eq!(value["x-provider-id"], "abc");
    }

    #[test]
    fn rebuilt_sse_sets_event_stream_content_type() {
        let mut value = headers();
        normalize_content_headers(&mut value, ClientResponseBodyMode::RebuiltSse);
        assert_eq!(value["content-type"], "text/event-stream");
        assert!(!value.contains_key("content-encoding"));
        assert!(!value.contains_key("content-length"));
    }

    #[test]
    fn empty_body_drops_representation_headers() {
        let mut value = headers();
        normalize_content_headers(&mut value, ClientResponseBodyMode::Empty);
        assert!(!value.contains_key("content-encoding"));
        assert!(!value.contains_key("content-length"));
        assert_eq!(value["content-type"], "application/json");
    }

    #[tokio::test]
    async fn prepared_headers_are_the_ones_that_survive_the_client_boundary() {
        let state = crate::AppState::new().expect("state should build");
        let headers = BTreeMap::from([
            ("content-type".to_string(), "application/json".to_string()),
            (
                "location".to_string(),
                "https://provider.example".to_string(),
            ),
            ("set-cookie".to_string(), "session=provider".to_string()),
            ("access-control-allow-origin".to_string(), "*".to_string()),
            ("x-aether-control".to_string(), "1".to_string()),
            ("x-provider".to_string(), "kept".to_string()),
        ]);
        let prepared = prepare_client_response_headers(
            &state,
            None,
            headers,
            ClientResponseBodyMode::UpstreamBytes,
            None,
        )
        .await
        .expect("headers should prepare");
        assert_eq!(prepared["x-provider"], "kept");
        for blocked in [
            "location",
            "set-cookie",
            "access-control-allow-origin",
            "x-aether-control",
        ] {
            assert!(
                !prepared.contains_key(blocked),
                "{blocked} must be filtered"
            );
        }
    }
}
