//! Upstream WebSocket handshake and frame conversion.
//!
//! The upstream socket is `tokio-tungstenite` over a stream this module
//! establishes itself: execution-safe DNS, an optional HTTP CONNECT or SOCKS5
//! proxy tunnel, and rustls with the workspace's webpki roots for `wss`.
//!
//! These helpers deliberately do not parse messages: a protocol adapter decides
//! when and what to send, while this module owns the HTTP-to-WebSocket
//! conversion and the provider transport profile. It reads the front-door
//! self-loop detector through the hook the binary installs at start-up, so the
//! configured port reaches the same code that validates the target.

use std::collections::BTreeMap;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::task::{Context, Poll};
use std::time::Duration;

use aether_contracts::ProxySnapshot;
use axum::extract::ws::{CloseFrame as AxumCloseFrame, Message as AxumWsMessage, WebSocket};
use axum::http::header::{
    ACCEPT, ACCEPT_ENCODING, CONNECTION, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HOST,
    PROXY_AUTHORIZATION, TE, TRAILER, TRANSFER_ENCODING, UPGRADE,
};
use axum::http::{HeaderMap, HeaderName, StatusCode};
use base64::Engine as _;
use futures_util::{SinkExt, TryFutureExt};
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_socks::tcp::Socks5Stream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Error as UpstreamWsError;
use tokio_tungstenite::WebSocketStream;
use tokio_util::sync::CancellationToken;
use url::{Host, Url};

use aether_ai_serving::AiExecutionDecision;

use crate::hooks::frontdoor_self_loop_guard_error;
use crate::transport::{
    build_request_headers, normalize_execution_proxy_url, validate_execution_upstream_url,
};
use aether_gateway_ws_protocol::session::{
    WebSocketSessionLimits, RELAY_WRITE_TIMEOUT, TEARDOWN_WRITE_TIMEOUT,
};

pub use tokio_tungstenite::tungstenite::protocol::{
    CloseFrame as UpstreamWebSocketCloseFrame, Message as UpstreamWebSocketMessage,
};

/// Upper bound for a proxy's CONNECT response headers.
///
/// The response is attacker-controlled at the proxy boundary, so the handshake
/// keeps a fixed cap instead of letting a hostile proxy grow the buffer.
const MAX_PROXY_CONNECT_RESPONSE_BYTES: usize = 16 * 1024;

/// I/O layer under an upstream WebSocket.
///
/// At most two TLS layers can appear: one for an HTTPS proxy and one for a
/// `wss` target. `ws` over an HTTPS proxy therefore uses [`Self::Tls`], while
/// `wss` over one uses [`Self::TlsOverTls`].
pub enum UpstreamWebSocketIo {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
    TlsOverTls(Box<tokio_rustls::client::TlsStream<tokio_rustls::client::TlsStream<TcpStream>>>),
}

impl AsyncRead for UpstreamWebSocketIo {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(context, buffer),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_read(context, buffer),
            Self::TlsOverTls(stream) => Pin::new(stream.as_mut()).poll_read(context, buffer),
        }
    }
}

impl AsyncWrite for UpstreamWebSocketIo {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(context, buffer),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_write(context, buffer),
            Self::TlsOverTls(stream) => Pin::new(stream.as_mut()).poll_write(context, buffer),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(context),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_flush(context),
            Self::TlsOverTls(stream) => Pin::new(stream.as_mut()).poll_flush(context),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(context),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_shutdown(context),
            Self::TlsOverTls(stream) => Pin::new(stream.as_mut()).poll_shutdown(context),
        }
    }
}

/// The upstream socket handed to protocol adapters.
pub type UpstreamWebSocket = WebSocketStream<UpstreamWebSocketIo>;

#[derive(Clone, Copy)]
pub struct UpstreamWebSocketErrorCodes {
    pub upstream_url_missing: &'static str,
    pub upstream_url_invalid: &'static str,
    pub frontdoor_self_loop: &'static str,
    pub headers_invalid: &'static str,
    pub client_build_failed: &'static str,
    pub proxy_invalid: &'static str,
    pub handshake_failed: &'static str,
    pub upgrade_rejected: &'static str,
    pub upgrade_failed: &'static str,
}

/// Connection inputs shared by the gateway adapters and the compatibility
/// probe binaries.
pub struct UpstreamWebSocketOptions {
    /// Already validated and normalized proxy URL.
    pub proxy_url: Option<String>,
    /// Budget for DNS lookup, TCP connect, proxy tunnel, TLS and the HTTP
    /// upgrade handshake combined. `None` leaves the outer session deadline in
    /// charge, matching the previous client builders.
    pub connect_timeout: Option<Duration>,
    pub max_frame_size: usize,
    pub max_message_size: usize,
}

pub struct UpstreamWebSocketConnection {
    pub socket: UpstreamWebSocket,
    pub response_headers: BTreeMap<String, String>,
}

pub async fn connect_upstream_websocket(
    decision: &AiExecutionDecision,
    limits: WebSocketSessionLimits,
    errors: UpstreamWebSocketErrorCodes,
) -> Result<UpstreamWebSocketConnection, &'static str> {
    validate_upstream_websocket_transport_profile(decision, errors)?;
    let upstream_url = decision
        .upstream_url
        .as_deref()
        .ok_or(errors.upstream_url_missing)?;
    let upstream_url = guarded_websocket_upstream_url(
        upstream_url,
        errors.upstream_url_invalid,
        errors.frontdoor_self_loop,
    )?;
    let headers =
        websocket_handshake_headers(&decision.provider_request_headers, errors.headers_invalid)?;
    let options = UpstreamWebSocketOptions {
        proxy_url: resolve_websocket_proxy_url(decision.proxy.as_ref(), errors)?,
        connect_timeout: websocket_connect_timeout(decision),
        max_frame_size: limits.max_frame_size,
        max_message_size: limits.max_message_size,
    };
    connect_upstream_websocket_endpoint(upstream_url, headers, options, errors).await
}

/// The WebSocket transport no longer has a browser-emulation backend. A
/// profile that names a removed backend must fail closed instead of silently
/// downgrading to the plain rustls client.
fn validate_upstream_websocket_transport_profile(
    decision: &AiExecutionDecision,
    errors: UpstreamWebSocketErrorCodes,
) -> Result<(), &'static str> {
    let Some(profile) = decision.transport_profile.as_ref() else {
        return Ok(());
    };
    if profile
        .backend
        .trim()
        .eq_ignore_ascii_case(aether_contracts::TRANSPORT_BACKEND_REQWEST_RUSTLS)
    {
        Ok(())
    } else {
        Err(errors.client_build_failed)
    }
}

/// Connects an upstream WebSocket to an already validated URL.
///
/// The caller owns URL policy (the gateway validates provider URLs before this
/// point, the probe binaries apply their own URL allowlist) and header policy.
pub async fn connect_upstream_websocket_endpoint(
    upstream_url: Url,
    headers: HeaderMap,
    options: UpstreamWebSocketOptions,
    errors: UpstreamWebSocketErrorCodes,
) -> Result<UpstreamWebSocketConnection, &'static str> {
    let mut request = upstream_url
        .as_str()
        .into_client_request()
        .map_err(|_| errors.client_build_failed)?;
    for (name, value) in headers.iter() {
        request.headers_mut().append(name.clone(), value.clone());
    }
    let config = WebSocketConfig::default()
        .max_frame_size(Some(options.max_frame_size))
        .max_message_size(Some(options.max_message_size));
    let connect = async {
        let io =
            open_upstream_websocket_io(&upstream_url, options.proxy_url.as_deref(), errors).await?;
        let (socket, response) =
            tokio_tungstenite::client_async_with_config(request, io, Some(config))
                .await
                .map_err(|error| upstream_websocket_handshake_error(&error, errors))?;
        // `tokio-tungstenite` already rejects non-101 responses, but the status
        // is re-checked here so the contract survives a dependency change.
        if response.status() != StatusCode::SWITCHING_PROTOCOLS {
            return Err(errors.upgrade_rejected);
        }
        Ok(UpstreamWebSocketConnection {
            socket,
            response_headers: websocket_response_headers(response.headers()),
        })
    };
    match options.connect_timeout {
        Some(timeout) => tokio::time::timeout(timeout, connect)
            .await
            .map_err(|_| errors.handshake_failed)?,
        None => connect.await,
    }
}

fn upstream_websocket_handshake_error(
    error: &UpstreamWsError,
    errors: UpstreamWebSocketErrorCodes,
) -> &'static str {
    match error {
        // A completed HTTP exchange that did not switch protocols: an upstream
        // rejection is reported separately from a transport failure.
        UpstreamWsError::Http(_) => errors.upgrade_rejected,
        // A 101 whose upgrade headers or accept key were invalid.
        UpstreamWsError::Protocol(_) => errors.upgrade_failed,
        _ => errors.handshake_failed,
    }
}

enum ProxyTunnel {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
}

impl AsyncRead for ProxyTunnel {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(context, buffer),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_read(context, buffer),
        }
    }
}

impl AsyncWrite for ProxyTunnel {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(context, buffer),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_write(context, buffer),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(context),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_flush(context),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(context),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_shutdown(context),
        }
    }
}

async fn open_upstream_websocket_io(
    upstream_url: &Url,
    proxy_url: Option<&str>,
    errors: UpstreamWebSocketErrorCodes,
) -> Result<UpstreamWebSocketIo, &'static str> {
    let target_host = url_socket_host(upstream_url).ok_or(errors.upstream_url_invalid)?;
    let target_port = upstream_url
        .port_or_known_default()
        .ok_or(errors.upstream_url_invalid)?;
    let secure = upstream_url.scheme() == "wss";

    let Some(proxy_url) = proxy_url else {
        let stream = connect_execution_safe_tcp(&target_host, target_port, errors).await?;
        return finish_upstream_websocket_io(
            ProxyTunnel::Plain(stream),
            secure,
            &target_host,
            errors,
        )
        .await;
    };
    let proxy = Url::parse(proxy_url).map_err(|_| errors.proxy_invalid)?;
    let proxy_host = url_socket_host(&proxy).ok_or(errors.proxy_invalid)?;
    let proxy_port = proxy
        .port_or_known_default()
        .or_else(|| default_proxy_port(proxy.scheme()))
        .ok_or(errors.proxy_invalid)?;

    match proxy.scheme().to_ascii_lowercase().as_str() {
        "http" | "https" => {
            let stream = connect_execution_safe_tcp(&proxy_host, proxy_port, errors).await?;
            let mut tunnel = if proxy.scheme().eq_ignore_ascii_case("https") {
                ProxyTunnel::Tls(Box::new(tls_connect(stream, &proxy_host, errors).await?))
            } else {
                ProxyTunnel::Plain(stream)
            };
            let authority = connect_authority(&target_host, target_port);
            let authorization = proxy_basic_authorization(&proxy);
            http_connect_tunnel(&mut tunnel, &authority, authorization.as_deref(), errors).await?;
            finish_upstream_websocket_io(tunnel, secure, &target_host, errors).await
        }
        "socks5" | "socks5h" => {
            let stream = connect_execution_safe_tcp(&proxy_host, proxy_port, errors).await?;
            let target = (target_host.as_str(), target_port);
            let socks = match proxy_credentials(&proxy) {
                Some((username, password)) => {
                    Socks5Stream::connect_with_password_and_socket(
                        stream, target, &username, &password,
                    )
                    .await
                }
                None => Socks5Stream::connect_with_socket(stream, target).await,
            }
            .map_err(|error| match error {
                tokio_socks::Error::InvalidAuthValues(_) => errors.proxy_invalid,
                _ => errors.handshake_failed,
            })?;
            finish_upstream_websocket_io(
                ProxyTunnel::Plain(socks.into_inner()),
                secure,
                &target_host,
                errors,
            )
            .await
        }
        _ => Err(errors.proxy_invalid),
    }
}

async fn finish_upstream_websocket_io(
    tunnel: ProxyTunnel,
    secure: bool,
    target_host: &str,
    errors: UpstreamWebSocketErrorCodes,
) -> Result<UpstreamWebSocketIo, &'static str> {
    match (tunnel, secure) {
        (ProxyTunnel::Plain(stream), false) => Ok(UpstreamWebSocketIo::Plain(stream)),
        (ProxyTunnel::Plain(stream), true) => Ok(UpstreamWebSocketIo::Tls(Box::new(
            tls_connect(stream, target_host, errors).await?,
        ))),
        (ProxyTunnel::Tls(stream), false) => Ok(UpstreamWebSocketIo::Tls(stream)),
        (ProxyTunnel::Tls(stream), true) => Ok(UpstreamWebSocketIo::TlsOverTls(Box::new(
            tls_connect(*stream, target_host, errors).await?,
        ))),
    }
}

async fn connect_execution_safe_tcp(
    host: &str,
    port: u16,
    errors: UpstreamWebSocketErrorCodes,
) -> Result<TcpStream, &'static str> {
    let addresses = aether_http::resolve_execution_target_addresses(host, port)
        .await
        .map_err(|_| errors.handshake_failed)?;
    for address in addresses {
        if let Ok(stream) = TcpStream::connect(address).await {
            let _ = stream.set_nodelay(true);
            return Ok(stream);
        }
    }
    Err(errors.handshake_failed)
}

async fn tls_connect<S>(
    stream: S,
    host: &str,
    errors: UpstreamWebSocketErrorCodes,
) -> Result<tokio_rustls::client::TlsStream<S>, &'static str>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let server_name = rustls::pki_types::ServerName::try_from(host.to_owned())
        .map_err(|_| errors.upstream_url_invalid)?;
    tokio_rustls::TlsConnector::from(upstream_websocket_tls_config())
        .connect(server_name, stream)
        .await
        .map_err(|_| errors.handshake_failed)
}

fn upstream_websocket_tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: LazyLock<Arc<rustls::ClientConfig>> = LazyLock::new(|| {
        aether_http::ensure_rustls_crypto_provider();
        let root_store =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let mut config = rustls::ClientConfig::builder()
            .with_root_certificates(root_store)
            .with_no_client_auth();
        // A WebSocket upgrade is an HTTP/1.1 exchange. Pin ALPN so a server
        // that also offers h2 never selects a protocol this client cannot use.
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Arc::new(config)
    });
    Arc::clone(&CONFIG)
}

async fn http_connect_tunnel<S>(
    stream: &mut S,
    authority: &str,
    authorization: Option<&str>,
    errors: UpstreamWebSocketErrorCodes,
) -> Result<(), &'static str>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(authorization) = authorization {
        request.push_str("Proxy-Authorization: ");
        request.push_str(authorization);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|_| errors.handshake_failed)?;
    stream.flush().await.map_err(|_| errors.handshake_failed)?;

    let mut response = Vec::new();
    let mut buffer = [0u8; 1024];
    loop {
        let read = stream
            .read(&mut buffer)
            .await
            .map_err(|_| errors.handshake_failed)?;
        if read == 0 {
            return Err(errors.handshake_failed);
        }
        response.extend_from_slice(&buffer[..read]);
        if response.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if response.len() > MAX_PROXY_CONNECT_RESPONSE_BYTES {
            return Err(errors.handshake_failed);
        }
    }
    let status_line_end = response
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or(errors.handshake_failed)?;
    let status_line =
        std::str::from_utf8(&response[..status_line_end]).map_err(|_| errors.handshake_failed)?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or(errors.handshake_failed)?;
    if !(200..300).contains(&status_code) {
        return Err(errors.handshake_failed);
    }
    Ok(())
}

fn url_socket_host(url: &Url) -> Option<String> {
    match url.host()? {
        Host::Domain(domain) => Some(domain.to_owned()),
        Host::Ipv4(address) => Some(address.to_string()),
        Host::Ipv6(address) => Some(address.to_string()),
    }
}

fn connect_authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn default_proxy_port(scheme: &str) -> Option<u16> {
    if scheme.eq_ignore_ascii_case("socks5") || scheme.eq_ignore_ascii_case("socks5h") {
        Some(1080)
    } else {
        None
    }
}

fn proxy_basic_authorization(proxy: &Url) -> Option<String> {
    let (username, password) = proxy_credentials(proxy)?;
    let encoded =
        base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
    Some(format!("Basic {encoded}"))
}

fn proxy_credentials(proxy: &Url) -> Option<(String, String)> {
    if proxy.username().is_empty() && proxy.password().is_none() {
        return None;
    }
    Some((
        percent_decode(proxy.username()),
        proxy.password().map(percent_decode).unwrap_or_default(),
    ))
}

fn percent_decode(value: &str) -> String {
    percent_encoding::percent_decode_str(value)
        .decode_utf8_lossy()
        .into_owned()
}

fn guarded_websocket_upstream_url(
    raw: &str,
    invalid_code: &'static str,
    frontdoor_self_loop_code: &'static str,
) -> Result<Url, &'static str> {
    let upstream_url = websocket_upstream_url(raw, invalid_code)?;
    if frontdoor_self_loop_guard_error(upstream_url.as_str()).is_some() {
        return Err(frontdoor_self_loop_code);
    }
    Ok(upstream_url)
}

fn websocket_response_headers(headers: &HeaderMap) -> BTreeMap<String, String> {
    let connection_declared = aether_http::connection_declared_header_names(
        headers
            .get_all(http::header::CONNECTION)
            .iter()
            .filter_map(|value| value.to_str().ok()),
    );
    headers
        .iter()
        .filter(|(name, _)| websocket_response_header_is_safe_to_retain(name))
        .filter_map(|(name, value)| {
            let normalized = name.as_str().to_ascii_lowercase();
            if aether_http::should_skip_response_header(&normalized)
                || connection_declared.contains(&normalized)
            {
                return None;
            }
            value
                .to_str()
                .ok()
                .map(|value| (normalized, value.to_string()))
        })
        .collect()
}

fn websocket_response_header_is_safe_to_retain(name: &HeaderName) -> bool {
    !matches!(
        name.as_str(),
        "authorization"
            | "proxy-authorization"
            | "www-authenticate"
            | "proxy-authenticate"
            | "authentication-info"
            | "proxy-authentication-info"
            | "cookie"
            | "set-cookie"
            | "set-cookie2"
            | "x-api-key"
            | "api-key"
            | "x-goog-api-key"
    )
}

pub fn websocket_upstream_url(raw: &str, invalid_code: &'static str) -> Result<Url, &'static str> {
    let mut url = Url::parse(raw).map_err(|_| invalid_code)?;
    let (http_scheme, websocket_scheme) = match url.scheme() {
        "https" | "wss" => ("https", "wss"),
        "http" | "ws" => ("http", "ws"),
        _ => return Err(invalid_code),
    };
    url.set_scheme(http_scheme).map_err(|_| invalid_code)?;
    let mut url = validate_execution_upstream_url(url.as_str()).map_err(|_| invalid_code)?;
    url.set_scheme(websocket_scheme).map_err(|_| invalid_code)?;
    Ok(url)
}

pub fn websocket_handshake_headers(
    provider_headers: &BTreeMap<String, String>,
    invalid_code: &'static str,
) -> Result<HeaderMap, &'static str> {
    // `build_request_headers` already strips `Connection` itself. Read the
    // dynamic hop-by-hop names from the source map first, otherwise a header
    // named by `Connection: keep-alive, x-provider-hop` would survive.
    let connection_scoped_names = provider_headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(CONNECTION.as_str()))
        .flat_map(|(_, value)| value.split(','))
        .filter_map(|name| HeaderName::from_bytes(name.trim().as_bytes()).ok())
        .collect::<Vec<_>>();
    let mut headers =
        build_request_headers(provider_headers, None, false).map_err(|_| invalid_code)?;
    for name in connection_scoped_names {
        headers.remove(name);
    }
    for header in [
        ACCEPT,
        ACCEPT_ENCODING,
        CONNECTION,
        CONTENT_ENCODING,
        CONTENT_LENGTH,
        CONTENT_TYPE,
        HOST,
        PROXY_AUTHORIZATION,
        TE,
        TRAILER,
        TRANSFER_ENCODING,
        UPGRADE,
    ] {
        headers.remove(header);
    }
    for header in ["keep-alive", "proxy-connection"] {
        headers.remove(header);
    }
    // The WebSocket client owns every Sec-WebSocket-* field, including
    // extensions introduced after this gateway was built.  Passing a
    // downstream handshake field through here can corrupt negotiation or
    // disclose the client's nonce/subprotocol to a different upstream.
    let websocket_managed_names = headers
        .keys()
        .filter(|name| name.as_str().starts_with("sec-websocket-"))
        .cloned()
        .collect::<Vec<_>>();
    for name in websocket_managed_names {
        headers.remove(name);
    }
    Ok(headers)
}

fn resolve_websocket_proxy_url(
    proxy: Option<&ProxySnapshot>,
    errors: UpstreamWebSocketErrorCodes,
) -> Result<Option<String>, &'static str> {
    let Some(proxy) = proxy else {
        return Ok(None);
    };
    if proxy.enabled == Some(false) {
        return Ok(None);
    }
    if let Some(proxy_url) = proxy
        .url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
    {
        // The origin shape (scheme, host, path, query/fragment) is
        // `aether_http::parse_proxy_url`, the same four checks the direct transport applies.
        let parsed = aether_http::parse_proxy_url(proxy_url)
            .map(aether_http::ProxyUrl::into_url)
            .map_err(|_| errors.proxy_invalid)?;
        // Manual proxy nodes bind credentials to the node identity before a
        // snapshot reaches this path. Reject userinfo on an otherwise
        // unbound snapshot so an arbitrary decision cannot smuggle proxy
        // credentials through a URL; preserve the established node-auth URL
        // form for authenticated manual proxy nodes.
        if (!parsed.username().is_empty() || parsed.password().is_some()) && proxy.node_id.is_none()
        {
            return Err(errors.proxy_invalid);
        }
        let normalized =
            normalize_execution_proxy_url(proxy_url).map_err(|_| errors.proxy_invalid)?;
        return Ok(Some(normalized));
    }
    Err(errors.proxy_invalid)
}

pub fn websocket_timeouts(
    decision: &AiExecutionDecision,
) -> Option<aether_contracts::ExecutionTimeouts> {
    let mut timeouts = decision.timeouts.clone()?;
    timeouts.read_ms = None;
    timeouts.first_byte_ms = None;
    timeouts.total_ms = None;
    Some(timeouts)
}

fn websocket_connect_timeout(decision: &AiExecutionDecision) -> Option<Duration> {
    websocket_timeouts(decision)
        .and_then(|timeouts| timeouts.connect_ms)
        .filter(|connect_ms| *connect_ms > 0)
        .map(Duration::from_millis)
}

/// Why a frame did not reach its peer.  A timeout is reported separately from
/// a socket error because the two describe different peers: one has gone away,
/// the other is still connected but has stopped reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebSocketWriteError {
    Failed,
    TimedOut,
    Cancelled,
}

impl WebSocketWriteError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "write_failed",
            Self::TimedOut => "write_timeout",
            Self::Cancelled => "write_cancelled",
        }
    }
}

/// A small per-direction buffer keeps a slow reader from blocking the opposite
/// WebSocket direction while still applying bounded backpressure. At the Live
/// audio cadence this is deliberately only a short burst buffer, not a place
/// where a session can accumulate unbounded media.
pub const RELAY_FRAME_QUEUE_CAPACITY: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebSocketRelayQueueError {
    Closed,
    Cancelled,
}

/// Shared cancellation for both read/write halves of a bidirectional relay.
///
/// Queue admission and socket writes both observe this token, so a connection
/// deadline or lease loss can interrupt a full queue and an in-flight slow
/// write immediately instead of waiting for [`RELAY_WRITE_TIMEOUT`].
#[derive(Clone, Default)]
pub struct WebSocketRelayPumpControl {
    cancellation: CancellationToken,
}

impl WebSocketRelayPumpControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    pub async fn cancelled(&self) {
        self.cancellation.cancelled().await;
    }

    pub async fn enqueue<T>(
        &self,
        sender: &mpsc::Sender<T>,
        message: T,
    ) -> Result<(), WebSocketRelayQueueError> {
        tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => Err(WebSocketRelayQueueError::Cancelled),
            result = sender.send(message) => {
                result.map_err(|_| WebSocketRelayQueueError::Closed)
            }
        }
    }

    pub async fn send<F>(&self, write: F) -> Result<(), WebSocketWriteError>
    where
        F: std::future::Future<Output = Result<(), ()>>,
    {
        tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => Err(WebSocketWriteError::Cancelled),
            result = bounded_send(RELAY_WRITE_TIMEOUT, write) => result,
        }
    }
}

pub fn websocket_relay_frame_queue<T>() -> (mpsc::Sender<T>, mpsc::Receiver<T>) {
    mpsc::channel(RELAY_FRAME_QUEUE_CAPACITY)
}

/// Relays one frame to the client under [`RELAY_WRITE_TIMEOUT`].
pub async fn send_client_message(
    client_socket: &mut WebSocket,
    message: AxumWsMessage,
) -> Result<(), WebSocketWriteError> {
    bounded_send(
        RELAY_WRITE_TIMEOUT,
        client_socket.send(message).map_err(|_| ()),
    )
    .await
}

/// Sends one frame to the upstream under [`RELAY_WRITE_TIMEOUT`].
pub async fn send_upstream_message(
    upstream: &mut UpstreamWebSocket,
    message: UpstreamWebSocketMessage,
) -> Result<(), WebSocketWriteError> {
    bounded_send(RELAY_WRITE_TIMEOUT, upstream.send(message).map_err(|_| ())).await
}

/// Queues one frame in the upstream sink without flushing it. Completion means
/// `start_send` succeeded, so callers must conservatively treat the frame as
/// possibly delivered even when a later flush fails or is cancelled.
pub async fn feed_upstream_message(
    upstream: &mut UpstreamWebSocket,
    message: UpstreamWebSocketMessage,
) -> Result<(), WebSocketWriteError> {
    bounded_send(RELAY_WRITE_TIMEOUT, upstream.feed(message).map_err(|_| ())).await
}

/// Flushes frames previously queued with [`feed_upstream_message`].
pub async fn flush_upstream_messages(
    upstream: &mut UpstreamWebSocket,
) -> Result<(), WebSocketWriteError> {
    bounded_send(RELAY_WRITE_TIMEOUT, upstream.flush().map_err(|_| ())).await
}

/// Best-effort teardown write.  The caller is already ending the session, so
/// the outcome only matters for keeping the wait bounded.
async fn send_teardown_message<F>(write: F)
where
    F: std::future::Future<Output = Result<(), ()>>,
{
    let _ = bounded_send(TEARDOWN_WRITE_TIMEOUT, write).await;
}

async fn bounded_send<F>(budget: Duration, write: F) -> Result<(), WebSocketWriteError>
where
    F: std::future::Future<Output = Result<(), ()>>,
{
    match tokio::time::timeout(budget, write).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(())) => Err(WebSocketWriteError::Failed),
        Err(_) => Err(WebSocketWriteError::TimedOut),
    }
}

/// Sends a WebSocket Close frame upstream without waiting on an unresponsive
/// provider.  The socket is dropped by the caller either way.
pub async fn close_upstream_socket(
    upstream: &mut UpstreamWebSocket,
    frame: Option<UpstreamWebSocketCloseFrame>,
) {
    send_teardown_message(
        upstream
            .send(UpstreamWebSocketMessage::Close(frame))
            .map_err(|_| ()),
    )
    .await;
}

pub fn upstream_message_to_client(message: UpstreamWebSocketMessage) -> AxumWsMessage {
    match message {
        UpstreamWebSocketMessage::Text(text) => {
            AxumWsMessage::Text(text.as_str().to_owned().into())
        }
        UpstreamWebSocketMessage::Binary(data) => AxumWsMessage::Binary(data),
        UpstreamWebSocketMessage::Ping(data) => AxumWsMessage::Ping(data),
        UpstreamWebSocketMessage::Pong(data) => AxumWsMessage::Pong(data),
        UpstreamWebSocketMessage::Close(frame) => {
            AxumWsMessage::Close(frame.map(|frame| AxumCloseFrame {
                code: frame.code.into(),
                reason: frame.reason.as_str().to_owned().into(),
            }))
        }
        // Received messages are never raw frames, but a caller constructing one
        // must not lose its payload when crossing this boundary.
        UpstreamWebSocketMessage::Frame(frame) => AxumWsMessage::Binary(frame.into_payload()),
    }
}

pub fn client_message_to_upstream(message: AxumWsMessage) -> UpstreamWebSocketMessage {
    match message {
        AxumWsMessage::Text(text) => UpstreamWebSocketMessage::Text(text.as_str().into()),
        AxumWsMessage::Binary(data) => UpstreamWebSocketMessage::Binary(data),
        AxumWsMessage::Ping(data) => UpstreamWebSocketMessage::Ping(data),
        AxumWsMessage::Pong(data) => UpstreamWebSocketMessage::Pong(data),
        AxumWsMessage::Close(frame) => {
            UpstreamWebSocketMessage::Close(frame.map(|frame| UpstreamWebSocketCloseFrame {
                code: frame.code.into(),
                reason: frame.reason.as_str().into(),
            }))
        }
    }
}

/// Builds a Responses WebSocket error event in the shape understood by the
/// official client implementations.  The status is part of the event body,
/// not the WebSocket handshake, because the connection is already upgraded.
pub fn responses_websocket_error_event(
    status: u16,
    error_type: &str,
    code: &str,
    message: &str,
) -> serde_json::Value {
    responses_websocket_error_event_with_stream_id(status, error_type, code, message, None)
}

/// Builds a request-scoped Responses error. Callers must supply `stream_id`
/// only after validating the protocol's named-lane grammar; untrusted or
/// malformed identifiers must never be reflected into a provider event.
pub fn responses_websocket_error_event_with_stream_id(
    status: u16,
    error_type: &str,
    code: &str,
    message: &str,
    stream_id: Option<&str>,
) -> serde_json::Value {
    let mut event = json!({
        "type": "error",
        "status": status,
        "error": {
            "type": error_type,
            "code": code,
            "message": message,
        },
    });
    if let Some(stream_id) = stream_id {
        event
            .as_object_mut()
            .expect("Responses error events are JSON objects")
            .insert(
                "stream_id".to_string(),
                serde_json::Value::String(stream_id.to_string()),
            );
    }
    event
}

pub async fn send_responses_websocket_error(
    client_socket: &mut WebSocket,
    status: u16,
    error_type: &str,
    code: &str,
    message: &str,
) {
    send_responses_websocket_error_with_stream_id(
        client_socket,
        status,
        error_type,
        code,
        message,
        None,
    )
    .await;
}

/// Sends a standard invalid-request error with a bounded, server-owned
/// parameter name. This is used for protocol fields such as
/// `previous_response_id`; no untrusted value is reflected.
pub async fn send_responses_websocket_error_with_param(
    client_socket: &mut WebSocket,
    status: u16,
    error_type: &str,
    code: &str,
    message: &str,
    param: &'static str,
) {
    let mut event = responses_websocket_error_event(status, error_type, code, message);
    event["error"]["param"] = serde_json::Value::String(param.to_string());
    send_teardown_message(
        client_socket
            .send(AxumWsMessage::Text(event.to_string().into()))
            .map_err(|_| ()),
    )
    .await;
}

pub async fn send_responses_websocket_error_with_stream_id(
    client_socket: &mut WebSocket,
    status: u16,
    error_type: &str,
    code: &str,
    message: &str,
    stream_id: Option<&str>,
) {
    let event = responses_websocket_error_event_with_stream_id(
        status, error_type, code, message, stream_id,
    );
    send_teardown_message(
        client_socket
            .send(AxumWsMessage::Text(event.to_string().into()))
            .map_err(|_| ()),
    )
    .await;
}

pub async fn send_gateway_error(client_socket: &mut WebSocket, code: &str, message: &str) {
    send_gateway_error_with_status(client_socket, 400, code, message).await;
}

pub async fn send_gateway_error_with_stream_id(
    client_socket: &mut WebSocket,
    code: &str,
    message: &str,
    stream_id: Option<&str>,
) {
    send_gateway_error_with_status_and_stream_id(client_socket, 400, code, message, stream_id)
        .await;
}

pub async fn send_gateway_error_with_status(
    client_socket: &mut WebSocket,
    status: u16,
    code: &str,
    message: &str,
) {
    send_gateway_error_with_status_and_stream_id(client_socket, status, code, message, None).await;
}

pub async fn send_gateway_error_with_status_and_stream_id(
    client_socket: &mut WebSocket,
    status: u16,
    code: &str,
    message: &str,
    stream_id: Option<&str>,
) {
    send_responses_websocket_error_with_stream_id(
        client_socket,
        status,
        "gateway_error",
        code,
        message,
        stream_id,
    )
    .await;
}

pub async fn close_client_socket(client_socket: &mut WebSocket, code: u16, reason: &str) {
    send_teardown_message(
        client_socket
            .send(AxumWsMessage::Close(Some(AxumCloseFrame {
                code,
                reason: reason.to_string().into(),
            })))
            .map_err(|_| ()),
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::{
        bounded_send, connect_upstream_websocket, connect_upstream_websocket_endpoint,
        guarded_websocket_upstream_url, resolve_websocket_proxy_url,
        responses_websocket_error_event, responses_websocket_error_event_with_stream_id,
        validate_upstream_websocket_transport_profile, websocket_handshake_headers,
        websocket_relay_frame_queue, websocket_response_headers, websocket_upstream_url,
        UpstreamWebSocketErrorCodes, UpstreamWebSocketMessage, UpstreamWebSocketOptions,
        WebSocketRelayPumpControl, WebSocketRelayQueueError, WebSocketWriteError,
        RELAY_FRAME_QUEUE_CAPACITY, RELAY_WRITE_TIMEOUT, TEARDOWN_WRITE_TIMEOUT,
    };
    use crate::hooks::frontdoor_app_port;
    use aether_ai_serving::AiExecutionDecision;
    use aether_contracts::headers::REQUEST_ID_HEADER;
    use aether_contracts::{ProxySnapshot, ResolvedTransportProfile};
    use aether_gateway_ws_protocol::session::RESPONSES_WEBSOCKET_SESSION_LIMITS;
    use axum::http::HeaderMap;
    use futures_util::{SinkExt, StreamExt};
    use std::collections::BTreeMap;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn test_error_codes() -> UpstreamWebSocketErrorCodes {
        UpstreamWebSocketErrorCodes {
            upstream_url_missing: "missing",
            upstream_url_invalid: "upstream_invalid",
            frontdoor_self_loop: "frontdoor_self_loop",
            headers_invalid: "headers_invalid",
            client_build_failed: "client_build_failed",
            proxy_invalid: "proxy_invalid",
            handshake_failed: "handshake_failed",
            upgrade_rejected: "upgrade_rejected",
            upgrade_failed: "upgrade_failed",
        }
    }

    fn test_decision(upstream_url: &str, proxy: Option<ProxySnapshot>) -> AiExecutionDecision {
        let mut decision: AiExecutionDecision = serde_json::from_value(serde_json::json!({
            "action": "proxy",
            "upstream_url": upstream_url,
        }))
        .expect("minimal provider decision should deserialize");
        decision.proxy = proxy;
        decision
    }

    fn test_options(proxy_url: Option<String>) -> UpstreamWebSocketOptions {
        UpstreamWebSocketOptions {
            proxy_url,
            connect_timeout: Some(Duration::from_secs(5)),
            max_frame_size: RESPONSES_WEBSOCKET_SESSION_LIMITS.max_frame_size,
            max_message_size: RESPONSES_WEBSOCKET_SESSION_LIMITS.max_message_size,
        }
    }

    async fn read_http_request_head<S>(stream: &mut S) -> String
    where
        S: tokio::io::AsyncRead + Unpin,
    {
        let mut request = Vec::new();
        let mut byte = [0u8; 1];
        while !request.ends_with(b"\r\n\r\n") {
            let read = stream.read(&mut byte).await.expect("request read");
            if read == 0 {
                break;
            }
            request.push(byte[0]);
            assert!(request.len() < 16 * 1024, "request head must stay bounded");
        }
        String::from_utf8(request).expect("request head must be UTF-8")
    }

    #[tokio::test]
    async fn a_peer_that_never_drains_its_window_times_out_instead_of_pinning_the_relay() {
        let stalled = std::future::pending::<Result<(), ()>>();

        let outcome = bounded_send(Duration::from_millis(1), stalled).await;

        assert_eq!(outcome, Err(WebSocketWriteError::TimedOut));
    }

    #[tokio::test]
    async fn a_socket_error_is_reported_separately_from_a_stalled_peer() {
        let outcome = bounded_send(RELAY_WRITE_TIMEOUT, std::future::ready(Err(()))).await;

        assert_eq!(outcome, Err(WebSocketWriteError::Failed));
        assert_eq!(WebSocketWriteError::Failed.as_str(), "write_failed");
        assert_eq!(WebSocketWriteError::TimedOut.as_str(), "write_timeout");
        assert_eq!(WebSocketWriteError::Cancelled.as_str(), "write_cancelled");
    }

    #[tokio::test]
    async fn relay_frame_queue_is_bounded_and_fifo() {
        let (sender, mut receiver) = websocket_relay_frame_queue();
        for frame in 0..RELAY_FRAME_QUEUE_CAPACITY {
            sender
                .try_send(frame)
                .expect("the configured burst buffer should accept this frame");
        }
        assert!(matches!(
            sender.try_send(RELAY_FRAME_QUEUE_CAPACITY),
            Err(tokio::sync::mpsc::error::TrySendError::Full(_))
        ));
        for expected in 0..RELAY_FRAME_QUEUE_CAPACITY {
            assert_eq!(receiver.recv().await, Some(expected));
        }
    }

    #[tokio::test]
    async fn relay_cancellation_interrupts_a_full_queue_without_waiting_for_capacity() {
        let control = WebSocketRelayPumpControl::new();
        let (sender, _receiver) = websocket_relay_frame_queue();
        for frame in 0..RELAY_FRAME_QUEUE_CAPACITY {
            sender.try_send(frame).expect("queue should fill exactly");
        }
        let enqueue = control.enqueue(&sender, RELAY_FRAME_QUEUE_CAPACITY);
        tokio::pin!(enqueue);
        assert!(tokio::time::timeout(Duration::from_millis(5), &mut enqueue)
            .await
            .is_err());

        control.cancel();
        assert_eq!(
            tokio::time::timeout(Duration::from_millis(100), enqueue)
                .await
                .expect("cancellation should wake a blocked producer"),
            Err(WebSocketRelayQueueError::Cancelled)
        );
    }

    #[tokio::test]
    async fn relay_cancellation_interrupts_a_stalled_socket_write() {
        let control = WebSocketRelayPumpControl::new();
        let write = control.send(std::future::pending::<Result<(), ()>>());
        tokio::pin!(write);
        assert!(tokio::time::timeout(Duration::from_millis(5), &mut write)
            .await
            .is_err());

        control.cancel();
        assert_eq!(
            tokio::time::timeout(Duration::from_millis(100), write)
                .await
                .expect("cancellation should wake a stalled writer"),
            Err(WebSocketWriteError::Cancelled)
        );
    }

    #[tokio::test]
    async fn a_write_that_completes_within_its_budget_succeeds() {
        let outcome = bounded_send(RELAY_WRITE_TIMEOUT, std::future::ready(Ok::<(), ()>(()))).await;

        assert_eq!(outcome, Ok(()));
    }

    #[test]
    fn teardown_writes_are_given_a_shorter_budget_than_relayed_frames() {
        assert!(TEARDOWN_WRITE_TIMEOUT < RELAY_WRITE_TIMEOUT);
    }

    #[test]
    fn upstream_handshake_observability_drops_credential_bearing_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-codex-primary-used-percent", "10".parse().unwrap());
        headers.insert(REQUEST_ID_HEADER, "request-123".parse().unwrap());
        headers.insert("set-cookie", "session=secret".parse().unwrap());
        headers.insert("www-authenticate", "Bearer secret".parse().unwrap());
        headers.insert("authentication-info", "nextnonce=secret".parse().unwrap());

        let retained = websocket_response_headers(&headers);

        assert_eq!(
            retained
                .get("x-codex-primary-used-percent")
                .map(String::as_str),
            Some("10")
        );
        assert_eq!(
            retained.get(REQUEST_ID_HEADER).map(String::as_str),
            Some("request-123")
        );
        assert!(!retained.contains_key("set-cookie"));
        assert!(!retained.contains_key("www-authenticate"));
        assert!(!retained.contains_key("authentication-info"));
    }

    #[test]
    fn builds_a_client_compatible_responses_error_event() {
        let event = responses_websocket_error_event(
            400,
            "invalid_request_error",
            "previous_response_not_found",
            "Previous response was not found.",
        );

        assert_eq!(event["type"], "error");
        assert_eq!(event["status"], 400);
        assert_eq!(event["error"]["type"], "invalid_request_error");
        assert_eq!(event["error"]["code"], "previous_response_not_found");
        assert_eq!(
            event["error"]["message"],
            "Previous response was not found."
        );
        assert!(event.get("stream_id").is_none());
    }

    #[test]
    fn request_scoped_responses_errors_include_the_validated_named_stream() {
        let event = responses_websocket_error_event_with_stream_id(
            400,
            "gateway_error",
            "responses_websocket_named_stream_unsupported",
            "Named streams are not supported.",
            Some("main-lane_1.test"),
        );

        assert_eq!(event["stream_id"], "main-lane_1.test");
        assert_eq!(
            event["error"]["code"],
            "responses_websocket_named_stream_unsupported"
        );
    }

    #[test]
    fn maps_http_url_to_websocket_url_without_losing_path_or_query() {
        for (http_scheme, websocket_scheme) in [("https", "wss"), ("http", "ws")] {
            let url = websocket_upstream_url(
                &format!("{http_scheme}://example.test:8080/backend-api/codex/responses?x=1"),
                "invalid",
            )
            .expect("URL should be converted");
            assert_eq!(
                url.as_str(),
                format!("{websocket_scheme}://example.test:8080/backend-api/codex/responses?x=1")
            );
        }
    }

    #[test]
    fn rejects_upstream_url_with_credentials() {
        assert!(websocket_upstream_url("https://token@example.test/responses", "invalid").is_err());
    }

    #[test]
    fn websocket_upstream_url_accepts_ws_and_wss_with_safe_targets() {
        for allowed in [
            "wss://example.test/v1/responses",
            "https://example.test/v1/responses",
            "ws://example.test:8080/v1/responses",
            "http://example.test:8080/v1/responses",
            "http://8.8.8.8:8080/v1/responses",
            "wss://8.8.8.8/v1/responses",
            "ws://[2606:4700:4700::1111]:8080/v1/responses",
            "wss://[2606:4700:4700::1111]/v1/responses",
            "ws://localhost:8080/v1/responses",
            "http://127.42.0.1:8080/v1/responses",
            "ws://[::1]:8080/v1/responses",
        ] {
            assert!(
                websocket_upstream_url(allowed, "invalid").is_ok(),
                "{allowed}"
            );
        }
        for rejected in [
            "http://10.0.0.1/v1/responses",
            "wss://10.0.0.1/v1/responses",
            "wss://127.0.0.1/v1/responses",
            "wss://[::1]/v1/responses",
            "wss://[fd00::1]/v1/responses",
            "wss://[::ffff:127.0.0.1]/v1/responses",
            "wss://169.254.169.254/v1/responses",
            "wss://198.18.78.41/v1/responses",
            "wss://198.19.1.2/v1/responses",
            "ws://0.0.0.0:8080/v1/responses",
            "ws://[::ffff:127.0.0.1]:8080/v1/responses",
            "wss://example.test/v1/responses#secret",
            "ws://example.test/v1/responses#secret",
            "http://token@example.test/v1/responses",
            "ws://token@example.test/v1/responses",
            "ftp://example.test/v1/responses",
        ] {
            assert!(
                websocket_upstream_url(rejected, "invalid").is_err(),
                "{rejected}"
            );
        }
    }

    #[tokio::test]
    async fn direct_websocket_resolves_the_provider_host_and_completes_the_handshake() {
        let listener = crate::test_support::bind_loopback_listener().await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            socket
                .send(UpstreamWebSocketMessage::text("upstream-ready"))
                .await
                .unwrap();
            let _ = socket.next().await;
        });
        // The hostname exercises the execution-safe resolver; an IP literal
        // would skip DNS entirely.
        let decision = test_decision(&format!("ws://localhost:{port}/v1/responses"), None);
        let connection = tokio::time::timeout(
            Duration::from_secs(5),
            connect_upstream_websocket(
                &decision,
                RESPONSES_WEBSOCKET_SESSION_LIMITS,
                test_error_codes(),
            ),
        )
        .await
        .expect("direct handshake must complete")
        .expect("direct upstream should accept the WebSocket");
        assert!(
            connection
                .response_headers
                .contains_key("sec-websocket-accept"),
            "the 101 response headers must be retained for the session log"
        );

        let mut socket = connection.socket;
        let message = tokio::time::timeout(Duration::from_secs(2), socket.next())
            .await
            .expect("upstream frame should arrive")
            .expect("upstream socket should remain open")
            .expect("upstream frame should be valid");
        assert_eq!(message, UpstreamWebSocketMessage::text("upstream-ready"));
        drop(socket);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn websocket_handshake_keeps_provider_dns_remote_for_http_and_socks_proxies() {
        for scheme in ["http", "socks5", "socks5h"] {
            let listener = crate::test_support::bind_loopback_listener().await.unwrap();
            let proxy_addr = listener.local_addr().unwrap();
            let (release, released) = tokio::sync::oneshot::channel::<()>();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                if scheme == "http" {
                    let request = read_http_request_head(&mut stream).await;
                    assert!(
                        request.starts_with("CONNECT provider-dns.invalid:80 HTTP/1.1\r\n"),
                        "HTTP proxy must receive the provider authority: {request}"
                    );
                    stream
                        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                        .await
                        .unwrap();
                } else {
                    let mut greeting = [0; 2];
                    stream.read_exact(&mut greeting).await.unwrap();
                    assert_eq!(greeting[0], 5);
                    let mut methods = vec![0; greeting[1] as usize];
                    stream.read_exact(&mut methods).await.unwrap();
                    assert!(methods.contains(&0));
                    stream.write_all(&[5, 0]).await.unwrap();

                    let mut request = [0; 4];
                    stream.read_exact(&mut request).await.unwrap();
                    assert_eq!(
                        request,
                        [5, 1, 0, 3],
                        "proxy must receive a domain, not an IP"
                    );
                    let host_len = stream.read_u8().await.unwrap();
                    let mut host = vec![0; host_len as usize];
                    stream.read_exact(&mut host).await.unwrap();
                    assert_eq!(host, b"provider-dns.invalid");
                    assert_eq!(stream.read_u16().await.unwrap(), 80);
                    stream
                        .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80])
                        .await
                        .unwrap();
                }
                let socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                let _ = released.await;
                drop(socket);
            });
            let decision = test_decision(
                "ws://provider-dns.invalid/v1/responses",
                Some(ProxySnapshot {
                    enabled: Some(true),
                    url: Some(format!("{scheme}://{proxy_addr}")),
                    ..Default::default()
                }),
            );
            let connection = tokio::time::timeout(
                Duration::from_secs(5),
                connect_upstream_websocket(
                    &decision,
                    RESPONSES_WEBSOCKET_SESSION_LIMITS,
                    test_error_codes(),
                ),
            )
            .await
            .expect("proxied handshake must not wait for local provider DNS")
            .unwrap_or_else(|error| panic!("{scheme} handshake failed: {error}"));
            release.send(()).unwrap();
            tokio::time::timeout(Duration::from_secs(5), server)
                .await
                .unwrap()
                .unwrap();
            drop(connection);
        }
    }

    #[tokio::test]
    async fn http_connect_proxy_receives_basic_authentication() {
        let listener = crate::test_support::bind_loopback_listener().await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_http_request_head(&mut stream).await;
            assert!(
                request.starts_with("CONNECT provider-dns.invalid:80 HTTP/1.1\r\n"),
                "proxy must receive the provider authority: {request}"
            );
            assert!(
                request.contains("Proxy-Authorization: Basic YWxpY2U6c2VjcmV0"),
                "proxy credentials must be sent: {request}"
            );
            stream
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .unwrap();
            let socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            drop(socket);
        });
        let decision = test_decision(
            "ws://provider-dns.invalid/v1/responses",
            Some(ProxySnapshot {
                enabled: Some(true),
                node_id: Some("manual-node-1".to_string()),
                url: Some(format!("http://alice:secret@{proxy_addr}")),
                ..Default::default()
            }),
        );
        tokio::time::timeout(
            Duration::from_secs(5),
            connect_upstream_websocket(
                &decision,
                RESPONSES_WEBSOCKET_SESSION_LIMITS,
                test_error_codes(),
            ),
        )
        .await
        .expect("authenticated CONNECT handshake must complete")
        .expect("authenticated HTTP proxy should accept the WebSocket");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn socks5_proxy_receives_username_password_authentication() {
        let listener = crate::test_support::bind_loopback_listener().await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut greeting = [0; 2];
            stream.read_exact(&mut greeting).await.unwrap();
            assert_eq!(greeting[0], 5);
            let mut methods = vec![0; greeting[1] as usize];
            stream.read_exact(&mut methods).await.unwrap();
            assert!(methods.contains(&2), "SOCKS5 auth method must be offered");
            stream.write_all(&[5, 2]).await.unwrap();

            let mut auth = [0; 2];
            stream.read_exact(&mut auth).await.unwrap();
            assert_eq!(auth[0], 1);
            let username_len = auth[1] as usize;
            let mut username = vec![0; username_len];
            stream.read_exact(&mut username).await.unwrap();
            let password_len = stream.read_u8().await.unwrap() as usize;
            let mut password = vec![0; password_len];
            stream.read_exact(&mut password).await.unwrap();
            assert_eq!(username, b"alice");
            assert_eq!(password, b"secret");
            stream.write_all(&[1, 0]).await.unwrap();

            let mut request = [0; 4];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(request, [5, 1, 0, 3]);
            let host_len = stream.read_u8().await.unwrap();
            let mut host = vec![0; host_len as usize];
            stream.read_exact(&mut host).await.unwrap();
            assert_eq!(host, b"provider-dns.invalid");
            assert_eq!(stream.read_u16().await.unwrap(), 80);
            stream
                .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80])
                .await
                .unwrap();
            let socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            drop(socket);
        });
        let decision = test_decision(
            "ws://provider-dns.invalid/v1/responses",
            Some(ProxySnapshot {
                enabled: Some(true),
                node_id: Some("manual-node-1".to_string()),
                url: Some(format!("socks5://alice:secret@{proxy_addr}")),
                ..Default::default()
            }),
        );
        tokio::time::timeout(
            Duration::from_secs(5),
            connect_upstream_websocket(
                &decision,
                RESPONSES_WEBSOCKET_SESSION_LIMITS,
                test_error_codes(),
            ),
        )
        .await
        .expect("authenticated SOCKS5 handshake must complete")
        .expect("authenticated SOCKS5 proxy should accept the WebSocket");
        server.await.unwrap();
    }

    /// Stands in for the binary, which installs its own detector at start-up.
    ///
    /// The rule itself is the app's (`frontdoor_loop_guard`); these two tests
    /// hold the plumbing — `Some` from the detector becomes the error code. The
    /// hook is first-wins for the process, so every test that needs it goes
    /// through this gate instead of racing to install its own.
    fn install_test_self_loop_detector() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            crate::hooks::install_frontdoor_self_loop_detector(|url| {
                url.contains("127.0.0.1:8084")
                    .then(|| "self loop".to_string())
            })
        });
    }

    #[test]
    fn rejects_responses_websocket_frontdoor_self_loop_before_connecting() {
        install_test_self_loop_detector();
        let raw_url = format!(
            "http://127.0.0.1:{}/v1/responses",
            frontdoor_app_port().unwrap_or(8084)
        );

        assert_eq!(
            guarded_websocket_upstream_url(
                raw_url.as_str(),
                "responses_upstream_url_invalid",
                "responses_websocket_frontdoor_self_loop",
            ),
            Err("responses_websocket_frontdoor_self_loop")
        );
    }

    #[test]
    fn websocket_proxy_url_must_be_an_allowed_origin() {
        let errors = test_error_codes();

        for value in [
            "file:///tmp/proxy",
            "http://proxy.example:8080/path",
            "http://proxy.example:8080?token=secret",
            "http://proxy.example:8080#fragment",
            "http://alice:password@proxy.example:8080",
        ] {
            let proxy = ProxySnapshot {
                enabled: Some(true),
                url: Some(value.to_string()),
                ..ProxySnapshot::default()
            };
            assert_eq!(
                resolve_websocket_proxy_url(Some(&proxy), errors),
                Err("proxy_invalid"),
                "proxy URL should be rejected: {value}"
            );
        }

        let authenticated_node = ProxySnapshot {
            enabled: Some(true),
            node_id: Some("manual-node-1".to_string()),
            url: Some("http://alice:password@proxy.example:8080".to_string()),
            ..ProxySnapshot::default()
        };
        assert_eq!(
            resolve_websocket_proxy_url(Some(&authenticated_node), errors),
            Ok(Some(
                "http://alice:password@proxy.example:8080/".to_string()
            ))
        );

        let socks = ProxySnapshot {
            enabled: Some(true),
            node_id: Some("manual-node-1".to_string()),
            url: Some("socks5://proxy.example:1080".to_string()),
            ..ProxySnapshot::default()
        };
        assert_eq!(
            resolve_websocket_proxy_url(Some(&socks), errors),
            Ok(Some("socks5h://proxy.example:1080".to_string()))
        );
    }

    #[test]
    fn unsupported_transport_profile_fails_closed() {
        let errors = test_error_codes();
        let mut decision = test_decision("ws://example.test/v1/responses", None);
        assert_eq!(
            validate_upstream_websocket_transport_profile(&decision, errors),
            Ok(())
        );

        decision.transport_profile = Some(ResolvedTransportProfile {
            profile_id: "chrome136".into(),
            backend: "unsupported_backend".into(),
            ..Default::default()
        });
        assert_eq!(
            validate_upstream_websocket_transport_profile(&decision, errors),
            Err("client_build_failed")
        );

        decision.transport_profile = Some(ResolvedTransportProfile::default());
        assert_eq!(
            validate_upstream_websocket_transport_profile(&decision, errors),
            Ok(())
        );
    }

    #[test]
    fn active_websocket_proxy_without_a_target_fails_closed() {
        let errors = test_error_codes();
        let missing = ProxySnapshot {
            enabled: Some(true),
            ..ProxySnapshot::default()
        };
        assert_eq!(
            resolve_websocket_proxy_url(Some(&missing), errors),
            Err("proxy_invalid")
        );

        // Legacy snapshots without a usable URL must never fall back to direct transport.
        let legacy_tunnel = ProxySnapshot {
            enabled: Some(true),
            mode: Some("tunnel".to_string()),
            ..ProxySnapshot::default()
        };
        assert_eq!(
            resolve_websocket_proxy_url(Some(&legacy_tunnel), errors),
            Err("proxy_invalid")
        );
        let unresolved_node = ProxySnapshot {
            enabled: Some(true),
            node_id: Some("node-1".to_string()),
            ..ProxySnapshot::default()
        };
        assert_eq!(
            resolve_websocket_proxy_url(Some(&unresolved_node), errors),
            Err("proxy_invalid")
        );
    }

    #[test]
    fn rejects_live_direct_and_sideband_frontdoor_self_loops_before_connecting() {
        install_test_self_loop_detector();
        let base_url = format!("http://127.0.0.1:{}", frontdoor_app_port().unwrap_or(8084));

        for path in ["/v1/live", "/v1/live/rtc_test"] {
            let raw_url = format!("{base_url}{path}");
            assert_eq!(
                guarded_websocket_upstream_url(
                    raw_url.as_str(),
                    "codex_live_upstream_url_invalid",
                    "codex_live_websocket_frontdoor_self_loop",
                ),
                Err("codex_live_websocket_frontdoor_self_loop"),
                "{path} must be rejected before an upstream handshake"
            );
        }
    }

    #[test]
    fn upstream_handshake_keeps_provider_auth_but_drops_transport_managed_headers() {
        let provider_headers = BTreeMap::from([
            (
                "authorization".to_string(),
                "Bearer provider-token".to_string(),
            ),
            ("x-api-key".to_string(), "provider-api-key".to_string()),
            (
                "cookie".to_string(),
                "provider_session=provider-cookie".to_string(),
            ),
            (
                "connection".to_string(),
                "keep-alive, x-provider-hop".to_string(),
            ),
            ("x-provider-hop".to_string(), "must-not-pass".to_string()),
            ("upgrade".to_string(), "websocket".to_string()),
            (
                "sec-websocket-key".to_string(),
                "downstream-nonce".to_string(),
            ),
            (
                "sec-websocket-future-field".to_string(),
                "future-value".to_string(),
            ),
            (
                "proxy-authorization".to_string(),
                "Basic must-not-pass".to_string(),
            ),
            ("x-provider-header".to_string(), "safe".to_string()),
        ]);

        let headers = websocket_handshake_headers(&provider_headers, "invalid")
            .expect("provider headers should be valid");

        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer provider-token")
        );
        assert_eq!(
            headers
                .get("x-api-key")
                .and_then(|value| value.to_str().ok()),
            Some("provider-api-key")
        );
        assert_eq!(
            headers.get("cookie").and_then(|value| value.to_str().ok()),
            Some("provider_session=provider-cookie")
        );
        assert_eq!(
            headers
                .get("x-provider-header")
                .and_then(|value| value.to_str().ok()),
            Some("safe")
        );
        for name in [
            "connection",
            "x-provider-hop",
            "upgrade",
            "sec-websocket-key",
            "sec-websocket-future-field",
            "proxy-authorization",
        ] {
            assert!(headers.get(name).is_none(), "{name} must not survive");
        }
    }

    #[tokio::test]
    async fn endpoint_connector_rejects_non_101_upgrades_without_socket() {
        let listener = crate::test_support::bind_loopback_listener().await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = read_http_request_head(&mut stream).await;
            stream
                .write_all(b"HTTP/1.1 418 I'm a teapot\r\ncontent-length: 0\r\n\r\n")
                .await
                .unwrap();
            let _ = stream.read(&mut [0u8; 1]).await;
        });
        let url = super::websocket_upstream_url(
            &format!("ws://127.0.0.1:{port}/v1/responses"),
            "invalid",
        )
        .expect("test URL should be valid");
        let result = connect_upstream_websocket_endpoint(
            url,
            HeaderMap::new(),
            test_options(None),
            test_error_codes(),
        )
        .await;
        assert_eq!(result.err(), Some("upgrade_rejected"));
        server.abort();
    }
}
