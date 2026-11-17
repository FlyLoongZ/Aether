//! Pure helpers this family needs that have no host dependency.

// ---------------------------------------------------------------------------
// "Which pool-score row does this provider key own?"
// ---------------------------------------------------------------------------
//
// The id and the scope are `aether_pool_core`'s own functions, re-exported rather than
// respelled: `read_admin_pool_scores_by_key_id` looks rows up by this string, so a second
// derivation of the hash would silently return no scores instead of failing.

pub(crate) use aether_pool_core::{provider_key_pool_score_id, provider_key_pool_score_scope};
