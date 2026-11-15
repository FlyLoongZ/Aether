//! Applying a routing group's mutation plan to a request.
//!
//! The patch primitives live in the crate's private `apply` module; this is the
//! gateway-facing entry point that narrows their failure to [`ContractError`].

use aether_contracts::ContractError;
use http::HeaderMap;
use serde_json::Value;

use crate::{apply_routing_mutation_plan as apply_core_routing_mutation_plan, MutationPlan};

#[cfg(test)]
use crate::RoutingHeaderPatch;
#[cfg(test)]
const INVALID_ROUTING_MUTATION_MESSAGE: &str = "invalid routing mutation";

/// Apply a validated mutation plan to a request body and headers.
///
/// Deliberately not the same name as [`crate::apply_routing_mutation_plan`]:
/// that one reports `RoutingResolutionError`, this one the cross-crate
/// [`ContractError`]. One name for two error types would be a trap at the call
/// site.
pub fn apply_routing_mutation_plan_to_request(
    body: &mut Value,
    headers: &mut HeaderMap,
    plan: &MutationPlan,
) -> Result<(), ContractError> {
    apply_core_routing_mutation_plan(body, headers, plan).map_err(ContractError::from)
}

#[cfg(test)]
mod tests {
    use crate::RoutingJsonPatchOperation;
    use serde_json::json;

    use super::*;

    #[test]
    fn body_mutation_errors_do_not_echo_json_pointer() {
        let secret = "https://internal.example/?token=Bearer-secret";
        let plan = MutationPlan {
            body_patch: vec![RoutingJsonPatchOperation::Replace {
                path: secret.to_string(),
                value: json!("replacement"),
            }],
            ..MutationPlan::default()
        };

        let error = apply_routing_mutation_plan_to_request(
            &mut json!({"model": "test"}),
            &mut HeaderMap::new(),
            &plan,
        )
        .expect_err("invalid pointer should fail");

        assert!(matches!(
            error,
            ContractError::Client {
                status: 400,
                ref message,
            } if message == INVALID_ROUTING_MUTATION_MESSAGE && !message.contains(secret)
        ));
    }

    #[test]
    fn header_mutation_errors_do_not_echo_header_name() {
        let secret = "Authorization: Bearer secret";
        let plan = MutationPlan {
            header_patch: vec![RoutingHeaderPatch::Remove {
                name: secret.to_string(),
            }],
            ..MutationPlan::default()
        };

        let error = apply_routing_mutation_plan_to_request(
            &mut json!({"model": "test"}),
            &mut HeaderMap::new(),
            &plan,
        )
        .expect_err("invalid header should fail");

        assert!(matches!(
            error,
            ContractError::Client {
                status: 400,
                ref message,
            } if message == INVALID_ROUTING_MUTATION_MESSAGE && !message.contains(secret)
        ));
    }
}
