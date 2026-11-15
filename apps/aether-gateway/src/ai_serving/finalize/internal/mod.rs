use serde_json::Value;

use crate::ai_serving::GatewayControlDecision;
use crate::GatewayError;
use aether_provider_transport::client_response_headers::ResponseHeaderContext;
use aether_usage_runtime::GatewaySyncReportRequest;

#[path = "stream_rewrite.rs"]
pub(crate) mod stream;
#[path = "sync_finalize.rs"]
pub(crate) mod sync;
#[path = "sync_to_stream.rs"]
pub(crate) mod sync_to_stream;

pub(crate) use stream::LocalStreamRewriter;
pub(crate) use sync::LocalCoreSyncFinalizeOutcome;
pub(crate) use sync_to_stream::maybe_bridge_standard_sync_json_to_stream;

pub(crate) async fn maybe_build_sync_finalize_outcome(
    context: ResponseHeaderContext<'_>,
    trace_id: &str,
    decision: &GatewayControlDecision,
    payload: &GatewaySyncReportRequest,
) -> Result<Option<LocalCoreSyncFinalizeOutcome>, GatewayError> {
    sync::maybe_build_local_core_sync_finalize_response(context, trace_id, decision, payload).await
}

pub(crate) async fn maybe_compile_sync_finalize_response(
    context: ResponseHeaderContext<'_>,
    trace_id: &str,
    decision: &GatewayControlDecision,
    payload: &GatewaySyncReportRequest,
) -> Result<Option<LocalCoreSyncFinalizeOutcome>, GatewayError> {
    maybe_build_sync_finalize_outcome(context, trace_id, decision, payload).await
}

pub(crate) fn maybe_build_stream_response_rewriter(
    report_context: Option<&Value>,
) -> Option<LocalStreamRewriter<'_>> {
    stream::maybe_build_local_stream_rewriter(report_context)
}
