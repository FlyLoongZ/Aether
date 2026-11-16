//! The `OAuthHttpExecutor` implementation the gateway hands to every OAuth adapter.
//!
//! The two network paths:
//!
//! * **Direct**: identity OAuth (login / bind) and any request the host declared local.
//!   The URL is validated by [`super::endpoint`], DNS is resolved once under limits, the
//!   addresses are pinned into a dedicated `reqwest::Client` with proxies and redirects
//!   disabled, and the body is bounded.
//! * **Host execution runtime**: provider account operations, which must look exactly
//!   like any other upstream call. Those are handed to
//!   [`ExecutionRuntimeHost::execute_sync_plan`]; the crate only builds the plan and
//!   converts the result back.
//!
//! What is not here: the `AppState` (the host is a type parameter), the gateway error type
//! (`ContractError` in, `OAuthError` out), and the app's `AdminAppState` wrapper.

use std::collections::BTreeMap;

use aether_contracts::{
    ContractError, ExecutionPlan, ExecutionResult, ExecutionTimeouts, RequestBody, ResponseBody,
    EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER,
};
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use reqwest::header::CONTENT_ENCODING;

use crate::core::OAuthError;
use crate::gateway::endpoint::{
    build_pinned_identity_oauth_client, collect_identity_oauth_response_body,
    resolve_identity_oauth_endpoint, IdentityOAuthEndpointPolicy,
};
use crate::gateway::execution_limits::{
    decode_base64_body_with_limit, with_upstream_response_body_limit,
};
use crate::gateway::ports::ExecutionRuntimeHost;
use crate::network::{OAuthHttpExecutor, OAuthHttpRequest, OAuthHttpResponse, OAuthNetworkPolicy};
use crate::oauth_pure::{
    decode_response_bytes_with_limit, identity_oauth_headers, identity_oauth_route,
    IdentityOAuthRoute, OAUTH_RESPONSE_BODY_LIMIT_BYTES,
};

/// An [`OAuthHttpExecutor`] backed by a host's execution runtime.
///
/// `H` is the host (the gateway passes its `AppState`); every call goes through
/// the [`ExecutionRuntimeHost`] port, so no host type is named here.
#[derive(Clone)]
pub struct GatewayOAuthHttpExecutor<H> {
    host: H,
}

impl<H> GatewayOAuthHttpExecutor<H> {
    pub fn new(host: H) -> Self {
        Self { host }
    }

    /// The host this executor was built with.
    pub fn host(&self) -> &H {
        &self.host
    }
}

#[async_trait]
impl<H> OAuthHttpExecutor for GatewayOAuthHttpExecutor<H>
where
    H: ExecutionRuntimeHost,
{
    async fn execute(&self, request: OAuthHttpRequest) -> Result<OAuthHttpResponse, OAuthError> {
        match request.network.policy {
            OAuthNetworkPolicy::DirectOnly | OAuthNetworkPolicy::DirectOrSystemProxy => {
                match identity_oauth_route(request.network.policy, request.network.proxy.as_ref())?
                {
                    IdentityOAuthRoute::Direct => {
                        execute_direct_identity_oauth(&self.host, request).await
                    }
                }
            }
            OAuthNetworkPolicy::ProviderOperationProxy => {
                // A host-declared local endpoint (the gateway's registered
                // loopback token URLs) cannot be reached by a remote execution
                // runtime, so it is connected to directly.
                if self.host.is_trusted_local_endpoint(request.url.as_str()) {
                    return execute_direct_identity_oauth(&self.host, request).await;
                }
                execute_provider_oauth_via_runtime(&self.host, request).await
            }
        }
    }
}

async fn execute_provider_oauth_via_runtime<H>(
    host: &H,
    request: OAuthHttpRequest,
) -> Result<OAuthHttpResponse, OAuthError>
where
    H: ExecutionRuntimeHost,
{
    let plan = oauth_execution_plan(request, false);
    let result = host
        .execute_sync_plan(&plan)
        .await
        .map_err(contract_error_to_oauth_error)?;
    Ok(execution_result_to_oauth_response(&result))
}

/// Build the execution plan for a provider-operation OAuth request.
///
/// The OAuth request already carries everything a plan needs, so this is pure:
/// no host state, no I/O. The scoped response-body limit is applied here (not
/// by the host) because it is part of the OAuth response contract.
pub fn oauth_execution_plan(
    request: OAuthHttpRequest,
    force_disable_redirects: bool,
) -> ExecutionPlan {
    let OAuthHttpRequest {
        request_id,
        method,
        url,
        mut headers,
        content_type,
        json_body,
        body_bytes,
        network,
        transport_profile,
    } = request;
    let body = if let Some(json_body) = json_body {
        RequestBody::from_json(json_body)
    } else {
        RequestBody {
            json_body: None,
            body_bytes_b64: body_bytes.map(|bytes| STANDARD.encode(bytes)),
            body_ref: None,
        }
    };
    let timeouts = network.timeouts;
    if force_disable_redirects {
        headers.insert(
            EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER.to_string(),
            "false".to_string(),
        );
    } else {
        headers
            .entry(EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER.to_string())
            .or_insert_with(|| "true".to_string());
    }
    let plan = ExecutionPlan {
        request_id,
        candidate_id: None,
        provider_name: Some("oauth".to_string()),
        provider_id: String::new(),
        endpoint_id: String::new(),
        key_id: String::new(),
        method: method.as_str().to_string(),
        url,
        headers,
        content_type,
        content_encoding: None,
        body,
        stream: false,
        client_api_format: "oauth:exchange".to_string(),
        provider_api_format: "oauth:exchange".to_string(),
        model_name: Some("oauth-exchange".to_string()),
        proxy: network.proxy,
        transport_profile,
        timeouts: Some(ExecutionTimeouts {
            connect_ms: Some(timeouts.connect_ms),
            read_ms: Some(timeouts.read_ms),
            write_ms: Some(timeouts.write_ms),
            pool_ms: Some(timeouts.connect_ms),
            total_ms: Some(timeouts.total_ms),
            ..ExecutionTimeouts::default()
        }),
    };
    with_upstream_response_body_limit(&plan, OAUTH_RESPONSE_BODY_LIMIT_BYTES)
}

/// The validation policy for `url`: local only when the host says so.
pub fn identity_oauth_endpoint_policy<H>(host: &H, url: &str) -> IdentityOAuthEndpointPolicy
where
    H: ExecutionRuntimeHost + ?Sized,
{
    if host.is_trusted_local_endpoint(url) {
        IdentityOAuthEndpointPolicy::LocalOverride
    } else {
        IdentityOAuthEndpointPolicy::PublicHttps
    }
}

async fn execute_direct_identity_oauth<H>(
    host: &H,
    request: OAuthHttpRequest,
) -> Result<OAuthHttpResponse, OAuthError>
where
    H: ExecutionRuntimeHost,
{
    let endpoint_policy = identity_oauth_endpoint_policy(host, &request.url);
    let target = resolve_identity_oauth_endpoint(&request.url, endpoint_policy).await?;
    let client = build_pinned_identity_oauth_client(
        target.host.as_str(),
        &target.addrs,
        request.network.timeouts,
    )?;
    let headers = identity_oauth_headers(&request.headers, request.content_type.as_deref())?;
    let mut builder = client.request(request.method, target.url).headers(headers);
    if let Some(json_body) = request.json_body {
        builder = builder.json(&json_body);
    } else if let Some(body_bytes) = request.body_bytes {
        builder = builder.body(body_bytes);
    }

    let response = builder
        .send()
        .await
        .map_err(|_| OAuthError::transport("identity OAuth request failed"))?;
    let status_code = response.status().as_u16();
    let content_encoding = response
        .headers()
        .get(CONTENT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .map(ToOwned::to_owned);
    let body_bytes = collect_identity_oauth_response_body(response).await?;
    let decoded = decode_response_bytes_with_limit(
        &body_bytes,
        content_encoding.as_deref(),
        OAUTH_RESPONSE_BODY_LIMIT_BYTES,
    )?
    .unwrap_or(body_bytes);
    Ok(OAuthHttpResponse {
        status_code,
        body_text: String::from_utf8_lossy(&decoded).to_string(),
        json_body: serde_json::from_slice(&decoded).ok(),
    })
}

/// Convert an execution result into the OAuth response shape.
pub fn execution_result_to_oauth_response(result: &ExecutionResult) -> OAuthHttpResponse {
    OAuthHttpResponse {
        status_code: result.status_code,
        body_text: execution_body_text(result),
        json_body: execution_json_body(result),
    }
}

fn execution_json_body(result: &ExecutionResult) -> Option<serde_json::Value> {
    result
        .body
        .as_ref()
        .and_then(|body| body.json_body.clone())
        .or_else(|| {
            result
                .body
                .as_ref()
                .and_then(|body| execution_body_bytes(&result.headers, body))
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        })
}

fn execution_body_text(result: &ExecutionResult) -> String {
    result
        .body
        .as_ref()
        .and_then(|body| execution_body_bytes(&result.headers, body))
        .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
        .or_else(|| {
            result
                .body
                .as_ref()
                .and_then(|body| body.json_body.as_ref())
                .and_then(|value| serde_json::to_string(value).ok())
        })
        .unwrap_or_default()
}

fn execution_body_bytes(
    headers: &BTreeMap<String, String>,
    body: &ResponseBody,
) -> Option<Vec<u8>> {
    let bytes = body.body_bytes_b64.as_deref().and_then(|value| {
        decode_base64_body_with_limit(value, OAUTH_RESPONSE_BODY_LIMIT_BYTES).ok()
    })?;
    decode_response_bytes_with_limit(
        &bytes,
        headers.get("content-encoding").map(String::as_str),
        OAUTH_RESPONSE_BODY_LIMIT_BYTES,
    )
    .ok()
    .flatten()
    .or(Some(bytes))
}

/// Map a host execution failure onto the OAuth error surface.
///
/// Variants are matched instead of going through `Display`, because
/// `ContractError`'s `Display` deliberately collapses `Internal(_)` to
/// `"internal error"` — the operator-facing message would be lost, and the
/// gateway used to forward it verbatim.
pub fn contract_error_to_oauth_error(error: ContractError) -> OAuthError {
    match error {
        ContractError::Client { message, .. } | ContractError::Internal(message) => {
            OAuthError::Transport(message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{oauth_execution_plan, GatewayOAuthHttpExecutor};
    use crate::core::OAuthError;
    use crate::gateway::endpoint::IdentityOAuthEndpointPolicy;
    use crate::gateway::execution_limits::EXECUTION_RESPONSE_BODY_LIMIT_HEADER;
    use crate::gateway::ports::ExecutionRuntimeHost;
    use crate::network::{
        OAuthHttpExecutor, OAuthHttpRequest, OAuthNetworkContext, OAuthNetworkPolicy, OAuthTimeouts,
    };
    use crate::oauth_pure::{
        identity_oauth_redirect_policy, identity_oauth_route, IdentityOAuthRoute,
        OAUTH_RESPONSE_BODY_LIMIT_BYTES,
    };
    use aether_contracts::{
        ContractError, ExecutionPlan, ExecutionResult, ProxySnapshot,
        EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER,
    };
    use async_trait::async_trait;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    fn identity_request(proxy: Option<ProxySnapshot>) -> OAuthHttpRequest {
        OAuthHttpRequest {
            request_id: "identity-oauth:test".to_string(),
            method: reqwest::Method::GET,
            url: "https://oauth.example.test/userinfo".to_string(),
            headers: BTreeMap::new(),
            content_type: None,
            json_body: None,
            body_bytes: None,
            network: OAuthNetworkContext {
                policy: OAuthNetworkPolicy::DirectOrSystemProxy,
                requirement: crate::network::NetworkRequirement::Optional,
                proxy,
                timeouts: OAuthTimeouts::DIRECT_DEFAULT,
            },
            transport_profile: None,
        }
    }

    #[test]
    fn identity_oauth_disables_redirects_for_direct_requests() {
        assert_eq!(
            format!("{:?}", identity_oauth_redirect_policy()),
            "Policy(None)"
        );

        let plan = oauth_execution_plan(identity_request(None), true);
        assert_eq!(
            plan.headers
                .get(EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER)
                .map(String::as_str),
            Some("false")
        );
        assert_eq!(
            plan.headers.get(EXECUTION_RESPONSE_BODY_LIMIT_HEADER),
            Some(&OAUTH_RESPONSE_BODY_LIMIT_BYTES.to_string())
        );
    }

    #[test]
    fn identity_oauth_rejects_forward_proxy_snapshots() {
        let proxy = ProxySnapshot {
            enabled: Some(true),
            mode: Some("http".to_string()),
            url: Some("http://proxy.example.test:8080".to_string()),
            ..ProxySnapshot::default()
        };

        assert!(
            identity_oauth_route(OAuthNetworkPolicy::DirectOrSystemProxy, Some(&proxy)).is_err()
        );
        assert_eq!(
            identity_oauth_route(OAuthNetworkPolicy::DirectOrSystemProxy, None).unwrap(),
            IdentityOAuthRoute::Direct
        );
    }

    // Persisted pre-removal snapshots must fail closed rather than become direct requests.
    #[test]
    fn identity_oauth_rejects_legacy_tunnel_snapshots() {
        let proxy = ProxySnapshot {
            enabled: Some(true),
            mode: Some("tunnel".to_string()),
            node_id: Some("node-1".to_string()),
            ..ProxySnapshot::default()
        };

        assert!(
            identity_oauth_route(OAuthNetworkPolicy::DirectOrSystemProxy, Some(&proxy)).is_err()
        );
    }

    #[test]
    fn oauth_response_decoder_rejects_decompression_bombs() {
        use crate::oauth_pure::decode_response_bytes_with_limit;
        use std::io::Write;

        let payload = b"123456789";
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder
            .write_all(payload)
            .expect("gzip payload should write");
        let encoded = encoder.finish().expect("gzip payload should finish");

        let error = decode_response_bytes_with_limit(&encoded, Some("gzip"), 8)
            .expect_err("decoded OAuth body above the limit must fail closed");

        assert!(error.to_string().contains("exceeds"));
    }

    #[test]
    fn oauth_execution_body_rejects_oversized_base64_before_decode() {
        use crate::gateway::execution_limits::maximum_base64_len_for_decoded_limit;

        let encoded_limit = maximum_base64_len_for_decoded_limit(OAUTH_RESPONSE_BODY_LIMIT_BYTES);
        let body = aether_contracts::ResponseBody {
            json_body: None,
            body_bytes_b64: Some("A".repeat(encoded_limit + 1)),
        };

        assert!(super::execution_body_bytes(&BTreeMap::new(), &body).is_none());
    }

    #[test]
    fn endpoint_policy_follows_the_host_declaration() {
        let host = StubHost::default();
        assert_eq!(
            super::identity_oauth_endpoint_policy(&host, "https://oauth.example.test/token"),
            IdentityOAuthEndpointPolicy::PublicHttps
        );
        assert_eq!(
            super::identity_oauth_endpoint_policy(&host, "http://127.0.0.1:1/token"),
            IdentityOAuthEndpointPolicy::PublicHttps
        );

        let host = StubHost {
            trusted_local: Mutex::new(vec!["http://127.0.0.1:1".to_string()]),
            ..StubHost::default()
        };
        assert_eq!(
            super::identity_oauth_endpoint_policy(&host, "http://127.0.0.1:1/token"),
            IdentityOAuthEndpointPolicy::LocalOverride
        );
    }

    #[derive(Default)]
    struct StubHost {
        plan_calls: AtomicUsize,
        last_method: Mutex<Option<String>>,
        trusted_local: Mutex<Vec<String>>,
        plan_result: Mutex<Option<Result<ExecutionResult, ContractError>>>,
    }

    impl StubHost {
        fn with_result(result: ExecutionResult) -> Self {
            Self {
                plan_result: Mutex::new(Some(Ok(result))),
                ..Self::default()
            }
        }

        fn with_failure(error: ContractError) -> Self {
            Self {
                plan_result: Mutex::new(Some(Err(error))),
                ..Self::default()
            }
        }
    }

    #[async_trait]
    impl ExecutionRuntimeHost for StubHost {
        async fn execute_sync_plan(
            &self,
            plan: &ExecutionPlan,
        ) -> Result<ExecutionResult, ContractError> {
            self.plan_calls.fetch_add(1, Ordering::SeqCst);
            *self.last_method.lock().unwrap() = Some(plan.method.clone());
            self.plan_result
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Err(ContractError::Internal("no stub result".to_string())))
        }

        fn is_trusted_local_endpoint(&self, url: &str) -> bool {
            self.trusted_local
                .lock()
                .unwrap()
                .iter()
                .any(|prefix| url.starts_with(prefix.as_str()))
        }
    }

    fn provider_operation_request(url: &str) -> OAuthHttpRequest {
        OAuthHttpRequest {
            request_id: "provider-oauth:test".to_string(),
            method: reqwest::Method::POST,
            url: url.to_string(),
            headers: BTreeMap::new(),
            content_type: Some("application/x-www-form-urlencoded".to_string()),
            json_body: Some(serde_json::json!({"grant_type": "refresh_token"})),
            body_bytes: None,
            network: OAuthNetworkContext::provider_operation(None),
            transport_profile: None,
        }
    }

    fn execution_result() -> ExecutionResult {
        ExecutionResult {
            request_id: "provider-oauth:test".to_string(),
            candidate_id: None,
            status_code: 200,
            headers: BTreeMap::new(),
            response_observation: None,
            body: Some(aether_contracts::ResponseBody {
                json_body: Some(serde_json::json!({"access_token": "token-canary"})),
                body_bytes_b64: None,
            }),
            telemetry: None,
            error: None,
        }
    }

    fn transport_message(error: &OAuthError) -> &str {
        match error {
            OAuthError::Transport(message) => message.as_str(),
            other => panic!("expected a transport error, got {other}"),
        }
    }

    #[tokio::test]
    async fn provider_operations_go_through_the_host_execution_runtime() {
        let host = StubHost::with_result(execution_result());
        let executor = GatewayOAuthHttpExecutor::new(host);

        let response = executor
            .execute(provider_operation_request(
                "https://oauth.example.test/token",
            ))
            .await
            .expect("host execution should succeed");

        assert_eq!(response.status_code, 200);
        assert_eq!(
            response
                .json_body
                .as_ref()
                .and_then(|body| body.get("access_token")),
            Some(&serde_json::json!("token-canary"))
        );
        assert_eq!(executor.host().plan_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            executor.host().last_method.lock().unwrap().as_deref(),
            Some("POST")
        );
    }

    #[tokio::test]
    async fn host_execution_failure_keeps_the_contract_error_payload() {
        let executor = GatewayOAuthHttpExecutor::new(StubHost::with_failure(
            ContractError::Internal("upstream proxy node is exhausted".to_string()),
        ));

        let error = executor
            .execute(provider_operation_request(
                "https://oauth.example.test/token",
            ))
            .await
            .expect_err("host execution failure must propagate");

        assert_eq!(
            transport_message(&error),
            "upstream proxy node is exhausted"
        );
    }

    #[tokio::test]
    async fn trusted_local_endpoints_bypass_the_execution_runtime() {
        let host = StubHost {
            trusted_local: Mutex::new(vec!["http://10.0.0.1".to_string()]),
            ..StubHost::default()
        };
        let executor = GatewayOAuthHttpExecutor::new(host);

        // The host declared the endpoint local, so the executor takes the
        // direct path: it validates the URL as a local endpoint (a non-loopback
        // literal is rejected) instead of building a plan. `plan_calls == 0` is
        // the observable proof, and no packet leaves the process.
        let error = executor
            .execute(provider_operation_request("http://10.0.0.1/token"))
            .await
            .expect_err("a local endpoint must be a loopback literal");

        assert_eq!(
            transport_message(&error),
            "local identity OAuth endpoint must use a loopback IP literal"
        );
        assert_eq!(executor.host().plan_calls.load(Ordering::SeqCst), 0);
    }
}
