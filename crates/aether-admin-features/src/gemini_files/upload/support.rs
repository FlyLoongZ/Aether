//! The `key_ids` query parameter of the upload route.
//!
//! A pure function of the query string — the app's version took an
//! `AdminAppState` and dropped it on the first line.

use aether_admin_api::AdminRequestContext;
use aether_contracts::handler_values::query_param_value;

/// The requested key ids, trimmed, de-duplicated and order-preserving.
///
/// Order matters: the response's `results` array is in the operator's order, and
/// a de-duplicated second mention must not shift the entries after it.
pub(super) fn admin_gemini_files_query_key_ids(
    request_context: &AdminRequestContext<'_>,
) -> Vec<String> {
    let mut key_ids = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let Some(raw) = query_param_value(request_context.query_string(), "key_ids") else {
        return key_ids;
    };
    for key_id in raw.split(',') {
        let trimmed = key_id.trim();
        if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
            continue;
        }
        key_ids.push(trimmed.to_string());
    }
    key_ids
}
