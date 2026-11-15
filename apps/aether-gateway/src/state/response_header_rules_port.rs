//! `AppState` implementation of the endpoint response header rules port.
//!
//! The rule *application* moved to `aether-provider-transport` so that
//! `ai_serving` and `execution_runtime` stop referencing each other. Reading the
//! rules still needs the provider catalog, which only the app can do, so the
//! read stays here behind `EndpointResponseHeaderRulesSource`.

use std::time::Duration;

use aether_provider_transport::client_response_headers::EndpointResponseHeaderRulesSource;
use async_trait::async_trait;
use serde_json::Value;
use tracing::warn;

use super::AppState;
use crate::execution_runtime::endpoint_response_header_rules_from_config;

const RESPONSE_HEADER_RULES_CACHE_TTL: Duration = Duration::from_secs(5);

#[async_trait]
impl EndpointResponseHeaderRulesSource for AppState {
    async fn endpoint_response_header_rules(&self, endpoint_id: &str) -> Option<Value> {
        let endpoint_id = endpoint_id.trim();
        if endpoint_id.is_empty() {
            return None;
        }
        let endpoint_id = endpoint_id.to_string();

        let endpoint_id_for_load = endpoint_id.clone();
        match self
            .endpoint_response_header_rules_cache
            .get_or_load(endpoint_id, RESPONSE_HEADER_RULES_CACHE_TTL, || async {
                self.read_provider_catalog_endpoints_by_ids(std::slice::from_ref(
                    &endpoint_id_for_load,
                ))
                .await
                .map(|endpoints| {
                    endpoints.into_iter().next().and_then(|endpoint| {
                        endpoint_response_header_rules_from_config(endpoint.config.as_ref())
                            .cloned()
                    })
                })
            })
            .await
        {
            Ok(rules) => rules,
            Err(err) => {
                warn!(
                    event_name = "response_header_rules_endpoint_read_failed",
                    log_type = "ops",
                    endpoint_id = %endpoint_id_for_load,
                    error = ?err,
                    "gateway failed to read endpoint response header rules; skipping response header edits"
                );
                None
            }
        }
    }
}
