//! Route-path predicates for the system family.
//!
//! Every one of these is a pure path split, and `aether_domain_values::system` already
//! owns them (the `admin/*` families share the same path grammar). This module is
//! the crate's spelling of that grammar so a handler does not import the kernel
//! directly and the two never disagree.

pub fn is_admin_management_tokens_root(request_path: &str) -> bool {
    aether_domain_values::system::is_admin_management_tokens_root(request_path)
}

pub fn is_admin_system_configs_root(request_path: &str) -> bool {
    aether_domain_values::system::is_admin_system_configs_root(request_path)
}

pub fn is_admin_system_email_templates_root(request_path: &str) -> bool {
    aether_domain_values::system::is_admin_system_email_templates_root(request_path)
}

pub fn admin_system_config_key_from_path(request_path: &str) -> Option<String> {
    aether_domain_values::system::admin_system_config_key_from_path(request_path)
}

pub fn admin_system_email_template_type_from_path(request_path: &str) -> Option<String> {
    aether_domain_values::system::admin_system_email_template_type_from_path(request_path)
}

pub fn admin_system_email_template_preview_type_from_path(request_path: &str) -> Option<String> {
    aether_domain_values::system::admin_system_email_template_preview_type_from_path(request_path)
}

pub fn admin_system_email_template_reset_type_from_path(request_path: &str) -> Option<String> {
    aether_domain_values::system::admin_system_email_template_reset_type_from_path(request_path)
}

pub fn admin_management_token_id_from_path(request_path: &str) -> Option<String> {
    aether_domain_values::system::admin_management_token_id_from_path(request_path)
}

pub fn admin_management_token_status_id_from_path(request_path: &str) -> Option<String> {
    aether_domain_values::system::admin_management_token_status_id_from_path(request_path)
}

pub fn admin_management_token_regenerate_id_from_path(request_path: &str) -> Option<String> {
    aether_domain_values::system::admin_management_token_regenerate_id_from_path(request_path)
}

pub fn admin_adaptive_key_id_from_path(path: &str) -> Option<String> {
    aether_domain_values::system::admin_adaptive_key_id_from_path(path)
}
