//! The Kiro web-search path lives in
//! `aether_gateway_upstream_transport::kiro_web_search`.
//!
//! What stays is the port implementation: two catalogue reads and the
//! runtime-state handle the prompt-cache ledger needs.

use aether_contracts::ContractError;
use aether_gateway_upstream_transport::kiro_web_search::{KiroProviderRow, KiroWebSearchHost};

pub(crate) use aether_gateway_upstream_transport::kiro_web_search::maybe_execute_kiro_web_search_stream;

use crate::AppState;

#[async_trait::async_trait]
impl KiroWebSearchHost for AppState {
    async fn kiro_transport_snapshot(
        &self,
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
    ) -> Result<Option<aether_provider_transport::GatewayProviderTransportSnapshot>, ContractError>
    {
        AppState::read_provider_transport_snapshot(self, provider_id, endpoint_id, key_id)
            .await
            .map_err(crate::GatewayError::into_contract_error)
    }

    async fn kiro_provider_row(
        &self,
        provider_id: &str,
    ) -> Result<Option<KiroProviderRow>, ContractError> {
        let providers = AppState::read_provider_catalog_providers_by_ids(
            self,
            std::slice::from_ref(&provider_id.to_string()),
        )
        .await
        .map_err(crate::GatewayError::into_contract_error)?;
        Ok(providers
            .into_iter()
            .find(|provider| provider.id == provider_id)
            .map(|provider| KiroProviderRow {
                provider_type: provider.provider_type,
                config: provider.config,
            }))
    }

    fn kiro_runtime_state(&self) -> &aether_runtime_state::RuntimeState {
        AppState::runtime_state(self)
    }
}
