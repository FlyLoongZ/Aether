//! Report-context shaping that needs no application state.
//!
//! Both entry points here are pure functions of the JSON report context (plus,
//! for the resolver, the host's [`ReportContextResolver`] port): the gateway
//! planner produces the context, and the server only patches or widens it
//! before a report is handled.

use std::time::Duration;

use serde_json::Value;
use tokio::time::sleep;

use crate::report_context::report_context_is_locally_actionable;
use crate::report_ports::ReportContextResolver;

const REQUEST_CANDIDATE_REPORT_CONTEXT_RETRY_ATTEMPTS: usize = 5;
const REQUEST_CANDIDATE_REPORT_CONTEXT_RETRY_DELAY_MS: u64 = 50;

const PLAN_USAGE_RESERVATION_TOKEN_FIELD: &str = "plan_usage_reservation_token";
const PLAN_USAGE_RESERVATION_DEFERRED_FIELD: &str = "plan_usage_reservation_deferred";

/// The funding decision is made after planning, so it must be applied by the
/// server after the planner has produced the report context.
///
/// Applying `wallet_fallback` drops the plan-usage reservation fields: the
/// wallet paid, so there is no reservation to release or defer.
pub async fn attach_plan_wallet_fallback_context(
    report_context: Option<Value>,
    wallet_fallback: bool,
) -> Option<Value> {
    let Some(Value::Object(mut context)) = report_context else {
        return wallet_fallback.then(|| serde_json::json!({"plan_wallet_fallback": true}));
    };
    if !wallet_fallback && !context.contains_key("plan_wallet_fallback") {
        return Some(Value::Object(context));
    }
    context.remove("plan_wallet_fallback");
    if wallet_fallback {
        context.insert("plan_wallet_fallback".to_string(), Value::Bool(true));
        context.remove(PLAN_USAGE_RESERVATION_TOKEN_FIELD);
        context.remove(PLAN_USAGE_RESERVATION_DEFERRED_FIELD);
    }
    Some(Value::Object(context))
}

/// Return a report context that can be handled locally, or `None`.
///
/// A context that is already actionable is returned as-is. Otherwise the host
/// is asked to widen a request-id-only context from the request's request
/// candidate, retrying briefly because the planner writes the candidate around
/// the same time as the report is emitted.
pub async fn resolve_locally_actionable_report_context(
    resolver: &(impl ReportContextResolver + ?Sized),
    report_context: Option<&Value>,
) -> Option<Value> {
    let context = report_context?.clone();
    if report_context_is_locally_actionable(Some(&context)) {
        return Some(context);
    }

    if let Some(resolved) =
        resolve_locally_actionable_request_candidate_report_context_with_retry(resolver, &context)
            .await
    {
        return Some(resolved);
    }

    if let Some(resolved) =
        resolve_locally_actionable_request_candidate_report_context_with_retry(resolver, &context)
            .await
    {
        return Some(resolved);
    }

    report_context_is_locally_actionable(Some(&context)).then_some(context)
}

async fn resolve_locally_actionable_request_candidate_report_context_with_retry(
    resolver: &(impl ReportContextResolver + ?Sized),
    context: &Value,
) -> Option<Value> {
    context
        .get("request_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;

    for attempt in 0..=REQUEST_CANDIDATE_REPORT_CONTEXT_RETRY_ATTEMPTS {
        if let Some(resolved) = resolver
            .resolve_locally_actionable_request_candidate_report_context(context)
            .await
        {
            return Some(resolved);
        }

        if attempt < REQUEST_CANDIDATE_REPORT_CONTEXT_RETRY_ATTEMPTS {
            sleep(Duration::from_millis(
                REQUEST_CANDIDATE_REPORT_CONTEXT_RETRY_DELAY_MS,
            ))
            .await;
        }
    }

    None
}
