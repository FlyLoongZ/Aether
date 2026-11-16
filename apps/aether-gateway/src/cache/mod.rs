use crate::GatewayError;

pub(crate) use aether_gateway_cache::dashboard_response::DashboardResponseCache;
pub(crate) use aether_gateway_cache::overview_total::OverviewTotalCache;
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

pub(crate) use aether_gateway_cache::candidate_page::{
    candidate_page_cache_max_stale_age, candidate_page_cache_metric_samples,
    candidate_page_cache_ttl_from_env, record_candidate_page_cache_follower_wait,
    record_candidate_page_cache_hit, record_candidate_page_cache_load,
    record_candidate_page_cache_miss, record_candidate_page_cache_none,
    record_candidate_page_resolve_cache_follower_wait, record_candidate_page_resolve_cache_hit,
    record_candidate_page_resolve_cache_load, record_candidate_page_resolve_cache_miss,
    CandidatePageCacheKey, CandidatePageSnapshot, CandidateResolvedPageCacheKey,
    CandidateResolvedPageSnapshot,
};
// `ValueCache` carries the failure type as a parameter so the crate stays free of
// the binary's error; these two aliases pin it, like the ones above.
pub(crate) type CandidatePageCache =
    ValueCache<CandidatePageCacheKey, std::sync::Arc<CandidatePageSnapshot>>;
pub(crate) type CandidateResolvedPageCache =
    ValueCache<CandidateResolvedPageCacheKey, std::sync::Arc<CandidateResolvedPageSnapshot>>;
