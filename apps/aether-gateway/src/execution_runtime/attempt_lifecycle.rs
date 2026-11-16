//! 一次 provider attempt 的记账生命周期，与 transport 无关。
//!
//! HTTP 流式与 Responses WebSocket 的记账是同一个三段结构：
//! `pending` → `started` → `terminal`，两者只在终态事实的来源上不同：HTTP 解析
//! SSE 字节流，WS 观察协议事件。
//!
//! 词汇与纯判定都在 `aether-gateway-execution::attempt_lifecycle`，包括两个正交
//! 事实、结算表、stage 守卫与 body capture。这里只留需要 [`AppState`] 与
//! `crate::orchestration` 的 [`ExecutionAttemptLifecycle`]，并逐条 re-export。
//!
//! HTTP 执行路径暂未接线，因为 `DirectPassthroughFinalizerCore` 与 failover、
//! 重试深度纠缠。

use std::sync::Arc;

use aether_contracts::unix_time::current_unix_ms;
use aether_contracts::{ExecutionPlan, ExecutionTelemetry};
use aether_data_contracts::repository::candidates::RequestCandidateStatus;
use aether_scheduler_core::{request_candidate_instant, SchedulerRequestCandidateStatusUpdate};
use aether_usage_runtime::{
    build_lifecycle_usage_seed, build_stream_terminal_usage_payload_seed,
    build_terminal_usage_context_seed,
    report_failure::{stream_analytics_context, with_analytics_failure},
    stream_report_represents_failure, submit_stream_report, GatewayStreamReportRequest,
};
use serde_json::Value;
use tracing::warn;

use crate::orchestration::{
    apply_local_stream_failure_effects, apply_local_stream_success_effects,
    release_local_pool_key_lease, LocalExecutionEffectContext, LocalStreamFailureEffect,
};
use crate::request_candidate_runtime::record_local_request_candidate_status;
use crate::AppState;

// The transport-neutral vocabulary lives in `aether-gateway-execution`. These
// re-exports keep every existing `crate::execution_runtime::attempt_lifecycle::*`
// path resolving. The names are listed one by one on purpose: a glob would let a
// visibility change slip through `cargo fix` unnoticed.
//
// `allow(unused_imports)` because some of these names are only used from
// `#[cfg(test)]` call sites today.
#[allow(unused_imports)]
pub(crate) use aether_gateway_execution::attempt_lifecycle::{
    attempt_billing_is_void, attempt_status_code, candidate_error_fields,
    classify_attempt_provider_effect, classify_attempt_settlement, AttemptBilling,
    AttemptBodyCapture, AttemptCandidateError, AttemptCandidateStatus, AttemptClientDelivery,
    AttemptLifecycleSeed, AttemptProviderEffect, AttemptProviderOutcome, AttemptSettlement,
    AttemptSettlementInputs, AttemptStageGuard, AttemptTerminalFacts, AttemptTerminalFactsInput,
    STREAM_TIMEOUT_STATUS_CODE,
};

/// 客户端取消/断开时对外记录的状态码。
pub(crate) const CLIENT_CANCELLED_STATUS_CODE: u16 = 499;

/// 一次 provider attempt 的记账生命周期：pending → started → terminal。
pub(crate) struct ExecutionAttemptLifecycle {
    plan: ExecutionPlan,
    trace_id: String,
    report_kind: String,
    report_context: Option<Value>,
    candidate_started_at_unix_ms: u64,
    stage_guard: AttemptStageGuard,
    started_recorded: bool,
}

impl ExecutionAttemptLifecycle {
    /// 写 Pending usage 行 + Pending candidate slot。
    ///
    /// 两个写入都不设上界：此时还没有任何东西可以兜底，行没写成功就等于这次
    /// attempt 不存在。
    pub(crate) async fn begin(state: &AppState, seed: AttemptLifecycleSeed) -> Self {
        let AttemptLifecycleSeed {
            plan,
            report_kind,
            report_context,
            stage_guard,
        } = seed;

        let lifecycle_seed = build_lifecycle_usage_seed(&plan, report_context.as_ref());
        // Keep every transport on the same lifecycle data path. `AppState` can
        // dedicate an isolated background database pool to usage writes; using
        // the foreground state here bypasses that path and leaves the caller
        // with a different persistence lifecycle.
        let usage_data = state.usage_lifecycle_data_state().as_ref().clone();
        state
            .usage_runtime
            .record_pending_direct(&usage_data, lifecycle_seed)
            .await;

        let candidate_started_at_unix_ms = current_unix_ms();
        record_local_request_candidate_status(
            state,
            &plan,
            report_context.as_ref(),
            SchedulerRequestCandidateStatusUpdate {
                status: RequestCandidateStatus::Pending,
                status_code: None,
                error_type: None,
                error_message: None,
                latency_ms: None,
                started_at: Some(request_candidate_instant(candidate_started_at_unix_ms)),
                finished_at: None,
            },
        )
        .await;

        Self {
            trace_id: plan.request_id.clone(),
            plan,
            report_kind,
            report_context,
            candidate_started_at_unix_ms,
            stage_guard,
            started_recorded: false,
        }
    }

    pub(crate) fn plan(&self) -> &ExecutionPlan {
        &self.plan
    }

    pub(crate) fn trace_id(&self) -> &str {
        self.trace_id.as_str()
    }

    pub(crate) fn report_context(&self) -> Option<&Value> {
        self.report_context.as_ref()
    }

    pub(crate) fn take_report_context(&mut self) -> Option<Value> {
        self.report_context.take()
    }

    pub(crate) fn set_report_context(&mut self, report_context: Option<Value>) {
        self.report_context = report_context;
    }

    pub(crate) const fn stage_guard(&self) -> AttemptStageGuard {
        self.stage_guard
    }

    /// 首个可计费事件到达：usage stream_started + candidate Streaming。幂等。
    pub(crate) async fn mark_started(
        &mut self,
        state: &AppState,
        status_code: u16,
        telemetry: &ExecutionTelemetry,
    ) {
        if self.started_recorded {
            return;
        }
        self.started_recorded = true;
        let lifecycle_seed = build_lifecycle_usage_seed(&self.plan, self.report_context.as_ref());
        state.usage_runtime.record_stream_started(
            state.usage_lifecycle_data_state().as_ref(),
            &lifecycle_seed,
            status_code,
            Some(telemetry),
        );
        let _ = self
            .stage_guard
            .await_stage(
                self.trace_id.as_str(),
                "candidate_stream_started",
                record_local_request_candidate_status(
                    state,
                    &self.plan,
                    self.report_context.as_ref(),
                    SchedulerRequestCandidateStatusUpdate {
                        status: RequestCandidateStatus::Streaming,
                        status_code: Some(status_code),
                        error_type: None,
                        error_message: None,
                        latency_ms: None,
                        started_at: Some(request_candidate_instant(
                            self.candidate_started_at_unix_ms,
                        )),
                        finished_at: None,
                    },
                ),
            )
            .await;
    }

    /// 终态四段，顺序不可重排：usage terminal、candidate terminal、provider 效果、
    /// execution report。usage 行以 Pending 建立，没有别处对账，故用 detachable 保证
    /// 不丢；candidate 终态不能被慢依赖拖住；provider 效果超时也要兜底释放 pool key
    /// lease，否则要等 lease TTL；作废账单的分支不提交 execution report。
    pub(crate) async fn settle(
        mut self,
        state: &AppState,
        input: AttemptTerminalFactsInput<'_>,
    ) -> AttemptSettlement {
        let AttemptTerminalFactsInput {
            facts,
            terminal_summary,
            telemetry,
            provider_headers,
            provider_body,
            client_body,
            provider_error_body,
            reason,
        } = input;

        let (provider_body_base64, provider_body_state) = provider_body.encode();
        let (client_body_base64, client_body_state) = client_body.encode();
        let payload = GatewayStreamReportRequest {
            trace_id: self.trace_id.clone(),
            report_kind: std::mem::take(&mut self.report_kind),
            report_context: self.report_context.take(),
            status_code: attempt_status_code(facts),
            provider_headers,
            client_headers: None,
            provider_body_base64,
            provider_body_state,
            client_body_base64,
            client_body_state,
            terminal_summary: Some(terminal_summary.clone()),
            telemetry: Some(telemetry),
        };
        let settlement = classify_attempt_settlement(AttemptSettlementInputs {
            facts,
            report_represents_failure: stream_report_represents_failure(&payload),
            observed_finish: terminal_summary.observed_finish,
            has_parser_error: terminal_summary.parser_error.is_some(),
        });

        // 1. usage terminal
        let analytics_context = if facts.provider.cancelled_by_provider() {
            with_analytics_failure(
                payload.report_context.as_ref(),
                "upstream",
                "stream_read",
                "provider_cancelled",
            )
        } else {
            stream_analytics_context(
                payload.report_context.as_ref(),
                &payload,
                facts.delivery.is_aborted() && !facts.provider.is_terminal(),
            )
        };
        let context_seed =
            build_terminal_usage_context_seed(&self.plan, analytics_context.as_ref());
        let payload_seed = build_stream_terminal_usage_payload_seed(&payload);
        let billing_void = settlement.billing.is_void();
        let usage_runtime = Arc::clone(&state.usage_runtime);
        let usage_data = Arc::clone(state.usage_lifecycle_data_state());
        let usage_producer = usage_runtime.track_producer();
        self.stage_guard
            .await_detachable_stage(self.trace_id.as_str(), "usage_terminal", async move {
                let _usage_producer = usage_producer;
                usage_runtime
                    .record_stream_terminal(
                        usage_data.as_ref(),
                        context_seed,
                        payload_seed,
                        billing_void,
                    )
                    .await;
            })
            .await;

        // 2. candidate terminal
        let (error_type, error_message) = candidate_error_fields(
            settlement.candidate_error,
            terminal_summary.parser_error.as_deref(),
            reason,
        );
        let candidate_state = state.clone();
        let candidate_plan = self.plan.clone();
        let candidate_report_context = payload.report_context.clone();
        let candidate_update = SchedulerRequestCandidateStatusUpdate {
            status: match settlement.candidate_status {
                AttemptCandidateStatus::Cancelled => RequestCandidateStatus::Cancelled,
                AttemptCandidateStatus::Failed => RequestCandidateStatus::Failed,
                AttemptCandidateStatus::Success => RequestCandidateStatus::Success,
            },
            status_code: Some(settlement.status_code),
            error_type,
            error_message,
            latency_ms: payload
                .telemetry
                .as_ref()
                .and_then(|value| value.elapsed_ms),
            started_at: Some(request_candidate_instant(self.candidate_started_at_unix_ms)),
            finished_at: Some(request_candidate_instant(current_unix_ms())),
        };
        self.stage_guard
            .await_detachable_stage(self.trace_id.as_str(), "candidate_terminal", async move {
                record_local_request_candidate_status(
                    &candidate_state,
                    &candidate_plan,
                    candidate_report_context.as_ref(),
                    candidate_update,
                )
                .await;
            })
            .await;

        // 3. provider 效果
        let effect_context = LocalExecutionEffectContext {
            plan: &self.plan,
            report_context: payload.report_context.as_ref(),
        };
        let effects_completed = self
            .stage_guard
            .await_stage(self.trace_id.as_str(), "provider_effects", async {
                match settlement.provider_effect {
                    AttemptProviderEffect::ReleasePoolKeyLease => {
                        release_local_pool_key_lease(state, effect_context).await;
                    }
                    AttemptProviderEffect::ProviderFailure => {
                        let response_text = provider_error_body
                            .or(terminal_summary.parser_error.as_deref())
                            .unwrap_or(reason);
                        let mut effect = LocalStreamFailureEffect::new(
                            settlement.status_code,
                            &payload.provider_headers,
                            Some(response_text),
                        );
                        if facts.provider.stream_timeout() {
                            effect = effect.with_stream_timeout();
                        }
                        apply_local_stream_failure_effects(state, effect_context, effect).await;
                    }
                    AttemptProviderEffect::ProviderSuccess => {
                        apply_local_stream_success_effects(state, effect_context, &payload).await;
                    }
                }
            })
            .await
            .is_some();
        if !effects_completed {
            // The provider-effects future was dropped at the caller's stage bound.  Lease
            // cleanup must not be dropped by that same bound as well: retain an owned copy of
            // the exact report context (including its lease token/fencing token) and let the
            // cleanup task finish after the caller stops waiting.  The underlying conditional
            // release is idempotent, and a context without a lease is a no-op.
            let release_state = state.clone();
            let release_plan = self.plan.clone();
            let release_report_context = payload.report_context.clone();
            self.stage_guard
                .await_detachable_stage(
                    self.trace_id.as_str(),
                    "pool_lease_release_after_effect_timeout",
                    async move {
                        release_local_pool_key_lease(
                            &release_state,
                            LocalExecutionEffectContext {
                                plan: &release_plan,
                                report_context: release_report_context.as_ref(),
                            },
                        )
                        .await;
                    },
                )
                .await;
        }

        // 4. execution report
        if settlement.submit_execution_report {
            if let Some(Err(error)) = self
                .stage_guard
                .await_stage(
                    self.trace_id.as_str(),
                    "execution_report",
                    submit_stream_report(state, payload),
                )
                .await
            {
                warn!(
                    event_name = "execution_attempt_report_submit_failed",
                    log_type = "ops",
                    trace_id = %self.trace_id,
                    error = ?error,
                    "gateway failed to submit an execution attempt terminal report"
                );
            }
        }

        settlement
    }
}
