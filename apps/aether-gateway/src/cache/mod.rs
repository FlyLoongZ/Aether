mod candidate_page;

use crate::GatewayError;

pub(crate) use aether_gateway_cache::dashboard_response::{
    DashboardResponseCache, DASHBOARD_DAILY_CACHE_TTL, DASHBOARD_PROVIDER_STATUS_CACHE_TTL,
    DASHBOARD_STATS_CACHE_TTL,
};
pub(crate) use aether_gateway_cache::overview_total::{OverviewTotalCache, OverviewTotalRead};
pub(crate) use aether_gateway_cache::scheduler_affinity::{
    SchedulerAffinityCache, SchedulerAffinitySnapshotEntry, SchedulerAffinityTarget,
};
pub(crate) use aether_gateway_cache::AuthApiKeyLastUsedCache;
// The caches are generic over their failure type so the crate stays free of the
// binary's error. These aliases pin it to `GatewayError`, which keeps every call
// site reading exactly as it did before the move.
pub(crate) type ValueCache<K, V> = aether_gateway_cache::ValueCache<K, V, GatewayError>;
pub(crate) type JsonValueCache<K> = aether_gateway_cache::JsonValueCache<K, GatewayError>;
pub(crate) type AuthSnapshotCache = aether_gateway_cache::AuthSnapshotCache<GatewayError>;
pub(crate) type SystemConfigCache = aether_gateway_cache::SystemConfigCache<GatewayError>;
pub(crate) type AuthContextCache = aether_gateway_cache::AuthContextCache<GatewayError>;

pub(crate) use aether_gateway_cache::{
    is_negative_auth_context, AuthApiKeyFeatureCacheKey, AuthApiKeyIdentityCacheKey,
    AuthSnapshotCacheKey, AUTH_CONTEXT_CACHE_TTL,
};

pub(crate) use candidate_page::{
    candidate_page_cache_max_stale_age, candidate_page_cache_metric_samples,
    candidate_page_cache_ttl_from_env, record_candidate_page_cache_follower_wait,
    record_candidate_page_cache_hit, record_candidate_page_cache_load,
    record_candidate_page_cache_miss, record_candidate_page_cache_none,
    record_candidate_page_resolve_cache_follower_wait, record_candidate_page_resolve_cache_hit,
    record_candidate_page_resolve_cache_load, record_candidate_page_resolve_cache_miss,
    CandidatePageCache, CandidatePageCacheKey, CandidatePageSnapshot, CandidateResolvedPageCache,
    CandidateResolvedPageCacheKey, CandidateResolvedPageSnapshot,
};
