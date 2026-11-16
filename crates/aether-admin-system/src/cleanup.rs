//! The manual-usage-cleanup request vocabulary.
//!
//! These three types used to live in
//! `apps/aether-gateway/src/maintenance/runtime/usage_cleanup.rs`, next to the
//! sweep that consumes them. They moved here because they are the *request*
//! shape: the admin endpoint parses and validates them, and the maintenance
//! runner only reads the result. Keeping them in the app would have put the
//! definition of "what a valid cleanup request is" above the endpoint that
//! validates it.
//!
//! The app re-exports them from `crate::maintenance`, so its runner and its
//! scheduling code did not move.

use aether_data_contracts::repository::usage::UsageCleanupTargets;
use chrono::Utc;

/// What a manual usage cleanup run is expected to delete, as found by a preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ManualUsageCleanupPreview {
    pub body_cutoff: chrono::DateTime<Utc>,
    pub header_cutoff: chrono::DateTime<Utc>,
    pub log_cutoff: chrono::DateTime<Utc>,
    pub mode: ManualUsageCleanupMode,
    pub targets: UsageCleanupTargets,
    pub requested_older_than_days: Option<u32>,
    pub body_count: u64,
    pub header_count: u64,
    pub log_count: u64,
}

/// Which retention rule a manual usage cleanup applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualUsageCleanupMode {
    Policy,
    OlderThanDays,
    BeforeNow,
}

impl ManualUsageCleanupMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Policy => "policy",
            Self::OlderThanDays => "older_than_days",
            Self::BeforeNow => "before_now",
        }
    }
}

/// A validated manual usage cleanup request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualUsageCleanupOptions {
    pub mode: ManualUsageCleanupMode,
    pub requested_older_than_days: Option<u32>,
    pub targets: UsageCleanupTargets,
}

impl ManualUsageCleanupOptions {
    /// The answer to an empty request body: sweep by policy, every target.
    pub const fn policy() -> Self {
        Self {
            mode: ManualUsageCleanupMode::Policy,
            requested_older_than_days: None,
            targets: UsageCleanupTargets::all_policy_targets(),
        }
    }
}
