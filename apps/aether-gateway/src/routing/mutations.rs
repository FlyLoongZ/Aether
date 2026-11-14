use aether_routing_core::{
    apply_routing_mutation_plan as apply_core_routing_mutation_plan, MutationPlan,
    RoutingResolutionError,
};
use http::{HeaderMap, StatusCode};
use serde_json::Value;

use crate::GatewayError;

#[cfg(test)]
use aether_routing_core::RoutingHeaderPatch;
#[cfg(test)]
const INVALID_ROUTING_MUTATION_MESSAGE: &str = "invalid routing mutation";

pub(crate) fn apply_routing_mutation_plan(
    body: &mut Value,
    headers: &mut HeaderMap,
    plan: &MutationPlan,
) -> Result<(), GatewayError> {
    apply_core_routing_mutation_plan(body, headers, plan).map_err(gateway_routing_mutation_error)
}

fn gateway_routing_mutation_error(error: RoutingResolutionError) -> GatewayError {
    GatewayError::Client {
        status: StatusCode::BAD_REQUEST,
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use aether_routing_core::RoutingJsonPatchOperation;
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

        let error = apply_routing_mutation_plan(
            &mut json!({"model": "test"}),
            &mut HeaderMap::new(),
            &plan,
        )
        .expect_err("invalid pointer should fail");

        assert!(matches!(
            error,
            GatewayError::Client {
                status: StatusCode::BAD_REQUEST,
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

        let error = apply_routing_mutation_plan(
            &mut json!({"model": "test"}),
            &mut HeaderMap::new(),
            &plan,
        )
        .expect_err("invalid header should fail");

        assert!(matches!(
            error,
            GatewayError::Client {
                status: StatusCode::BAD_REQUEST,
                ref message,
            } if message == INVALID_ROUTING_MUTATION_MESSAGE && !message.contains(secret)
        ));
    }
}
