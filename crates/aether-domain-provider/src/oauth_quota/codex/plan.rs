use super::super::shared::{
    build_provider_quota_execution_plan, execute_provider_quota_plan,
    resolve_provider_quota_execution_timeouts, ProviderQuotaExecutionOutcome,
};
use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_contracts::{ContractError, ProxySnapshot};
use aether_provider_pool::{
    build_codex_pool_quota_request, build_codex_pool_reset_credit_consume_request,
    build_codex_pool_reset_credits_request, ProviderPoolQuotaRequestSpec,
};
use aether_provider_transport::GatewayProviderTransportSnapshot as AdminGatewayProviderTransportSnapshot;

fn codex_auth_config(
    transport: &AdminGatewayProviderTransportSnapshot,
) -> Option<serde_json::Value> {
    transport
        .key
        .decrypted_auth_config
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
}

pub fn build_codex_quota_request_spec(
    transport: &AdminGatewayProviderTransportSnapshot,
    resolved_oauth_auth: Option<(String, String)>,
) -> Result<ProviderPoolQuotaRequestSpec, String> {
    let auth_config = codex_auth_config(transport);
    let mut request = build_codex_pool_quota_request(
        &transport.key.id,
        resolved_oauth_auth,
        Some(transport.key.decrypted_api_key.as_str()),
        auth_config.as_ref(),
    )?;
    aether_provider_transport::apply_local_auth_config_header_overrides(
        &mut request.headers,
        transport.key.decrypted_auth_config.as_deref(),
    );
    Ok(request)
}

pub fn build_codex_reset_credits_request_spec(
    transport: &AdminGatewayProviderTransportSnapshot,
    resolved_oauth_auth: Option<(String, String)>,
) -> Result<ProviderPoolQuotaRequestSpec, String> {
    let auth_config = codex_auth_config(transport);
    let mut request = build_codex_pool_reset_credits_request(
        &transport.key.id,
        resolved_oauth_auth,
        Some(transport.key.decrypted_api_key.as_str()),
        auth_config.as_ref(),
    )?;
    aether_provider_transport::apply_local_auth_config_header_overrides(
        &mut request.headers,
        transport.key.decrypted_auth_config.as_deref(),
    );
    Ok(request)
}

pub fn build_codex_reset_credit_consume_request_spec(
    transport: &AdminGatewayProviderTransportSnapshot,
    resolved_oauth_auth: Option<(String, String)>,
    idempotency_key: &str,
) -> Result<ProviderPoolQuotaRequestSpec, String> {
    let auth_config = codex_auth_config(transport);
    let mut request = build_codex_pool_reset_credit_consume_request(
        &transport.key.id,
        resolved_oauth_auth,
        Some(transport.key.decrypted_api_key.as_str()),
        auth_config.as_ref(),
        idempotency_key,
    )?;
    aether_provider_transport::apply_local_auth_config_header_overrides(
        &mut request.headers,
        transport.key.decrypted_auth_config.as_deref(),
    );
    Ok(request)
}

pub async fn execute_codex_quota_plan<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    transport: &AdminGatewayProviderTransportSnapshot,
    spec: ProviderPoolQuotaRequestSpec,
    proxy_override: Option<&ProxySnapshot>,
) -> Result<ProviderQuotaExecutionOutcome, ContractError> {
    let proxy = match proxy_override {
        Some(proxy) => Some(proxy.clone()),
        None => state.resolve_transport_proxy_snapshot(transport).await,
    };
    let timeouts = Some(resolve_provider_quota_execution_timeouts(
        aether_provider_transport::resolve_transport_execution_timeouts(transport),
        proxy.as_ref(),
    ));
    let plan = build_provider_quota_execution_plan(
        transport,
        spec,
        proxy,
        aether_provider_transport::resolve_transport_profile(transport),
        timeouts,
    );
    execute_provider_quota_plan(state, transport, plan, "codex").await
}

pub async fn execute_codex_reset_credit_plan<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    transport: &AdminGatewayProviderTransportSnapshot,
    spec: ProviderPoolQuotaRequestSpec,
    proxy_override: Option<&ProxySnapshot>,
) -> Result<ProviderQuotaExecutionOutcome, ContractError> {
    let proxy = match proxy_override {
        Some(proxy) => Some(proxy.clone()),
        None => state.resolve_transport_proxy_snapshot(transport).await,
    };
    let timeouts = Some(resolve_provider_quota_execution_timeouts(
        aether_provider_transport::resolve_transport_execution_timeouts(transport),
        proxy.as_ref(),
    ));
    let plan = build_provider_quota_execution_plan(
        transport,
        spec,
        proxy,
        aether_provider_transport::resolve_transport_profile(transport),
        timeouts,
    );
    execute_provider_quota_plan(state, transport, plan, "codex_reset_credit").await
}
