//! The Gemini file path predicates, re-exported from `aether-gateway-control`.
//!
//! The definitions live in `aether_gateway_control::admin_gemini_files_paths` because two
//! surfaces answer for these paths: the control plane decides the `route_kind` from the path
//! before a handler runs, and this family validates the same path again on dispatch. A drift
//! between the two would not raise an error — the request would only fall through to the next
//! family — so both sides call one set of functions.
//!
//! The re-export keeps the `crate::paths::…` spelling the call sites in [`crate::gemini_files`]
//! already use; the tests for the predicates sit beside the definitions.

pub(crate) use aether_gateway_control::admin_gemini_files_paths::{
    admin_gemini_file_mapping_id_from_path, is_admin_gemini_files_capable_keys_root,
    is_admin_gemini_files_mappings_root, is_admin_gemini_files_stats_root,
    is_admin_gemini_files_upload_root, ADMIN_GEMINI_FILES_MAPPING_ITEM_PATH_PREFIX,
};
