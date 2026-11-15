//! Report-context glue that still needs `AppState`.
//!
//! The shaping itself is pure and lives in
//! `aether_usage_runtime::report_context_glue`; only the `AppState`-shaped
//! wrapper stays here so the six existing call sites keep their signature.

use serde_json::Value;

use crate::AppState;

/// The funding decision is made after planning, so it must be applied by the
/// server after the planner has produced the report context.
pub(crate) async fn attach_plan_wallet_fallback_context(
    _state: &AppState,
    report_context: Option<Value>,
    wallet_fallback: bool,
) -> Result<Option<Value>, crate::GatewayError> {
    Ok(
        aether_usage_runtime::attach_plan_wallet_fallback_context(report_context, wallet_fallback)
            .await,
    )
}
