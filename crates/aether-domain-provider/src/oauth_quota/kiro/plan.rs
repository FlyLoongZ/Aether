use super::super::shared::{
    build_provider_quota_execution_plan, execute_provider_quota_plan,
    resolve_provider_quota_execution_timeouts, ProviderQuotaExecutionOutcome,
};
use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_contracts::{ContractError, ProxySnapshot};
use aether_provider_pool::{build_kiro_pool_quota_request, KiroPoolQuotaAuthInput};
use aether_provider_transport::kiro::KiroRequestAuth as AdminKiroRequestAuth;
use aether_provider_transport::GatewayProviderTransportSnapshot as AdminGatewayProviderTransportSnapshot;

pub async fn execute_kiro_quota_plan<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    transport: &AdminGatewayProviderTransportSnapshot,
    auth: &AdminKiroRequestAuth,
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
    let spec = build_kiro_pool_quota_request(
        &transport.key.id,
        &KiroPoolQuotaAuthInput {
            authorization_value: auth.value.clone(),
            api_region: auth.auth_config.effective_api_region().to_string(),
            kiro_version: auth.auth_config.effective_kiro_version().to_string(),
            machine_id: auth.machine_id.clone(),
            profile_arn: auth
                .auth_config
                .profile_arn_for_payload()
                .map(str::to_string),
        },
    );
    let plan = build_provider_quota_execution_plan(
        transport,
        spec,
        proxy,
        aether_provider_transport::resolve_transport_profile(transport),
        timeouts,
    );

    execute_provider_quota_plan(state, transport, plan, "kiro").await
}
