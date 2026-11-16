use std::sync::OnceLock;

use url::Url;

const DEFAULT_APP_PORT: u16 = 8084;

static GATEWAY_FRONTDOOR_APP_PORT: OnceLock<u16> = OnceLock::new();

pub(crate) fn frontdoor_self_loop_public_ai_path(path: &str) -> bool {
    matches!(
        path,
        "/v1/messages"
            | "/v1/messages/count_tokens"
            | "/v1/chat/completions"
            | "/v1/embeddings"
            | "/v1/rerank"
            | "/v1/responses"
            | "/v1/responses/compact"
            | "/v1/memories/trace_summarize"
            | "/v1/realtime"
            | "/v1/realtime/calls"
            | "/v1/live"
            | "/v1/alpha/search"
            | "/v1beta/files"
            | "/upload/v1beta/files"
    ) || path.starts_with("/v1/live/")
        || path.starts_with("/v1beta/files/")
        || path.starts_with("/v1internal:")
        || is_gemini_generation_path(path)
}

pub fn set_gateway_frontdoor_app_port(app_port: u16) {
    let _ = GATEWAY_FRONTDOOR_APP_PORT.set(app_port);
    // The upstream transport crate writes the request but cannot read this
    // port: it is set here, after start-up parsed the config. Installing the
    // detector as a function pointer rather than copying the module is what
    // keeps the two pointing at the same value.
    aether_gateway_upstream_transport::install_frontdoor_self_loop_detector(
        gateway_frontdoor_self_loop_guard_error,
    );
}

#[cfg(test)]
pub(crate) fn configured_gateway_frontdoor_base_url() -> String {
    format!(
        "http://127.0.0.1:{}",
        configured_gateway_frontdoor_app_port()
    )
}

pub(crate) fn gateway_frontdoor_self_loop_guard_error(url: &str) -> Option<String> {
    gateway_frontdoor_self_loop_guard_error_with_port(configured_gateway_frontdoor_app_port(), url)
}

pub(crate) fn gateway_frontdoor_self_loop_guard_error_with_port(
    app_port: u16,
    url: &str,
) -> Option<String> {
    gateway_frontdoor_self_loop_guard_matches_with_port(app_port, url).then(|| {
        // Do not echo the configured target: provider URLs can carry API keys,
        // signed query parameters, or proxy credentials.
        "upstream execution target resolves back to the local aether-gateway frontdoor".to_string()
    })
}

pub(crate) fn gateway_frontdoor_self_loop_guard_matches_with_port(
    app_port: u16,
    url: &str,
) -> bool {
    if app_port == 0 {
        return false;
    }
    let Some(target_url) = Url::parse(url).ok() else {
        return false;
    };
    if !frontdoor_self_loop_public_ai_path(target_url.path()) {
        return false;
    }

    let Some(target_host) = target_url.host_str() else {
        return false;
    };
    let Some(target_port) = target_url.port_or_known_default() else {
        return false;
    };
    if target_port != app_port {
        return false;
    }

    is_loopbackish_host(normalize_host_for_frontdoor_loop_guard(target_host).as_str())
}

fn is_gemini_generation_path(path: &str) -> bool {
    path.strip_prefix("/v1/models/")
        .or_else(|| path.strip_prefix("/v1beta/models/"))
        .is_some_and(|suffix| {
            suffix.contains(":generateContent") || suffix.contains(":streamGenerateContent")
        })
}

fn configured_gateway_frontdoor_app_port() -> u16 {
    GATEWAY_FRONTDOOR_APP_PORT
        .get()
        .copied()
        .or_else(|| {
            std::env::var("APP_PORT")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .and_then(|value| value.parse::<u16>().ok())
                .filter(|value| *value > 0)
        })
        .unwrap_or(DEFAULT_APP_PORT)
}

fn normalize_host_for_frontdoor_loop_guard(host: &str) -> String {
    host.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase()
}

fn is_loopbackish_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }

    // The execution URL validator deliberately permits literal loopback HTTP
    // targets for local providers.  The frontdoor loop guard must therefore
    // use IP semantics instead of a short allowlist: every address in
    // 127.0.0.0/8 can reach a listener bound to 0.0.0.0, and IPv4-mapped
    // IPv6 forms can represent the same destinations.
    let Ok(address) = host.parse::<std::net::IpAddr>() else {
        return false;
    };
    match address {
        std::net::IpAddr::V4(address) => address.is_loopback() || address.is_unspecified(),
        std::net::IpAddr::V6(address) => {
            address.is_loopback()
                || address.is_unspecified()
                || address
                    .to_ipv4()
                    .is_some_and(|mapped| mapped.is_loopback() || mapped.is_unspecified())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        frontdoor_self_loop_public_ai_path, gateway_frontdoor_self_loop_guard_matches_with_port,
    };

    #[test]
    fn realtime_is_protected_from_frontdoor_self_loops() {
        assert!(frontdoor_self_loop_public_ai_path("/v1/realtime"));
        assert!(frontdoor_self_loop_public_ai_path("/v1/realtime/calls"));
        assert!(gateway_frontdoor_self_loop_guard_matches_with_port(
            8084,
            "ws://127.0.0.1:8084/v1/realtime?model=gpt-realtime"
        ));
        assert!(gateway_frontdoor_self_loop_guard_matches_with_port(
            8084,
            "wss://localhost:8084/v1/realtime?model=gpt-realtime"
        ));
    }
}
