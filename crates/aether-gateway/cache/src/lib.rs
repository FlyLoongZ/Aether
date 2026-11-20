//! Gateway caches that hold no host state.
//!
//! Each of these owns only its own entries: no `AppState`, no error type of
//! the binary. They live here rather than in the application because the
//! request path needs them and nothing in them needs the request path.

pub mod auth_api_key_last_used;
pub mod auth_context;
pub mod auth_runtime;
pub mod candidate_page;
pub mod dashboard_response;
pub mod overview_total;
pub mod scheduler_affinity;
pub mod scheduler_affinity_writer;
pub mod system_config;

pub use auth_api_key_last_used::AuthApiKeyLastUsedCache;
pub use auth_context::{is_negative_auth_context, AuthContextCache, AUTH_CONTEXT_CACHE_TTL};
pub use auth_runtime::{
    AuthApiKeyFeatureCacheKey, AuthApiKeyIdentityCacheKey, AuthSnapshotCache, AuthSnapshotCacheKey,
    CacheError, JsonValueCache, ValueCache,
};
pub use candidate_page::{
    candidate_page_cache_max_stale_age, candidate_page_cache_metric_samples,
    candidate_page_cache_ttl_from_env, record_candidate_page_cache_follower_wait,
    record_candidate_page_cache_hit, record_candidate_page_cache_load,
    record_candidate_page_cache_miss, record_candidate_page_cache_none,
    record_candidate_page_resolve_cache_follower_wait, record_candidate_page_resolve_cache_hit,
    record_candidate_page_resolve_cache_load, record_candidate_page_resolve_cache_miss,
    CandidatePageCacheKey, CandidateResolvedPageCacheKey,
};
pub use dashboard_response::{
    DashboardResponseCache, DASHBOARD_DAILY_CACHE_TTL, DASHBOARD_PROVIDER_STATUS_CACHE_TTL,
    DASHBOARD_STATS_CACHE_TTL,
};
pub use overview_total::{OverviewTotalCache, OverviewTotalRead, OverviewTotalRefresh};
pub use scheduler_affinity::{
    SchedulerAffinityCache, SchedulerAffinitySnapshotEntry, SchedulerAffinityTarget,
};
pub use system_config::SystemConfigCache;
