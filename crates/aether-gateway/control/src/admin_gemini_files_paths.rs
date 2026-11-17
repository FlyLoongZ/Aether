//! The five `/api/admin/gemini-files/**` path predicates.
//!
//! Two surfaces answer for these paths: the admin classifier in this crate decides
//! the route kind from the path before any handler runs, and `aether-admin-features`
//! re-checks the same path when it dispatches. A drift between the two does not
//! raise an error — the request would only fall through to the next family — so
//! both sides call these functions instead of spelling the literals themselves.

/// The ledger root that `GET` (list) and `DELETE` (cleanup) share.
pub const ADMIN_GEMINI_FILES_MAPPINGS_PATH: &str = "/api/admin/gemini-files/mappings";

/// The mappings root plus its separator: the prefix every single-mapping path
/// carries. Spelled out because a `const` cannot concatenate another `const`.
pub const ADMIN_GEMINI_FILES_MAPPING_ITEM_PATH_PREFIX: &str = "/api/admin/gemini-files/mappings/";

/// The aggregate counters route.
pub const ADMIN_GEMINI_FILES_STATS_PATH: &str = "/api/admin/gemini-files/stats";

/// The keys that can hold a Gemini file mapping.
pub const ADMIN_GEMINI_FILES_CAPABLE_KEYS_PATH: &str = "/api/admin/gemini-files/capable-keys";

/// The multipart upload route.
pub const ADMIN_GEMINI_FILES_UPLOAD_PATH: &str = "/api/admin/gemini-files/upload";

/// `request_path` is `root` exactly, with or without its one trailing slash.
fn is_root(request_path: &str, root: &str) -> bool {
    request_path
        .strip_prefix(root)
        .is_some_and(|rest| rest.is_empty() || rest == "/")
}

pub fn is_admin_gemini_files_mappings_root(request_path: &str) -> bool {
    is_root(request_path, ADMIN_GEMINI_FILES_MAPPINGS_PATH)
}

pub fn is_admin_gemini_files_stats_root(request_path: &str) -> bool {
    is_root(request_path, ADMIN_GEMINI_FILES_STATS_PATH)
}

pub fn is_admin_gemini_files_capable_keys_root(request_path: &str) -> bool {
    is_root(request_path, ADMIN_GEMINI_FILES_CAPABLE_KEYS_PATH)
}

pub fn is_admin_gemini_files_upload_root(request_path: &str) -> bool {
    is_root(request_path, ADMIN_GEMINI_FILES_UPLOAD_PATH)
}

/// The mapping id a `/api/admin/gemini-files/mappings/{id}` path names.
///
/// `None` for the root itself and for anything with more than one segment after
/// it, which is why a handler answering `None` with `404` cannot be reached by a
/// path the classifier would not have routed here.
pub fn admin_gemini_file_mapping_id_from_path(request_path: &str) -> Option<String> {
    let raw = request_path
        .strip_prefix(ADMIN_GEMINI_FILES_MAPPINGS_PATH)?
        .strip_prefix('/')?;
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
        is_admin_gemini_files_upload_root, ADMIN_GEMINI_FILES_MAPPINGS_PATH,
        ADMIN_GEMINI_FILES_MAPPING_ITEM_PATH_PREFIX,
    };

    #[test]
    fn the_item_prefix_is_the_mappings_root_plus_its_separator() {
        assert_eq!(
            format!("{ADMIN_GEMINI_FILES_MAPPINGS_PATH}/"),
            ADMIN_GEMINI_FILES_MAPPING_ITEM_PATH_PREFIX
        );
    }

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
