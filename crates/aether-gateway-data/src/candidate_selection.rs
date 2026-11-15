//! Requested-model row windows and scan budgets.
//!
//! Row reading, global-model-name resolution and minimal candidate enumeration
//! live in `aether_scheduler_core::candidate_runtime::row_selection` and are
//! re-exported below so `aether_gateway_data::candidate_selection::…` keeps
//! resolving. What stays here is the paging arithmetic: how one pinned version
//! of a format's rows is cut into windows, and how a request charges those
//! windows against a scan budget.

use aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow;
use aether_scheduler_core::row_supports_requested_model_with_model_directives_and_request_operation;

pub use aether_scheduler_core::candidate_runtime::row_selection::{
    auth_snapshot_constraints, enumerate_minimal_candidate_selection_with_required_capabilities,
    enumerate_minimal_candidate_selection_with_required_capabilities_for_request_operation,
    read_global_model_names_for_api_format, read_global_model_names_for_required_capability,
    read_requested_model_rows, resolve_reserved_global_model_name,
    MinimalCandidateSelectionRowSource, REQUESTED_MODEL_MAX_COLLECTED_ROWS,
};

pub const REQUESTED_MODEL_CANDIDATE_PAGE_SIZE: u32 = 256;

/// One window of candidate rows read from the data layer.
/// `rows` are the rows this request may consider, `scanned_rows` what the window
/// consumed against the scan budget, `scan_exhausted` whether nothing is left.
/// A full window does not prove the shape is exhausted.
#[derive(Debug, Clone)]
pub struct RequestedModelCandidateRowsPage {
    pub rows: Vec<StoredMinimalCandidateSelectionRow>,
    pub scanned_rows: u32,
    pub scan_exhausted: bool,
}

/// How much of one API format's row set a single request may walk.
/// The budget bounds a plan's cost, not its result: when it runs out the scan
/// stops even though rows remain, and callers must report "the budget ended"
/// rather than "there is nothing else".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CandidateScanBudget {
    used: u32,
    limit: u32,
}

impl CandidateScanBudget {
    pub const fn new(limit: u32) -> Self {
        Self { used: 0, limit }
    }

    pub const fn remaining(&self) -> u32 {
        self.limit.saturating_sub(self.used)
    }

    pub const fn is_exhausted(&self) -> bool {
        self.remaining() == 0
    }

    pub fn consume(&mut self, rows: u32) {
        self.used = self.used.saturating_add(rows).min(self.limit);
    }
}

/// The request-level filter, including the request operation.
/// A model mapping may be scoped to one operation (`compact` is the live
/// example), and `mapping_scope_matches` accepts an operation-scoped mapping only
/// when the request names it, so an unscoped call quietly drops those rows.
fn filter_rows_for_requested_model_for_operation(
    rows: Vec<StoredMinimalCandidateSelectionRow>,
    requested_model_name: &str,
    api_format: &str,
    enable_model_directives: bool,
    request_operation: Option<&str>,
) -> Vec<StoredMinimalCandidateSelectionRow> {
    rows.into_iter()
        .filter(|row| {
            row_supports_requested_model_with_model_directives_and_request_operation(
                row,
                requested_model_name,
                api_format,
                enable_model_directives,
                request_operation,
            )
        })
        .collect()
}

pub fn requested_model_candidate_names(
    requested_model_name: &str,
    enable_model_directives: bool,
) -> Vec<String> {
    let mut requested_names = vec![requested_model_name.trim().to_string()];
    if enable_model_directives {
        if let Some(base_model) =
            aether_ai_formats::model_directive_base_model(requested_model_name)
        {
            if !requested_names.iter().any(|value| value == &base_model) {
                requested_names.push(base_model);
            }
        }
    }
    requested_names
}

/// One requested-model window, cut from a pinned version.
/// The predicate is the one the query shape uses, filtering on the alias being
/// tried before the request-level filter runs, so the offsets here address
/// exactly the rows the data layer would have returned for the same window.
#[allow(clippy::too_many_arguments)]
pub fn requested_model_page_from_rows(
    all_rows: &[StoredMinimalCandidateSelectionRow],
    resolved_global_model_name: &str,
    api_format: &str,
    requested_model_name: &str,
    requested_name: &str,
    offset: u32,
    limit: u32,
    enable_model_directives: bool,
    request_operation: Option<&str>,
) -> RequestedModelCandidateRowsPage {
    let limit = limit.max(1);
    let window = requested_name_window_from_rows(
        all_rows,
        resolved_global_model_name,
        api_format,
        requested_name,
        offset,
        limit,
        request_operation,
    );
    finish_requested_model_window(
        window,
        api_format,
        requested_model_name,
        limit,
        enable_model_directives,
        request_operation,
    )
}

/// The target global model is resolved from the entire pinned version first;
/// only its matching rows belong to this window and its collection budget.
/// Other global models' broad aliases cannot shift these offsets.
pub fn requested_name_window_from_rows(
    all_rows: &[StoredMinimalCandidateSelectionRow],
    resolved_global_model_name: &str,
    api_format: &str,
    requested_name: &str,
    offset: u32,
    limit: u32,
    request_operation: Option<&str>,
) -> Vec<StoredMinimalCandidateSelectionRow> {
    let limit = limit.max(1);
    all_rows
        .iter()
        .filter(|row| row.global_model_name == resolved_global_model_name)
        .filter(|row| {
            row_supports_requested_model_with_model_directives_and_request_operation(
                row,
                requested_name,
                api_format,
                false,
                request_operation,
            )
        })
        .skip(offset as usize)
        .take(limit as usize)
        .cloned()
        .collect()
}

fn finish_requested_model_window(
    window: Vec<StoredMinimalCandidateSelectionRow>,
    api_format: &str,
    requested_model_name: &str,
    limit: u32,
    enable_model_directives: bool,
    request_operation: Option<&str>,
) -> RequestedModelCandidateRowsPage {
    let scanned_rows = window.len() as u32;
    let scan_exhausted = scanned_rows < limit;
    let rows = filter_rows_for_requested_model_for_operation(
        window,
        requested_model_name,
        api_format,
        enable_model_directives,
        request_operation,
    );
    RequestedModelCandidateRowsPage {
        rows,
        scanned_rows,
        scan_exhausted,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        read_requested_model_rows, requested_model_page_from_rows,
        MinimalCandidateSelectionRowSource, StoredMinimalCandidateSelectionRow,
    };
    use aether_contracts::ContractError;
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Counts how many times the version behind a format is read. Every window
    /// a caller pages through is cut from one of these reads.
    struct CountingSelectionSource {
        format_rows: Vec<StoredMinimalCandidateSelectionRow>,
        pins: AtomicUsize,
        format_reads: AtomicUsize,
    }

    impl CountingSelectionSource {
        fn new(format_rows: Vec<StoredMinimalCandidateSelectionRow>) -> Self {
            Self {
                format_rows,
                pins: AtomicUsize::new(0),
                format_reads: AtomicUsize::new(0),
            }
        }

        fn pins(&self) -> usize {
            self.pins.load(Ordering::SeqCst)
        }

        fn format_reads(&self) -> usize {
            self.format_reads.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl MinimalCandidateSelectionRowSource for CountingSelectionSource {
        async fn read_minimal_candidate_selection_rows_for_api_format(
            &self,
            _api_format: &str,
        ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, ContractError> {
            self.format_reads.fetch_add(1, Ordering::SeqCst);
            Ok(self.format_rows.clone())
        }

        async fn pin_minimal_candidate_selection_rows_for_api_format(
            &self,
            _api_format: &str,
        ) -> Result<Arc<Vec<StoredMinimalCandidateSelectionRow>>, ContractError> {
            self.pins.fetch_add(1, Ordering::SeqCst);
            Ok(Arc::new(self.format_rows.clone()))
        }
    }

    fn sample_row(global_model_name: &str) -> StoredMinimalCandidateSelectionRow {
        StoredMinimalCandidateSelectionRow {
            provider_id: "provider-1".to_string(),
            provider_name: "provider".to_string(),
            provider_type: "custom".to_string(),
            provider_priority: 10,
            provider_is_active: true,
            endpoint_id: "endpoint-1".to_string(),
            endpoint_api_format: "openai:chat".to_string(),
            endpoint_api_family: Some("openai".to_string()),
            endpoint_kind: Some("chat".to_string()),
            endpoint_is_active: true,
            key_id: "key-1".to_string(),
            key_name: "key".to_string(),
            key_auth_type: "api_key".to_string(),
            key_is_active: true,
            key_api_formats: Some(vec!["openai:chat".to_string()]),
            key_allowed_models: None,
            key_capabilities: None,
            key_internal_priority: 10,
            key_global_priority_by_format: None,
            model_id: "model-1".to_string(),
            global_model_id: "global-model-1".to_string(),
            global_model_name: global_model_name.to_string(),
            global_model_mappings: None,
            global_model_supports_streaming: Some(true),
            model_provider_model_name: global_model_name.to_string(),
            model_provider_model_mappings: None,
            model_supports_streaming: Some(true),
            model_is_active: true,
            model_is_available: true,
        }
    }

    #[tokio::test]
    async fn requested_model_rows_are_filtered_from_one_pinned_version() {
        let source = CountingSelectionSource::new(vec![sample_row("gpt-5")]);

        let result = read_requested_model_rows(&source, "openai:chat", "gpt-5", false, None)
            .await
            .expect("read should succeed")
            .expect("rows should resolve");

        assert_eq!(result.0, "gpt-5");
        assert_eq!(result.1.len(), 1);
        // One version read answers the whole walk, however many windows it
        // needs: the windows are slices, not queries.
        assert_eq!(source.pins(), 1);
        assert_eq!(source.format_reads(), 0);
    }

    #[tokio::test]
    async fn requested_model_rows_walk_stops_at_the_collected_row_limit() {
        let mut rows = Vec::new();
        for index in 0..(super::REQUESTED_MODEL_MAX_COLLECTED_ROWS + 5) {
            let mut row = sample_row("gpt-5");
            row.provider_id = format!("provider-{index}");
            row.endpoint_id = format!("endpoint-{index}");
            row.key_id = format!("key-{index}");
            row.model_id = format!("model-{index}");
            rows.push(row);
        }
        let source = CountingSelectionSource::new(rows);

        let result = read_requested_model_rows(&source, "openai:chat", "gpt-5", false, None)
            .await
            .expect("read should succeed")
            .expect("rows should resolve");

        assert_eq!(
            result.1.len(),
            super::REQUESTED_MODEL_MAX_COLLECTED_ROWS as usize
        );
        assert_eq!(source.pins(), 1);
        assert_eq!(source.format_reads(), 0);
    }

    #[tokio::test]
    async fn exact_alias_after_the_collection_budget_beats_broad_mappings() {
        for requested in ["requested-alias", "zzz-target"] {
            let mut rows = (0..super::REQUESTED_MODEL_MAX_COLLECTED_ROWS)
                .map(|index| {
                    let mut row = sample_row("aaa-general");
                    row.endpoint_id = format!("endpoint-{index}");
                    row.global_model_mappings = Some(vec![requested.to_string()]);
                    row
                })
                .collect::<Vec<_>>();
            let mut exact = sample_row("zzz-target");
            exact.model_provider_model_name = requested.to_string();
            rows.push(exact);
            let source = CountingSelectionSource::new(rows);

            let (global, rows) =
                read_requested_model_rows(&source, "openai:chat", requested, false, None)
                    .await
                    .unwrap()
                    .expect("exact match must remain reachable");
            assert_eq!(global, "zzz-target");
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].model_provider_model_name, requested);
            assert_eq!(source.pins(), 1);
        }
    }

    #[tokio::test]
    async fn operation_scoped_alias_is_used_for_global_resolution_too() {
        let mut row = sample_row("global-compact");
        row.model_provider_model_mappings = Some(vec![
            aether_data_contracts::repository::candidate_selection::StoredProviderModelMapping {
                name: "compact-alias".to_string(),
                priority: 0,
                api_formats: None,
                endpoint_ids: None,
                operations: Some(vec!["compact".to_string()]),
            },
        ]);
        let source = CountingSelectionSource::new(vec![row]);
        let result = read_requested_model_rows(
            &source,
            "openai:chat",
            "compact-alias",
            false,
            Some("compact"),
        )
        .await
        .unwrap()
        .expect("operation must reach the resolver");
        assert_eq!(result.0, "global-compact");
        assert_eq!(result.1.len(), 1);
        assert!(
            read_requested_model_rows(&source, "openai:chat", "compact-alias", false, None,)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn requested_model_window_reads_only_the_requested_slice() {
        let mut rows = Vec::new();
        for index in 0..10 {
            let mut row = sample_row("gpt-5");
            row.key_id = format!("key-{index}");
            rows.push(row);
        }

        let page = requested_model_page_from_rows(
            &rows,
            "gpt-5",
            "openai:chat",
            "gpt-5",
            "gpt-5",
            4,
            3,
            false,
            None,
        );

        assert_eq!(page.scanned_rows, 3);
        assert!(!page.scan_exhausted);
        assert_eq!(
            page.rows
                .iter()
                .map(|row| row.key_id.as_str())
                .collect::<Vec<_>>(),
            vec!["key-4", "key-5", "key-6"]
        );
    }

    /// A mapping scoped to one request operation is only offered to requests
    /// that name it. The window has to apply the same predicate the request
    /// does: an operation-scoped mapping does not mean "any operation".
    #[tokio::test]
    async fn a_window_applies_the_request_operation_scope() {
        let mut row = sample_row("compacted");
        row.model_provider_model_name = "gpt-5-compact".to_string();
        row.model_provider_model_mappings = Some(vec![
            aether_data_contracts::repository::candidate_selection::StoredProviderModelMapping {
                name: "gpt-5-compact".to_string(),
                priority: 0,
                api_formats: None,
                endpoint_ids: None,
                operations: Some(vec!["compact".to_string()]),
            },
        ]);
        let rows = vec![row];

        let compact = requested_model_page_from_rows(
            &rows,
            "compacted",
            "openai:chat",
            "gpt-5-compact",
            "gpt-5-compact",
            0,
            8,
            false,
            Some("compact"),
        );
        assert_eq!(compact.rows.len(), 1);
        assert_eq!(compact.scanned_rows, 1);

        let unscoped = requested_model_page_from_rows(
            &rows,
            "compacted",
            "openai:chat",
            "gpt-5-compact",
            "gpt-5-compact",
            0,
            8,
            false,
            None,
        );
        assert!(unscoped.rows.is_empty());
        assert_eq!(unscoped.scanned_rows, 0);
    }

    #[tokio::test]
    async fn requested_model_window_reports_an_exhausted_scan() {
        let rows = vec![sample_row("gpt-5")];

        let page = requested_model_page_from_rows(
            &rows,
            "gpt-5",
            "openai:chat",
            "gpt-5",
            "gpt-5",
            0,
            3,
            false,
            None,
        );

        assert_eq!(page.scanned_rows, 1);
        assert!(page.scan_exhausted);
        assert_eq!(page.rows.len(), 1);
    }
}
