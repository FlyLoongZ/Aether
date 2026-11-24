use super::*;

pub async fn resolve_oauth_header_auth<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    transport: &AdminGatewayProviderTransportSnapshot,
) -> Result<Option<(String, String)>, ContractError> {
    Ok(
        match state.resolve_local_oauth_request_auth(transport).await? {
            Some(aether_provider_transport::LocalResolvedOAuthRequestAuth::Header {
                name,
                value,
            }) => Some((name, value)),
            _ => None,
        },
    )
}

/// As above, for the Kiro adapter's signed request.
pub async fn resolve_kiro_request_auth<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    transport: &AdminGatewayProviderTransportSnapshot,
) -> Result<Option<aether_provider_transport::kiro::KiroRequestAuth>, ContractError> {
    Ok(
        match state.resolve_local_oauth_request_auth(transport).await? {
            Some(aether_provider_transport::LocalResolvedOAuthRequestAuth::Kiro(auth)) => {
                Some(auth)
            }
            _ => None,
        },
    )
}

/// Antigravity's `project_id` plus its static identity headers.
///
/// `None` means the transport is not usable as an Antigravity call: no
/// `loadCodeAssist` result, so no project to bill the request to. The caller then
/// asks the host to hydrate the metadata once and tries again.
pub fn antigravity_identity_headers(
    transport: &AdminGatewayProviderTransportSnapshot,
) -> Option<(String, std::collections::BTreeMap<String, String>)> {
    use aether_provider_transport::antigravity::{
        build_antigravity_static_identity_headers, resolve_local_antigravity_request_auth,
        AntigravityRequestAuthSupport,
    };

    match resolve_local_antigravity_request_auth(transport) {
        AntigravityRequestAuthSupport::Supported(auth) => Some((
            auth.project_id.clone(),
            build_antigravity_static_identity_headers(&auth),
        )),
        AntigravityRequestAuthSupport::Unsupported(_) => None,
    }
}

/// Whether `current` is still the same credential context `initial` was.
///
/// It is pure — five field comparisons plus the Agent Identity task-rotation rule — so the quota
/// probe's credential stabilization can decide "the credential moved under me, start over" without
/// borrowing the host. The Agent Identity half is
/// [`aether_gateway_handler_support::oauth_local_refresh::local_oauth_transport_context_allows_reload`],
/// which the app's own OAuth reload loop calls as well; this function is the wrapper that adds the
/// five identity comparisons.
pub fn provider_transport_context_allows_credential_rotation(
    initial: &AdminGatewayProviderTransportSnapshot,
    current: &AdminGatewayProviderTransportSnapshot,
) -> bool {
    initial.provider.id == current.provider.id
        && initial.endpoint.id == current.endpoint.id
        && initial.key.id == current.key.id
        && initial.key.auth_type == current.key.auth_type
        && initial.provider.provider_type == current.provider.provider_type
        && aether_gateway_handler_support::oauth_local_refresh::local_oauth_transport_context_allows_reload(
            initial, current,
        )
}

