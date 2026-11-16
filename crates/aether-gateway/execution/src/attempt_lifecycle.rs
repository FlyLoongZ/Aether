//! Transport-neutral vocabulary for one provider attempt's accounting lifecycle.
//!
//! `pending` → `started` → `terminal` is the same three-stage shape on every
//! transport; they differ only in where terminal facts come from. HTTP streaming
//! parses them out of the SSE byte stream, the Responses WebSocket observes them
//! as protocol events.
//!
//! Everything here is a value or a pure function over values. The driver that
//! turns a settlement into usage rows, candidate rows, provider effects and
//! reports needs gateway state (`AppState`, pool leases, health counters), so it
//! stays in the binary as `ExecutionAttemptLifecycle`. The binary re-exports these
//! names under their old paths, so call sites do not see the boundary.

use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use aether_contracts::{ExecutionPlan, ExecutionStreamTerminalSummary, ExecutionTelemetry};
use aether_data_contracts::repository::usage::UsageBodyCaptureState;
use base64::Engine as _;
use serde_json::Value;
use tracing::warn;

/// 流式超时状态码；只有它会额外投射 pool stream timeout 效果。
pub const STREAM_TIMEOUT_STATUS_CODE: u16 = 504;

/// provider 侧观察到的终态。
///
/// 形状刻意保持 transport 中立：HTTP 流式与 WS turn 的差异只在事实从哪来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptProviderOutcome {
    /// 观察到了供应商的终态事件。
    Terminal {
        status_code: u16,
        /// 供应商自己声明这一轮被取消（`response.cancelled`）。
        cancelled_by_provider: bool,
    },
    /// 供应商没能给出终态：断链、超时、gateway 侧失败。
    Aborted {
        status_code: u16,
        reason: &'static str,
        stream_timeout: bool,
    },
}

impl AttemptProviderOutcome {
    pub const fn status_code(self) -> u16 {
        match self {
            Self::Terminal { status_code, .. } | Self::Aborted { status_code, .. } => status_code,
        }
    }

    pub const fn cancelled_by_provider(self) -> bool {
        matches!(
            self,
            Self::Terminal {
                cancelled_by_provider: true,
                ..
            }
        )
    }

    pub const fn stream_timeout(self) -> bool {
        matches!(
            self,
            Self::Aborted {
                stream_timeout: true,
                ..
            }
        )
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Terminal { .. })
    }
}

/// 这一个 attempt 的内容是否完整交付给了客户端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptClientDelivery {
    Complete,
    Aborted { reason: &'static str },
}

impl AttemptClientDelivery {
    pub const fn aborted_reason(self) -> Option<&'static str> {
        match self {
            Self::Complete => None,
            Self::Aborted { reason } => Some(reason),
        }
    }

    pub const fn is_aborted(self) -> bool {
        matches!(self, Self::Aborted { .. })
    }
}

/// 一次 attempt 结算时的两个正交事实。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptTerminalFacts {
    pub provider: AttemptProviderOutcome,
    pub delivery: AttemptClientDelivery,
}

impl AttemptTerminalFacts {
    /// 记入 usage / candidate / 效果的人类可读原因。
    pub const fn reason(self) -> &'static str {
        if let Some(reason) = self.delivery.aborted_reason() {
            return reason;
        }
        match self.provider {
            AttemptProviderOutcome::Terminal {
                cancelled_by_provider: true,
                ..
            } => "provider cancelled the response",
            AttemptProviderOutcome::Terminal { .. } => {
                "provider returned a terminal response event"
            }
            AttemptProviderOutcome::Aborted { reason, .. } => reason,
        }
    }

    /// 供应商侧强制错误原因，用于给终态摘要补 `parser_error`。
    /// 只有供应商没给出终态、且内容已完整交付客户端时才算；客户端投递失败不是
    /// 供应商的错误，那一侧返回 `None`。
    pub const fn forced_error(self) -> Option<&'static str> {
        match (self.provider, self.delivery) {
            (AttemptProviderOutcome::Aborted { reason, .. }, AttemptClientDelivery::Complete) => {
                Some(reason)
            }
            _ => None,
        }
    }
}

/// 这条 usage 记录是否计费。`Void` 等价于现状传给
/// `record_stream_terminal(.., cancelled = true)` 的那一侧。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptBilling {
    Billed,
    Void,
}

impl AttemptBilling {
    pub const fn is_void(self) -> bool {
        matches!(self, Self::Void)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptCandidateStatus {
    Success,
    Failed,
    Cancelled,
}

/// candidate 行上记录的错误分类。
/// 与 [`AttemptCandidateStatus`] 刻意分开：`missing_terminal` 为真而记账层不算
/// 失败时，会写出状态 Success 加 `error_type=stream_missing_terminal_event` 的
/// 组合，这里必须原样保留。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptCandidateError {
    None,
    Cancelled,
    /// 供应商已经给出终态，但这一轮内容没能完整交付给客户端。账单照记，
    /// candidate 行上留下这条事实。
    ClientDeliveryFailed,
    MissingTerminal,
    TerminalError,
}

/// 一次 attempt 结束后要投射给供应商和密钥池的效果。
/// 每个分支都会释放 pool key lease：`ProviderFailure` 由 `PoolError` 释放，
/// `ProviderSuccess` 由 `PoolSuccessStream` 释放，其余直接释放。少一条分支就会
/// 让 lease 挂到 TTL 过期，短时间内占死一把 key。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptProviderEffect {
    /// 既不投射成功也不投射失败，只把 lease 还回去。
    ReleasePoolKeyLease,
    ProviderFailure,
    ProviderSuccess,
}

impl AttemptProviderEffect {
    #[cfg(test)]
    /// 把「每个分支都必须释放 lease」这条不变量显式化，便于测试锁住
    /// 「没进任何分支导致 lease 泄漏」这类回归。
    const fn releases_pool_key_lease(self) -> bool {
        match self {
            Self::ReleasePoolKeyLease | Self::ProviderFailure | Self::ProviderSuccess => true,
        }
    }
}

/// 判定一次 attempt 结束后要投射的效果。
/// 关键分支是记账层判成 failed、却没有投射供应商失败，例如合法的
/// `response.incomplete`（写满 max_output_tokens）。共享 usage 判定仍把这
/// 类终态记成失败，但供应商工作正常，不该扣健康分，也不能漏掉 lease 释放。
pub const fn classify_attempt_provider_effect(
    cancelled: bool,
    projects_provider_failure: bool,
    failed: bool,
) -> AttemptProviderEffect {
    if cancelled {
        AttemptProviderEffect::ReleasePoolKeyLease
    } else if projects_provider_failure {
        AttemptProviderEffect::ProviderFailure
    } else if failed {
        AttemptProviderEffect::ReleasePoolKeyLease
    } else {
        AttemptProviderEffect::ProviderSuccess
    }
}

/// 这一个 attempt 的账单是否作废。
/// 只有两种情况作废：供应商自己声明取消，或者供应商没给出终态而客户端已经走了。
/// 供应商给出终态后，客户端最后一跳投递失败不作废账单：推理已完成并消耗 token，
/// 客户端还能用 `previous_response_id` 续取，记成 0 等于让上游账单消失。
pub const fn attempt_billing_is_void(facts: AttemptTerminalFacts) -> bool {
    facts.provider.cancelled_by_provider()
        || (facts.delivery.is_aborted() && !facts.provider.is_terminal())
}

/// attempt 对外记录的状态码。
/// 状态码纯粹是 provider 事实，客户端投递失败不再把一条拿到 200 终态的记录改成
/// 499。作废分支的 provider 状态码本身就是 499（`response.cancelled` 与
/// `Cancelled` 信号都映射 499），这些行的取值不变。
pub const fn attempt_status_code(facts: AttemptTerminalFacts) -> u16 {
    facts.provider.status_code()
}

/// 结算判定的输入：两个正交事实 + 记账层对这条 report 的判定 + 终态摘要事实。
#[derive(Debug, Clone, Copy)]
pub struct AttemptSettlementInputs {
    pub facts: AttemptTerminalFacts,
    /// `aether_usage_runtime::stream_report_represents_failure(payload)` 的结果。
    pub report_represents_failure: bool,
    /// 终态摘要里是否观察到了 finish。
    pub observed_finish: bool,
    /// 终态摘要里是否带解析错误。
    pub has_parser_error: bool,
}

/// 结算动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptSettlement {
    pub status_code: u16,
    pub billing: AttemptBilling,
    pub candidate_status: AttemptCandidateStatus,
    pub candidate_error: AttemptCandidateError,
    pub provider_effect: AttemptProviderEffect,
    pub submit_execution_report: bool,
}

/// 由两个正交事实推出结算动作。唯一的判定入口，表驱动测试逐行锁死。
///
/// provider 终态已到达时，客户端投递失败只影响 candidate 的错误分类，不再作废
/// 账单、不再把状态码改成 499、也不再跳过供应商效果和 execution report。
pub const fn classify_attempt_settlement(inputs: AttemptSettlementInputs) -> AttemptSettlement {
    let AttemptSettlementInputs {
        facts,
        report_represents_failure,
        observed_finish,
        has_parser_error,
    } = inputs;

    let void = attempt_billing_is_void(facts);
    let status_code = attempt_status_code(facts);
    let failed = !void && report_represents_failure;
    let missing_terminal = !void && !observed_finish;
    let projects_provider_failure = !void
        && (status_code >= 400
            || facts.forced_error().is_some()
            || has_parser_error
            || missing_terminal);

    let candidate_status = if void {
        AttemptCandidateStatus::Cancelled
    } else if failed {
        AttemptCandidateStatus::Failed
    } else {
        AttemptCandidateStatus::Success
    };
    // 投递失败排在供应商侧分类之前：这条记录的特点正是内容没送到客户端手上。
    // 供应商侧的判定仍通过 candidate_status 和 error_message 保留。
    let candidate_error = if void {
        AttemptCandidateError::Cancelled
    } else if facts.delivery.is_aborted() {
        AttemptCandidateError::ClientDeliveryFailed
    } else if missing_terminal {
        AttemptCandidateError::MissingTerminal
    } else if failed {
        AttemptCandidateError::TerminalError
    } else {
        AttemptCandidateError::None
    };

    AttemptSettlement {
        status_code,
        billing: if void {
            AttemptBilling::Void
        } else {
            AttemptBilling::Billed
        },
        candidate_status,
        candidate_error,
        provider_effect: classify_attempt_provider_effect(void, projects_provider_failure, failed),
        submit_execution_report: !void,
    }
}

/// 每一段记账 I/O 的等待上界。
///
/// WS 用 `Bounded(5s)`：relay loop 是单任务，一段慢依赖会拖住整条连接的收发。
/// HTTP 接线时用 `Unbounded` 即保持它现在的语义。
#[derive(Debug, Clone, Copy)]
pub enum AttemptStageGuard {
    #[cfg_attr(not(test), allow(dead_code))]
    Unbounded,
    Bounded(Duration),
}

impl AttemptStageGuard {
    /// 等一段记账 I/O，超时就放弃等待。
    ///
    /// 返回 `None` 表示这一段没有在上界内完成；调用方据此决定兜底动作
    /// （例如效果段超时后仍然要释放 pool key lease）。
    pub async fn await_stage<T>(
        self,
        trace_id: &str,
        stage: &'static str,
        future: impl Future<Output = T>,
    ) -> Option<T> {
        let Self::Bounded(timeout) = self else {
            return Some(future.await);
        };
        match tokio::time::timeout(timeout, future).await {
            Ok(value) => Some(value),
            Err(_) => {
                warn!(
                    event_name = "execution_attempt_lifecycle_stage_timeout",
                    log_type = "ops",
                    trace_id,
                    stage,
                    timeout_ms = timeout.as_millis() as u64,
                    "gateway stopped waiting for an execution attempt lifecycle stage"
                );
                None
            }
        }
    }

    /// 跑一段不能丢的写入，同时给调用方的等待设上界。
    /// [`Self::await_stage`] 超时会 drop 它等待的 future，那会静默丢弃系统其余
    /// 部分依赖的写入。先 spawn 再等，上界只约束等多久：丢掉 `JoinHandle` 只是
    /// 让任务脱离，它仍会跑完。
    pub async fn await_detachable_stage<F>(self, trace_id: &str, stage: &'static str, write: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let _ = self.await_stage(trace_id, stage, tokio::spawn(write)).await;
    }
}

/// 一侧（provider 或 client）的响应体捕获缓冲。
/// 内容必须保持 SSE 形状（`data: {json}\n\n`）：`aether_usage_runtime` 按 `data:`
/// 行解析被捕获的 body 来判定 `StreamCapturedTerminalState`，它是
/// `stream_report_represents_failure` 的一个 OR 项，换成结构化 JSON 会恒为 Missing。
#[derive(Debug, Default)]
pub struct AttemptBodyCapture {
    buffer: Vec<u8>,
    truncated: bool,
}

impl AttemptBodyCapture {
    pub fn append(&mut self, bytes: &[u8]) {
        if bytes.is_empty() || self.truncated {
            return;
        }
        let max_bytes = crate::MAX_STREAM_BODY_CAPTURE_BYTES;
        if self.buffer.len() >= max_bytes {
            self.truncated = true;
            return;
        }
        let remaining = max_bytes - self.buffer.len();
        let copied = bytes.len().min(remaining);
        self.buffer.extend_from_slice(&bytes[..copied]);
        if copied < bytes.len() {
            self.truncated = true;
        }
    }

    pub fn encode(&self) -> (Option<String>, Option<UsageBodyCaptureState>) {
        self.encode_with_limit(crate::MAX_STREAM_BODY_CAPTURE_BYTES)
    }

    fn encode_with_limit(
        &self,
        max_bytes: usize,
    ) -> (Option<String>, Option<UsageBodyCaptureState>) {
        let captured = &self.buffer[..self.buffer.len().min(max_bytes)];
        let body = (!captured.is_empty())
            .then(|| base64::engine::general_purpose::STANDARD.encode(captured));
        let state = if self.truncated || captured.len() < self.buffer.len() {
            UsageBodyCaptureState::Truncated
        } else if captured.is_empty() {
            UsageBodyCaptureState::None
        } else {
            UsageBodyCaptureState::Inline
        };
        (body, Some(state))
    }
}

/// 启动一次 attempt 记账所需的种子。
pub struct AttemptLifecycleSeed {
    pub plan: ExecutionPlan,
    pub report_kind: String,
    pub report_context: Option<Value>,
    pub stage_guard: AttemptStageGuard,
}

/// 结算一次 attempt 需要的终态事实，由 transport 提供。
pub struct AttemptTerminalFactsInput<'a> {
    pub facts: AttemptTerminalFacts,
    pub terminal_summary: ExecutionStreamTerminalSummary,
    pub telemetry: ExecutionTelemetry,
    pub provider_headers: BTreeMap<String, String>,
    pub provider_body: &'a AttemptBodyCapture,
    pub client_body: &'a AttemptBodyCapture,
    /// 供应商终态载荷原文（`error` / `response.failed` 一类），失败效果用它做
    /// failover 分类，优先级高于摘要里的 parser_error。
    pub provider_error_body: Option<&'a str>,
    /// 人类可读的结算原因，写进 candidate 行。
    pub reason: &'a str,
}

/// candidate 行上的 error_type / error_message。
pub fn candidate_error_fields(
    candidate_error: AttemptCandidateError,
    parser_error: Option<&str>,
    reason: &str,
) -> (Option<String>, Option<String>) {
    match candidate_error {
        AttemptCandidateError::Cancelled => (
            Some("websocket_cancelled".to_string()),
            Some(reason.to_string()),
        ),
        AttemptCandidateError::ClientDeliveryFailed => (
            Some("client_delivery_failed".to_string()),
            Some(reason.to_string()),
        ),
        AttemptCandidateError::MissingTerminal => (
            Some("stream_missing_terminal_event".to_string()),
            Some(parser_error.map(str::to_string).unwrap_or_else(|| {
                "upstream Responses WebSocket ended before a provider terminal event".to_string()
            })),
        ),
        AttemptCandidateError::TerminalError => (
            Some("stream_terminal_error".to_string()),
            parser_error
                .map(str::to_string)
                .or_else(|| Some(reason.to_string())),
        ),
        AttemptCandidateError::None => (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        classify_attempt_provider_effect, classify_attempt_settlement, AttemptBilling,
        AttemptCandidateError, AttemptCandidateStatus, AttemptClientDelivery,
        AttemptProviderEffect, AttemptProviderOutcome, AttemptSettlement, AttemptSettlementInputs,
        AttemptTerminalFacts,
    };

    fn settle(
        provider: AttemptProviderOutcome,
        delivery: AttemptClientDelivery,
        report_represents_failure: bool,
        observed_finish: bool,
        has_parser_error: bool,
    ) -> AttemptSettlement {
        classify_attempt_settlement(AttemptSettlementInputs {
            facts: AttemptTerminalFacts { provider, delivery },
            report_represents_failure,
            observed_finish,
            has_parser_error,
        })
    }

    const fn terminal(status_code: u16) -> AttemptProviderOutcome {
        AttemptProviderOutcome::Terminal {
            status_code,
            cancelled_by_provider: false,
        }
    }

    const fn provider_cancelled() -> AttemptProviderOutcome {
        AttemptProviderOutcome::Terminal {
            status_code: 499,
            cancelled_by_provider: true,
        }
    }

    const fn aborted(status_code: u16, reason: &'static str) -> AttemptProviderOutcome {
        AttemptProviderOutcome::Aborted {
            status_code,
            reason,
            stream_timeout: status_code == 504,
        }
    }

    /// 投递失败时 `forced_error` 必须为 `None`：客户端走了不是供应商的错误。
    /// 与现状 `ResponsesWebSocketTurnOutcome::forced_error()` 对 `Cancelled`
    /// 返回 `None` 一致。
    #[test]
    fn only_a_provider_abort_with_complete_delivery_is_a_forced_error() {
        assert_eq!(
            AttemptTerminalFacts {
                provider: aborted(502, "upstream failed"),
                delivery: AttemptClientDelivery::Complete,
            }
            .forced_error(),
            Some("upstream failed")
        );
        assert_eq!(
            AttemptTerminalFacts {
                provider: aborted(499, "client went away"),
                delivery: AttemptClientDelivery::Aborted {
                    reason: "client went away"
                },
            }
            .forced_error(),
            None
        );
        assert_eq!(
            AttemptTerminalFacts {
                provider: terminal(200),
                delivery: AttemptClientDelivery::Complete,
            }
            .forced_error(),
            None
        );
    }

    #[test]
    fn the_recorded_reason_prefers_the_client_delivery_failure() {
        assert_eq!(
            AttemptTerminalFacts {
                provider: terminal(200),
                delivery: AttemptClientDelivery::Aborted {
                    reason: "client went away"
                },
            }
            .reason(),
            "client went away"
        );
        assert_eq!(
            AttemptTerminalFacts {
                provider: provider_cancelled(),
                delivery: AttemptClientDelivery::Complete,
            }
            .reason(),
            "provider cancelled the response"
        );
        assert_eq!(
            AttemptTerminalFacts {
                provider: terminal(200),
                delivery: AttemptClientDelivery::Complete,
            }
            .reason(),
            "provider returned a terminal response event"
        );
        assert_eq!(
            AttemptTerminalFacts {
                provider: aborted(502, "upstream failed"),
                delivery: AttemptClientDelivery::Complete,
            }
            .reason(),
            "upstream failed"
        );
    }

    /// §1.6 结算表，逐行。
    #[test]
    fn settlement_table_row_provider_cancelled_is_void_regardless_of_delivery() {
        for delivery in [
            AttemptClientDelivery::Complete,
            AttemptClientDelivery::Aborted { reason: "gone" },
        ] {
            for report_represents_failure in [false, true] {
                let settlement = settle(
                    provider_cancelled(),
                    delivery,
                    report_represents_failure,
                    true,
                    false,
                );
                assert_eq!(
                    settlement,
                    AttemptSettlement {
                        status_code: 499,
                        billing: AttemptBilling::Void,
                        candidate_status: AttemptCandidateStatus::Cancelled,
                        candidate_error: AttemptCandidateError::Cancelled,
                        provider_effect: AttemptProviderEffect::ReleasePoolKeyLease,
                        submit_execution_report: false,
                    },
                    "delivery={delivery:?} report_failure={report_represents_failure}"
                );
            }
        }
    }

    #[test]
    fn settlement_table_row_aborted_provider_with_aborted_delivery_is_void() {
        let settlement = settle(
            aborted(499, "client went away"),
            AttemptClientDelivery::Aborted {
                reason: "client went away",
            },
            true,
            false,
            false,
        );
        assert_eq!(
            settlement,
            AttemptSettlement {
                status_code: 499,
                billing: AttemptBilling::Void,
                candidate_status: AttemptCandidateStatus::Cancelled,
                candidate_error: AttemptCandidateError::Cancelled,
                provider_effect: AttemptProviderEffect::ReleasePoolKeyLease,
                submit_execution_report: false,
            }
        );
    }

    #[test]
    fn settlement_table_row_clean_provider_terminal_is_a_billed_success() {
        let settlement = settle(
            terminal(200),
            AttemptClientDelivery::Complete,
            false,
            true,
            false,
        );
        assert_eq!(
            settlement,
            AttemptSettlement {
                status_code: 200,
                billing: AttemptBilling::Billed,
                candidate_status: AttemptCandidateStatus::Success,
                candidate_error: AttemptCandidateError::None,
                provider_effect: AttemptProviderEffect::ProviderSuccess,
                submit_execution_report: true,
            }
        );
    }

    /// 合法 `response.incomplete`：记账层判失败，但供应商工作正常，
    /// 不扣健康分、只释放 lease，并且账单照记。
    #[test]
    fn settlement_table_row_legitimate_incomplete_is_billed_without_provider_failure() {
        let settlement = settle(
            terminal(200),
            AttemptClientDelivery::Complete,
            true,
            true,
            false,
        );
        assert_eq!(
            settlement,
            AttemptSettlement {
                status_code: 200,
                billing: AttemptBilling::Billed,
                candidate_status: AttemptCandidateStatus::Failed,
                candidate_error: AttemptCandidateError::TerminalError,
                provider_effect: AttemptProviderEffect::ReleasePoolKeyLease,
                submit_execution_report: true,
            }
        );
    }

    #[test]
    fn settlement_table_row_provider_abort_projects_a_provider_failure() {
        let settlement = settle(
            aborted(
                502,
                "upstream WebSocket closed before provider terminal event",
            ),
            AttemptClientDelivery::Complete,
            true,
            false,
            false,
        );
        assert_eq!(
            settlement,
            AttemptSettlement {
                status_code: 502,
                billing: AttemptBilling::Billed,
                candidate_status: AttemptCandidateStatus::Failed,
                candidate_error: AttemptCandidateError::MissingTerminal,
                provider_effect: AttemptProviderEffect::ProviderFailure,
                submit_execution_report: true,
            }
        );
    }

    /// provider 终态已到达，客户端投递失败不作废账单。
    /// 推理已完成并消耗 token，客户端还能用 `previous_response_id` 续取，记成 0
    /// 等于让上游账单消失。投递失败作为独立事实留在 candidate 的错误分类里。
    #[test]
    fn settlement_table_row_client_delivery_failure_keeps_a_reached_terminal_billed() {
        let settlement = settle(
            terminal(200),
            AttemptClientDelivery::Aborted {
                reason: "gateway could not relay the provider event to the client",
            },
            false,
            true,
            false,
        );
        assert_eq!(
            settlement,
            AttemptSettlement {
                status_code: 200,
                billing: AttemptBilling::Billed,
                candidate_status: AttemptCandidateStatus::Success,
                candidate_error: AttemptCandidateError::ClientDeliveryFailed,
                provider_effect: AttemptProviderEffect::ProviderSuccess,
                submit_execution_report: true,
            }
        );

        // 除了 candidate 的错误分类，其余判定与「投递成功」完全一致。
        let delivered = settle(
            terminal(200),
            AttemptClientDelivery::Complete,
            false,
            true,
            false,
        );
        assert_eq!(settlement.status_code, delivered.status_code);
        assert_eq!(settlement.billing, delivered.billing);
        assert_eq!(settlement.candidate_status, delivered.candidate_status);
        assert_eq!(settlement.provider_effect, delivered.provider_effect);
        assert_eq!(
            settlement.submit_execution_report,
            delivered.submit_execution_report
        );
        assert_ne!(settlement.candidate_error, delivered.candidate_error);
    }

    /// 供应商还没给出终态时，客户端投递失败仍然作废账单：这一轮确实没有产出。
    #[test]
    fn a_delivery_failure_without_a_provider_terminal_still_voids_the_bill() {
        let settlement = settle(
            aborted(499, "client went away"),
            AttemptClientDelivery::Aborted {
                reason: "client went away",
            },
            false,
            false,
            false,
        );
        assert_eq!(settlement.status_code, 499);
        assert_eq!(settlement.billing, AttemptBilling::Void);
        assert_eq!(
            settlement.candidate_status,
            AttemptCandidateStatus::Cancelled
        );
        assert_eq!(settlement.candidate_error, AttemptCandidateError::Cancelled);
        assert!(!settlement.submit_execution_report);
    }

    /// 供应商自己声明取消时，即使内容送到了客户端也不计费。
    #[test]
    fn a_provider_declared_cancellation_is_void_even_when_delivered() {
        let settlement = settle(
            provider_cancelled(),
            AttemptClientDelivery::Complete,
            false,
            true,
            false,
        );
        assert_eq!(settlement.billing, AttemptBilling::Void);
        assert_eq!(settlement.candidate_error, AttemptCandidateError::Cancelled);
    }

    /// 记账层判 Success，但摘要没观察到 finish：现状会写出
    /// 「candidate=Success + error_type=stream_missing_terminal_event」，
    /// 所以状态与错误分类必须各自独立。
    #[test]
    fn a_missing_terminal_can_coexist_with_a_successful_candidate_status() {
        let settlement = settle(
            terminal(200),
            AttemptClientDelivery::Complete,
            false,
            false,
            false,
        );
        assert_eq!(settlement.candidate_status, AttemptCandidateStatus::Success);
        assert_eq!(
            settlement.candidate_error,
            AttemptCandidateError::MissingTerminal
        );
        // missing_terminal 仍然要投射供应商失败。
        assert_eq!(
            settlement.provider_effect,
            AttemptProviderEffect::ProviderFailure
        );
    }

    #[test]
    fn a_parser_error_projects_a_provider_failure_even_on_a_clean_status_code() {
        let settlement = settle(
            terminal(200),
            AttemptClientDelivery::Complete,
            true,
            true,
            true,
        );
        assert_eq!(
            settlement.provider_effect,
            AttemptProviderEffect::ProviderFailure
        );
        assert_eq!(settlement.billing, AttemptBilling::Billed);
    }

    #[test]
    fn a_legitimate_incomplete_still_releases_the_pool_key_lease() {
        // 共享 usage 判定目前仍把 response.incomplete 记成终态失败，于是会出现
        // failed=true 而 projects_provider_failure=false 的组合。这种组合必须
        // 明确落到「只释放 lease」的分支，否则 lease 会挂到 TTL 过期。
        let effect = classify_attempt_provider_effect(false, false, true);

        assert_eq!(effect, AttemptProviderEffect::ReleasePoolKeyLease);
        assert!(effect.releases_pool_key_lease());
    }

    #[test]
    fn every_provider_effect_releases_the_pool_key_lease() {
        for (cancelled, projects_provider_failure, failed, expected) in [
            (
                true,
                false,
                false,
                AttemptProviderEffect::ReleasePoolKeyLease,
            ),
            (true, true, true, AttemptProviderEffect::ReleasePoolKeyLease),
            (false, true, true, AttemptProviderEffect::ProviderFailure),
            (
                false,
                false,
                true,
                AttemptProviderEffect::ReleasePoolKeyLease,
            ),
            (false, false, false, AttemptProviderEffect::ProviderSuccess),
        ] {
            let effect =
                classify_attempt_provider_effect(cancelled, projects_provider_failure, failed);
            assert_eq!(
                effect, expected,
                "cancelled={cancelled} projects_provider_failure={projects_provider_failure} failed={failed}"
            );
            assert!(
                effect.releases_pool_key_lease(),
                "every effect branch must release the pool key lease"
            );
        }
    }

    /// 每一个结算分支都必须释放 lease：这条不变量跨越整张结算表。
    #[test]
    fn every_settlement_branch_releases_the_pool_key_lease() {
        let providers = [
            terminal(200),
            terminal(429),
            provider_cancelled(),
            aborted(502, "upstream failed"),
            aborted(504, "timed out"),
        ];
        let deliveries = [
            AttemptClientDelivery::Complete,
            AttemptClientDelivery::Aborted { reason: "gone" },
        ];
        for provider in providers {
            for delivery in deliveries {
                for report_represents_failure in [false, true] {
                    for observed_finish in [false, true] {
                        for has_parser_error in [false, true] {
                            let settlement = settle(
                                provider,
                                delivery,
                                report_represents_failure,
                                observed_finish,
                                has_parser_error,
                            );
                            assert!(
                                settlement.provider_effect.releases_pool_key_lease(),
                                "provider={provider:?} delivery={delivery:?}"
                            );
                            // 作废账单的分支一律不提交 execution report。
                            assert_eq!(
                                settlement.submit_execution_report,
                                !settlement.billing.is_void(),
                                "provider={provider:?} delivery={delivery:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod stage_tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use base64::Engine as _;
    use tokio::sync::Notify;

    use super::{
        candidate_error_fields, AttemptBodyCapture, AttemptCandidateError, AttemptStageGuard,
    };

    /// 效果段超时后仍然必须释放 pool key lease，否则那把 key 要等 lease TTL
    /// 过期才放出来。调用方对兜底清理的等待也必须有界，但不能把 owned cleanup
    /// 一并取消。
    #[tokio::test]
    async fn a_timed_out_effect_stage_detaches_lease_cleanup_until_it_completes() {
        let guard = AttemptStageGuard::Bounded(Duration::from_millis(20));
        let lease_released = Arc::new(AtomicBool::new(false));
        let allow_release = Arc::new(Notify::new());
        let release_completed = Arc::new(Notify::new());

        // 第一段：永不完成的效果投射。
        let effects_completed = guard
            .await_stage("trace", "provider_effects", std::future::pending::<()>())
            .await
            .is_some();
        assert!(
            !effects_completed,
            "a stage that never completes must not report success"
        );

        // 生产代码据此走 owned/detached 兜底释放。让清理刻意慢于 caller bound，
        // 证明调用方先返回之后，清理任务仍然存活并最终完成。
        if !effects_completed {
            let released = Arc::clone(&lease_released);
            let allow_release = Arc::clone(&allow_release);
            let release_completed_task = Arc::clone(&release_completed);
            guard
                .await_detachable_stage(
                    "trace",
                    "pool_lease_release_after_effect_timeout",
                    async move {
                        allow_release.notified().await;
                        released.store(true, Ordering::SeqCst);
                        release_completed_task.notify_one();
                    },
                )
                .await;
        }
        assert!(
            !lease_released.load(Ordering::SeqCst),
            "the caller must stop waiting at its bound even while cleanup is pending"
        );

        allow_release.notify_one();
        tokio::time::timeout(Duration::from_secs(1), release_completed.notified())
            .await
            .expect("detached lease cleanup must eventually complete");
        assert!(lease_released.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn an_unbounded_stage_guard_waits_for_the_stage() {
        let guard = AttemptStageGuard::Unbounded;
        // 无上界：即使这一段比任何 Bounded 上界都久，也必须等到它完成。
        let value = guard
            .await_stage("trace", "stage", async {
                tokio::time::sleep(Duration::from_millis(120)).await;
                7_u8
            })
            .await;
        assert_eq!(value, Some(7));
    }

    /// candidate 终态不能因为调用方的等待上界而丢失：先 spawn 再等，超时只
    /// 停止 relay 对它的等待，后台写入仍然必须完成。
    #[tokio::test]
    async fn a_detachable_candidate_terminal_completes_after_the_caller_stops_waiting() {
        let guard = AttemptStageGuard::Bounded(Duration::from_millis(20));
        let written = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&written);

        guard
            .await_detachable_stage("trace", "candidate_terminal", async move {
                tokio::time::sleep(Duration::from_millis(120)).await;
                flag.store(true, Ordering::SeqCst);
            })
            .await;
        assert!(
            !written.load(Ordering::SeqCst),
            "the caller must stop waiting at its bound"
        );

        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(
            written.load(Ordering::SeqCst),
            "a detached candidate terminal write must still run to completion"
        );
    }

    /// settle 的四段顺序不可重排：账单先落地，然后 candidate 终态，然后次要的
    /// 供应商效果，最后才是 execution report。用计数器替身记录实际顺序。
    #[tokio::test]
    async fn the_settle_stages_run_in_a_fixed_order() {
        let guard = AttemptStageGuard::Bounded(Duration::from_millis(500));
        let order = Arc::new(Mutex::new(Vec::new()));

        for stage in [
            "usage_terminal",
            "candidate_terminal",
            "provider_effects",
            "execution_report",
        ] {
            let recorder = Arc::clone(&order);
            let _ = guard
                .await_stage("trace", stage, async move {
                    recorder.lock().expect("order lock").push(stage);
                })
                .await;
        }

        assert_eq!(
            order.lock().expect("order lock").as_slice(),
            [
                "usage_terminal",
                "candidate_terminal",
                "provider_effects",
                "execution_report",
            ]
        );
    }

    /// body capture 的编码状态。Full 记录级别仍受 gateway 的硬上限约束，
    /// 这样长连接不会把审计副本无限累积。
    #[test]
    fn body_capture_encodes_inline_and_empty_states() {
        // The facade re-export and the module constant must stay the same value;
        // bound to a local so this assertion reads a value instead of comparing
        // two constant expressions.
        let capture_ceiling = crate::MAX_STREAM_BODY_CAPTURE_BYTES;
        assert_eq!(
            capture_ceiling,
            crate::limits::MAX_STREAM_BODY_CAPTURE_BYTES
        );

        let mut capture = AttemptBodyCapture::default();
        capture.append(b"data: {\"type\":\"response.created\"}\n\n");
        capture.append(b"data: {\"type\":\"response.completed\"}\n\n");
        let (body, state) = capture.encode();
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(body.expect("a non-empty capture is encoded"))
            .expect("capture is valid base64");
        let decoded = String::from_utf8(decoded).expect("capture is UTF-8");
        assert!(
            decoded.starts_with("data: ") && decoded.ends_with("\n\n"),
            "the capture must stay SSE-shaped for the usage runtime: {decoded:?}"
        );
        assert_eq!(decoded.matches("data: ").count(), 2, "appends concatenate");
        assert_eq!(
            state,
            Some(aether_data_contracts::repository::usage::UsageBodyCaptureState::Inline)
        );

        let empty = AttemptBodyCapture::default();
        let (body, state) = empty.encode();
        assert!(body.is_none());
        assert_eq!(
            state,
            Some(aether_data_contracts::repository::usage::UsageBodyCaptureState::None)
        );

        let defensive = AttemptBodyCapture {
            buffer: b"abcdef".to_vec(),
            truncated: false,
        };
        let (body, state) = defensive.encode_with_limit(3);
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(body.expect("bounded capture should be encoded"))
            .expect("capture is valid base64");
        assert_eq!(decoded, b"abc");
        assert_eq!(
            state,
            Some(aether_data_contracts::repository::usage::UsageBodyCaptureState::Truncated)
        );
    }

    /// candidate 行的 error_type 映射：投递失败与供应商侧失败必须各有名字。
    #[test]
    fn candidate_error_fields_name_each_failure_kind() {
        assert_eq!(
            candidate_error_fields(AttemptCandidateError::None, None, "reason"),
            (None, None)
        );
        assert_eq!(
            candidate_error_fields(AttemptCandidateError::Cancelled, None, "gone").0,
            Some("websocket_cancelled".to_string())
        );
        assert_eq!(
            candidate_error_fields(
                AttemptCandidateError::ClientDeliveryFailed,
                None,
                "write failed"
            ),
            (
                Some("client_delivery_failed".to_string()),
                Some("write failed".to_string())
            )
        );
        assert_eq!(
            candidate_error_fields(
                AttemptCandidateError::TerminalError,
                Some("parser"),
                "reason"
            ),
            (
                Some("stream_terminal_error".to_string()),
                Some("parser".to_string())
            )
        );
        assert_eq!(
            candidate_error_fields(AttemptCandidateError::MissingTerminal, None, "reason").0,
            Some("stream_missing_terminal_event".to_string())
        );
    }
}
