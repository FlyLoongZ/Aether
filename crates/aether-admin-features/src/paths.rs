//! The five Gemini-files path predicates.
//!
//! Copied from `apps/aether-gateway/src/handlers/admin/shared/paths.rs`, which keeps
//! its own copy, so **if one of these paths changes, that copy must learn it**. A
//! predicate that disagrees with the router is a route that silently stops
//! matching: the control plane sets `route_kind`, the handler rejects the path, and
//! the request falls through to the next family with no error anywhere.

pub(crate) fn is_admin_gemini_files_mappings_root(request_path: &str) -> bool {
    matches!(
        request_path,
        "/api/admin/gemini-files/mappings" | "/api/admin/gemini-files/mappings/"
    )
}

pub(crate) fn is_admin_gemini_files_stats_root(request_path: &str) -> bool {
    matches!(
        request_path,
        "/api/admin/gemini-files/stats" | "/api/admin/gemini-files/stats/"
    )
}

pub(crate) fn is_admin_gemini_files_capable_keys_root(request_path: &str) -> bool {
    matches!(
        request_path,
        "/api/admin/gemini-files/capable-keys" | "/api/admin/gemini-files/capable-keys/"
    )
}

pub(crate) fn is_admin_gemini_files_upload_root(request_path: &str) -> bool {
    matches!(
        request_path,
        "/api/admin/gemini-files/upload" | "/api/admin/gemini-files/upload/"
    )
}

pub(crate) fn admin_gemini_file_mapping_id_from_path(request_path: &str) -> Option<String> {
    let raw = request_path.strip_prefix("/api/admin/gemini-files/mappings/")?;
    let normalized = raw.trim().trim_matches('/');
    if normalized.is_empty() || normalized.contains('/') {
        None
    } else {
        Some(normalized.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        admin_gemini_file_mapping_id_from_path, is_admin_gemini_files_capable_keys_root,
        is_admin_gemini_files_mappings_root, is_admin_gemini_files_stats_root,
        is_admin_gemini_files_upload_root,
    };

    #[test]
    fn gemini_files_roots_accept_the_trailing_slash_and_nothing_else() {
        for (matches_root, path, sibling) in [
            (
                is_admin_gemini_files_mappings_root as fn(&str) -> bool,
                "/api/admin/gemini-files/mappings",
                "/api/admin/gemini-files/mappings/abc",
            ),
            (
                is_admin_gemini_files_stats_root as fn(&str) -> bool,
                "/api/admin/gemini-files/stats",
                "/api/admin/gemini-files/stats/abc",
            ),
            (
                is_admin_gemini_files_capable_keys_root as fn(&str) -> bool,
                "/api/admin/gemini-files/capable-keys",
                "/api/admin/gemini-files/capable-keys/abc",
            ),
            (
                is_admin_gemini_files_upload_root as fn(&str) -> bool,
                "/api/admin/gemini-files/upload",
                "/api/admin/gemini-files/upload/abc",
            ),
        ] {
            assert!(matches_root(path), "rejected {path}");
            assert!(matches_root(&format!("{path}/")), "rejected {path}/");
            assert!(!matches_root(sibling), "accepted {sibling}");
        }
    }

    #[test]
    fn mapping_id_is_the_single_path_segment_after_the_root() {
        assert_eq!(
            admin_gemini_file_mapping_id_from_path("/api/admin/gemini-files/mappings/map-1"),
            Some("map-1".to_string())
        );
        assert_eq!(
            admin_gemini_file_mapping_id_from_path("/api/admin/gemini-files/mappings/map-1/"),
            Some("map-1".to_string())
        );
        for path in [
            "/api/admin/gemini-files/mappings",
            "/api/admin/gemini-files/mappings/",
            "/api/admin/gemini-files/mappings/a/b",
            "/api/admin/gemini-files/stats/map-1",
        ] {
            assert_eq!(admin_gemini_file_mapping_id_from_path(path), None);
        }
    }
}
