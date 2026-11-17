use crate::GatewayError;

use aether_gateway_cache::candidate_page::{
    CandidatePageCacheKey, CandidatePageSnapshot, CandidateResolvedPageCacheKey,
    CandidateResolvedPageSnapshot,
};

// The caches are generic over their failure type so the crate stays free of the
// binary's error. These aliases pin it to `GatewayError`, which keeps every call
// site reading exactly as it did before the move.
pub(crate) type ValueCache<K, V> = aether_gateway_cache::ValueCache<K, V, GatewayError>;
pub(crate) type JsonValueCache<K> = aether_gateway_cache::JsonValueCache<K, GatewayError>;
pub(crate) type AuthSnapshotCache = aether_gateway_cache::AuthSnapshotCache<GatewayError>;
pub(crate) type SystemConfigCache = aether_gateway_cache::SystemConfigCache<GatewayError>;
pub(crate) type AuthContextCache = aether_gateway_cache::AuthContextCache<GatewayError>;

// `ValueCache` carries the failure type as a parameter so the crate stays free of
// the binary's error; these two aliases pin it, like the ones above.
pub(crate) type CandidatePageCache =
    ValueCache<CandidatePageCacheKey, std::sync::Arc<CandidatePageSnapshot>>;
pub(crate) type CandidateResolvedPageCache =
    ValueCache<CandidateResolvedPageCacheKey, std::sync::Arc<CandidateResolvedPageSnapshot>>;
