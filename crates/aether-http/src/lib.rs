mod body_limits;
mod client;
mod client_response_headers;
mod config;
mod dns;
mod dns_resolver;
mod header_security;
mod proxy_url;
pub mod request_headers;
mod response_body;
mod retry;
pub mod scoped_body_limit;
mod tls;
pub mod upstream_errors;

pub use body_limits::{
    max_internal_buffered_body_bytes, max_redacted_sync_response_body_bytes,
    max_request_body_bytes, MAX_CONFIGURED_BUFFERED_BODY_BYTES,
};
pub use client::{apply_http_client_config, build_http_client, build_http_client_with_headers};
pub use client_response_headers::{
    filter_client_response_headers, should_skip_client_response_header, should_skip_response_header,
};
pub use config::{HttpClientConfig, HttpRetryConfig};
pub use dns::{
    lookup_host_with_limits, parse_ip_literal_host, DEFAULT_DNS_LOOKUP_TIMEOUT,
    MAX_DNS_RESOLVED_ADDRESSES,
};
pub use dns_resolver::{
    resolve_execution_dns_addresses, resolve_execution_target_addresses,
    validate_resolved_execution_addresses, ExecutionSafeDnsResolver,
};
pub use header_security::{
    connection_declared_header_names, is_https_or_loopback_http_url, is_ipv4_benchmarking_fake_ip,
    is_private_or_reserved_ip, url_has_literal_loopback_host,
};
pub use proxy_url::{normalize_proxy_url, parse_proxy_url, ProxyUrl, ProxyUrlError};
pub use response_body::{
    decode_response_body_bytes_with_limit, read_response_bytes_with_limit, ResponseBodyReadError,
    ResponseContentDecodeError,
};
pub use retry::jittered_delay_for_retry;
pub use tls::ensure_rustls_crypto_provider;
