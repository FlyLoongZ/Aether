//! `AppState` adapters for the usage runtime's report ports.
//!
//! The ports themselves live in `aether_usage_runtime::report_ports`; each impl
//! here forwards to the app-side implementation that already owned the body and
//! converts its error once, at the boundary.
//!
//! `LocalReportEffect` is the runtime's own enum — `aether_gateway_orchestration::report_effects`
//! re-exports it instead of defining a second one with the same two variants, so
//! the effect a port hands back is passed straight to the app-side applier.

use aether_contracts::ContractError;
use aether_scheduler_core::SchedulerRequestCandidateStatusUpdate;
use aether_usage_runtime::{
    LocalReportEffect, LocalReportEffectSink, ReportContextResolver, ReportTask, ReportTaskSpawner,
    RequestCandidateStatusSink,
};
use async_trait::async_trait;
use serde_json::Value;

use crate::request_candidate_runtime::{
    record_report_request_candidate_status as record_candidate_status,
    resolve_locally_actionable_request_candidate_report_context as resolve_report_context,
};
use crate::AppState;

#[async_trait]
impl RequestCandidateStatusSink for AppState {
    async fn record_report_request_candidate_status(
        &self,
        report_context: Option<&Value>,
        status_update: SchedulerRequestCandidateStatusUpdate,
    ) -> Result<(), ContractError> {
        record_candidate_status(self, report_context, status_update).await;
        Ok(())
    }
}

#[async_trait]
impl ReportContextResolver for AppState {
    async fn resolve_locally_actionable_request_candidate_report_context(
        &self,
        context: &Value,
    ) -> Option<Value> {
        resolve_report_context(self, context).await
    }
}

#[async_trait]
impl LocalReportEffectSink for AppState {
    async fn apply_local_report_effect(
        &self,
        effect: LocalReportEffect<'_>,
    ) -> Result<(), ContractError> {
        crate::orchestration::apply_local_report_effect(self, effect).await;
        Ok(())
    }
}

impl ReportTaskSpawner for AppState {
    fn spawn_report_task(&self, task_name: &'static str, task: ReportTask) {
        aether_task_runtime::spawn_fire_and_forget(task_name, task);
    }
}
