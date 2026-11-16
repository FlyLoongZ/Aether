//! The public capability vocabulary the two capability validators read.
//!
//! This table is the definition of what a user may configure: `name` and
//! `config_mode`. The app keeps its own copy, which also carries `short_name` for
//! the console label, because its module status payload builders still read it and
//! a handler crate cannot depend on the binary. A new entry must be added on both
//! sides, or the user-configurable set changes silently.

pub(crate) struct PublicCapabilityDefinition {
    pub(crate) name: &'static str,
    pub(crate) config_mode: &'static str,
}

pub(crate) const PUBLIC_CAPABILITY_DEFINITIONS: &[PublicCapabilityDefinition] = &[
    PublicCapabilityDefinition {
        name: "cache_1h",
        config_mode: "request_param",
    },
    PublicCapabilityDefinition {
        name: "context_1m",
        config_mode: "request_param",
    },
    PublicCapabilityDefinition {
        name: "gemini_files",
        config_mode: "request_param",
    },
];
