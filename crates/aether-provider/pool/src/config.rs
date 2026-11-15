//! Provider pool configuration and per-request runtime facts.
//!
//! These types are the vocabulary the pool scheduler speaks: what the admin UI
//! configured for a provider, and the runtime counters a single scheduling pass
//! reads. They live here rather than next to the admin handlers because the
//! request path needs them too, and a request-path module that names an admin
//! module cannot move out of the gateway binary.

use std::collections::{BTreeMap, BTreeSet};

use aether_pool_core::PoolMemberScoreRules;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminProviderPoolSchedulingPreset {
    pub preset: String,
    pub enabled: bool,
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminProviderPoolUnschedulableRule {
    pub keyword: String,
    pub duration_minutes: u64,
}

#[derive(Debug, Clone)]
pub struct AdminProviderPoolConfig {
    pub scheduling_presets: Vec<AdminProviderPoolSchedulingPreset>,
    pub unschedulable_rules: Vec<AdminProviderPoolUnschedulableRule>,
    pub lru_enabled: bool,
    pub skip_exhausted_accounts: bool,
    pub reserve_minimum_quota: bool,
    pub sticky_session_ttl_seconds: u64,
    pub latency_window_seconds: u64,
    pub latency_sample_limit: u64,
    pub cost_window_seconds: u64,
    pub cost_limit_per_key_tokens: Option<u64>,
    pub rate_limit_cooldown_seconds: u64,
    pub overload_cooldown_seconds: u64,
    pub probing_enabled: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub probing_target_percent: Option<f64>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub probing_target_count: Option<u64>,
    pub probe_concurrency: u64,
    pub account_self_check_enabled: bool,
    pub account_self_check_interval_minutes: u64,
    pub account_self_check_concurrency: u64,
    pub score_top_n: u64,
    pub score_fallback_scan_limit: u64,
    pub score_rules: PoolMemberScoreRules,
    pub stream_timeout_threshold: u64,
    pub stream_timeout_window_seconds: u64,
    pub stream_timeout_cooldown_seconds: u64,
}

#[derive(Debug, Default)]
pub struct AdminProviderPoolRuntimeState {
    pub total_sticky_sessions: usize,
    pub sticky_sessions_by_key: BTreeMap<String, usize>,
    pub sticky_bound_key_id: Option<String>,
    pub active_probe_member_ids: BTreeSet<String>,
    pub provider_in_flight: usize,
    pub provider_ema_in_flight: f64,
    pub provider_desired_hot: usize,
    pub provider_burst_pending: bool,
    pub cooldown_reason_by_key: BTreeMap<String, String>,
    pub cooldown_ttl_by_key: BTreeMap<String, u64>,
    pub cost_window_usage_by_key: BTreeMap<String, u64>,
    pub latency_avg_ms_by_key: BTreeMap<String, f64>,
    pub lru_score_by_key: BTreeMap<String, f64>,
}
