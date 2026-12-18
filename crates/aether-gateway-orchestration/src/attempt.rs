use aether_ai_serving::{AiExecutionAttempt, STICKY_KEY_ATTEMPTS_REPORT_FIELD};
use aether_scheduler_core::parse_request_candidate_report_context;
use serde_json::Value;
use uuid::Uuid;

pub use aether_dispatch_core::pure::{
    next_same_key_retry_index, ExecutionAttemptIdentity, SCHEDULER_AFFINITY_EPOCH_REPORT_FIELD,
};

pub use aether_ai_serving::candidate_vocabulary::LocalExecutionCandidateMetadata;

pub fn attempt_identity_from_report_context(
    report_context: Option<&Value>,
) -> Option<ExecutionAttemptIdentity> {
    let metadata = parse_request_candidate_report_context(report_context)?;

    Some(ExecutionAttemptIdentity {
        candidate_index: metadata.candidate_index?,
        retry_index: metadata.retry_index,
    })
}

pub fn local_execution_candidate_metadata_from_report_context(
    report_context: Option<&Value>,
) -> LocalExecutionCandidateMetadata {
    LocalExecutionCandidateMetadata {
        candidate_group_id: report_context
            .and_then(Value::as_object)
            .and_then(|value| value.get("candidate_group_id"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        scheduler_affinity_epoch: report_context
            .and_then(|value| value.get(SCHEDULER_AFFINITY_EPOCH_REPORT_FIELD))
            .and_then(Value::as_u64),
        sticky_key_attempts: report_context
            .and_then(|value| value.get(STICKY_KEY_ATTEMPTS_REPORT_FIELD))
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok()),
    }
}

/// Derive the next same-key attempt for `attempt` after a candidate-scoped
/// failure, reading the attempt identity and sticky budget from its report
/// context. Returns `None` when no further same-key retry is allowed.
pub fn next_same_key_retry_attempt<A: AiExecutionAttempt>(attempt: &A) -> Option<A> {
    let owned_report_context = attempt
        .report_context_ref()
        .is_none()
        .then(|| attempt.report_context())
        .flatten();
    let report_context = attempt
        .report_context_ref()
        .or(owned_report_context.as_ref());
    let identity = attempt_identity_from_report_context(report_context)?;
    let metadata = local_execution_candidate_metadata_from_report_context(report_context);
    let retry_index = next_same_key_retry_index(identity, metadata.sticky_key_attempts)?;
    attempt.with_same_key_retry(retry_index, Uuid::new_v4().to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{next_same_key_retry_attempt, next_same_key_retry_index, ExecutionAttemptIdentity};
    use aether_ai_serving::{AiExecutionAttempt, AiSyncAttempt};

    #[test]
    fn first_candidate_defaults_to_one_same_key_retry() {
        assert_eq!(
            next_same_key_retry_index(ExecutionAttemptIdentity::new(0, 0), None),
            Some(1)
        );
        assert_eq!(
            next_same_key_retry_index(ExecutionAttemptIdentity::new(0, 1), None),
            None
        );
    }

    #[test]
    fn first_candidate_uses_policy_sticky_key_attempts_without_upper_bound() {
        assert_eq!(
            next_same_key_retry_index(ExecutionAttemptIdentity::new(0, 2), Some(3)),
            None
        );
        assert_eq!(
            next_same_key_retry_index(ExecutionAttemptIdentity::new(0, 1), Some(3)),
            Some(2)
        );
        assert_eq!(
            next_same_key_retry_index(ExecutionAttemptIdentity::new(0, 4_999), Some(10_000)),
            Some(5_000)
        );
    }

    #[test]
    fn zero_and_one_mean_single_attempt() {
        assert_eq!(
            next_same_key_retry_index(ExecutionAttemptIdentity::new(0, 0), Some(0)),
            None
        );
        assert_eq!(
            next_same_key_retry_index(ExecutionAttemptIdentity::new(0, 0), Some(1)),
            None
        );
    }

    #[test]
    fn failover_candidates_never_retry_on_the_same_key() {
        for candidate_index in 1..5 {
            assert_eq!(
                next_same_key_retry_index(ExecutionAttemptIdentity::new(candidate_index, 0), None),
                None
            );
            assert_eq!(
                next_same_key_retry_index(
                    ExecutionAttemptIdentity::new(candidate_index, 0),
                    Some(50)
                ),
                None
            );
        }
    }

    #[test]
    fn next_same_key_retry_attempt_rewrites_candidate_id_and_retry_index() {
        let attempt = AiSyncAttempt {
            plan: aether_contracts::ExecutionPlan {
                request_id: "trace-1".to_string(),
                candidate_id: Some("candidate-a".to_string()),
                provider_name: None,
                provider_id: "provider-1".to_string(),
                endpoint_id: "endpoint-1".to_string(),
                key_id: "key-1".to_string(),
                method: "POST".to_string(),
                url: "https://example.com".to_string(),
                headers: Default::default(),
                content_type: None,
                content_encoding: None,
                body: aether_contracts::RequestBody {
                    json_body: None,
                    body_bytes_b64: None,
                    body_ref: None,
                },
                stream: false,
                client_api_format: "openai:chat".to_string(),
                provider_api_format: "openai:chat".to_string(),
                model_name: None,
                proxy: None,
                transport_profile: None,
                timeouts: None,
            },
            report_kind: None,
            report_context: Some(json!({
                "candidate_id": "candidate-a",
                "candidate_index": 0,
                "retry_index": 0,
                "sticky_key_attempts": 2,
            })),
        };

        let retry = next_same_key_retry_attempt(&attempt).expect("one same-key retry remains");
        let retry_candidate_id = retry.plan.candidate_id.clone().expect("fresh candidate id");
        assert_ne!(retry_candidate_id, "candidate-a");
        assert_eq!(retry.plan.key_id, "key-1");
        let context = retry.report_context_ref().expect("context retained");
        assert_eq!(context["candidate_id"], json!(retry_candidate_id));
        assert_eq!(context["retry_index"], json!(1));
        assert_eq!(context["candidate_index"], json!(0));

        assert!(
            next_same_key_retry_attempt(&retry).is_none(),
            "budget of 2 attempts is exhausted after one retry"
        );
    }
}
