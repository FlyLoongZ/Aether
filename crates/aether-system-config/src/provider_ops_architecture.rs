//! Provider Ops architecture ids and connector auth types.
//!
//! The architecture id and the auth type are part of the outbound-policy digest, so
//! a credential binding has to canonicalize them exactly the way the provider catalog
//! does. One table is what makes a credential sealed for `new_api` fail to open if the
//! id is later spelled `New_API`. The catalog data (listings, per-architecture
//! schemas) stays in `aether-admin` as presentation data.

/// Canonicalize a requested Provider Ops architecture id.
///
/// An unknown id maps to `generic_api`, the architecture whose connector contract
/// every other one extends; a caller that must reject one compares input to result.
pub fn normalize_architecture_id(architecture_id: &str) -> &'static str {
    match architecture_id.trim() {
        "" => "generic_api",
        "generic_api" => "generic_api",
        "new_api" => "new_api",
        "cubence" => "cubence",
        "done_hub" => "done_hub",
        "yescode" => "yescode",
        "nekocode" => "nekocode",
        "anyrouter" => "anyrouter",
        "sub2api" => "sub2api",
        "usage_api" => "usage_api",
        _ => "generic_api",
    }
}

/// Whether a connector `auth_type` is one this deployment can carry out.
pub fn admin_provider_ops_is_supported_auth_type(auth_type: &str) -> bool {
    matches!(
        auth_type,
        "api_key" | "session_login" | "oauth" | "cookie" | "none"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn architecture_ids_fall_back_to_generic_api() {
        assert_eq!(normalize_architecture_id(""), "generic_api");
        assert_eq!(normalize_architecture_id("done_hub"), "done_hub");
        assert_eq!(normalize_architecture_id(" new_api "), "new_api");
        assert_eq!(normalize_architecture_id("unknown"), "generic_api");
    }

    #[test]
    fn only_known_connector_auth_types_are_supported() {
        for auth_type in ["api_key", "session_login", "oauth", "cookie", "none"] {
            assert!(admin_provider_ops_is_supported_auth_type(auth_type));
        }
        for auth_type in ["", "bearer", "API_KEY", "session-login"] {
            assert!(!admin_provider_ops_is_supported_auth_type(auth_type));
        }
    }
}
