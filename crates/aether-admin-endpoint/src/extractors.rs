//! The three path parsers the endpoint routes need.
//!
//! Each one is "strip this prefix, trim, answer `None` when nothing is left".
//! They are separate functions rather than one generic parser because the three
//! prefixes are not interchangeable: `health/keys/` is the recover-all prefix and
//! `health/key/` is the single-key one, so a shared helper would have to be told
//! which collision it was avoiding.

/// `/api/admin/endpoints/health/key/{id}` → `{id}`.
pub(crate) fn admin_health_key_id(request_path: &str) -> Option<String> {
    let raw = request_path.strip_prefix("/api/admin/endpoints/health/key/")?;
    let normalized = raw.trim().trim_matches('/');
    if normalized.is_empty() {
        None
    } else {
        Some(normalized.to_string())
    }
}

/// `/api/admin/endpoints/health/keys/{id}` → `{id}`.
pub(crate) fn admin_recover_key_id(request_path: &str) -> Option<String> {
    let raw = request_path.strip_prefix("/api/admin/endpoints/health/keys/")?;
    let normalized = raw.trim().trim_matches('/');
    if normalized.is_empty() {
        None
    } else {
        Some(normalized.to_string())
    }
}

/// `/api/admin/endpoints/rpm/key/{id}` → `{id}`.
pub(crate) fn admin_rpm_key_id(request_path: &str) -> Option<String> {
    let raw = request_path.strip_prefix("/api/admin/endpoints/rpm/key/")?;
    let normalized = raw.trim().trim_matches('/');
    if normalized.is_empty() {
        None
    } else {
        Some(normalized.to_string())
    }
}
