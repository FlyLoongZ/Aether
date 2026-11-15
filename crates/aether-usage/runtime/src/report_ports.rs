//! Ports the host application implements so the usage runtime can drive the
//! execution-report flow without naming the application state type.
//!
//! The flow in [`crate::report_flow`] needs exactly four things from its host:
//! somewhere to record the request-candidate outcome, a way to widen a
//! request-id-only report context, somewhere to apply the local report effect,
//! and a task spawner for the async sync-report path. Each of those is a narrow
//! port here; the flow names the ones it needs at each call site.
//!
//! Fallible methods return [`ContractError`]: the host converts its own error
//! type at the boundary in one direction only.

use std::future::Future;
use std::pin::Pin;

use aether_contracts::ContractError;
use aether_scheduler_core::SchedulerRequestCandidateStatusUpdate;
use async_trait::async_trait;
use serde_json::Value;

use crate::report::{GatewayStreamReportRequest, GatewaySyncReportRequest};

/// Task name used when the runtime spawns an async sync-report submission.
pub const TASK_KEY_USAGE_SYNC_REPORT: &str = "usage.sync.report";

/// Which locally applied report effect the host must book-keep.
///
/// The payloads are borrowed because the effect is applied in place after the
/// request-candidate status has been recorded from the same report payload.
#[derive(Debug, Clone, Copy)]
pub enum LocalReportEffect<'a> {
    Sync {
        payload: &'a GatewaySyncReportRequest,
    },
    Stream {
        payload: &'a GatewayStreamReportRequest,
    },
}

/// Records the terminal status of the request candidate a report belongs to.
///
/// Hosts that persist nothing (persistence mode `None`, no writable repository,
/// unresolvable candidate slot) return `Ok(())` — a report that cannot be
/// attributed is dropped, not an error.
#[async_trait]
pub trait RequestCandidateStatusSink: Send + Sync {
    async fn record_report_request_candidate_status(
        &self,
        report_context: Option<&Value>,
        status_update: SchedulerRequestCandidateStatusUpdate,
    ) -> Result<(), ContractError>;
}

/// Widens a report context that only carries a request id into one that can be
/// handled locally, by looking up the request's single request candidate.
///
/// `None` means "nothing better is available"; hosts collapse read failures
/// into `None` because a dropped report is not an error.
#[async_trait]
pub trait ReportContextResolver: Send + Sync {
    async fn resolve_locally_actionable_request_candidate_report_context(
        &self,
        context: &Value,
    ) -> Option<Value>;
}

/// Applies the non-status book-keeping a locally handled report triggers
/// (quota snapshots, provider metadata, file mappings, ...).
#[async_trait]
pub trait LocalReportEffectSink: Send + Sync {
    async fn apply_local_report_effect(
        &self,
        effect: LocalReportEffect<'_>,
    ) -> Result<(), ContractError>;
}

/// A detached background task handed to a [`ReportTaskSpawner`].
///
/// Boxed so the port method stays object-safe; `Send + 'static` because the
/// task outlives the request that produced it.
pub type ReportTask = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// Spawns a detached background task.
///
/// The future is boxed so the method stays object-safe; the host keeps control
/// of task naming, instrumentation, and the runtime handle.
pub trait ReportTaskSpawner: Send + Sync {
    fn spawn_report_task(&self, task_name: &'static str, task: ReportTask);
}
