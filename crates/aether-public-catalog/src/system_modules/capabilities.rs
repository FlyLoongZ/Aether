//! The console's capability labels, as the public catalogue renders them.
//!
//! This is the rendering table: `name` (the key the enabled-set lookup reads) and
//! `short_name` (the console label). The definition table, which also holds the
//! `config_mode`, lives in `aether-public-users`' `capabilities` beside the profile
//! payload that reads it. Both tables must list the same names.

#[derive(Clone, Copy)]
pub struct PublicCapabilityDefinition {
    pub name: &'static str,
    pub short_name: &'static str,
}

pub const PUBLIC_CAPABILITY_DEFINITIONS: &[PublicCapabilityDefinition] = &[
    PublicCapabilityDefinition {
        name: "cache_1h",
        short_name: "1h缓存",
    },
    PublicCapabilityDefinition {
        name: "context_1m",
        short_name: "CLI 1M",
    },
    PublicCapabilityDefinition {
        name: "gemini_files",
        short_name: "文件API",
    },
];

fn capability_short_name_by_name(name: &str) -> Option<&'static str> {
    PUBLIC_CAPABILITY_DEFINITIONS
        .iter()
        .find(|capability| capability.name == name)
        .map(|capability| capability.short_name)
}

/// The enabled capabilities of one key, as the console labels they render as.
///
/// A capability the table does not know keeps its raw name rather than
/// disappearing — the admin key list shows what the row actually enables.
pub fn enabled_key_capability_short_names(capabilities: Option<&serde_json::Value>) -> Vec<String> {
    capabilities
        .and_then(serde_json::Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, enabled)| {
            enabled.as_bool().filter(|value| *value).map(|_| {
                capability_short_name_by_name(name)
                    .unwrap_or(name.as_str())
                    .to_string()
            })
        })
        .collect()
}
