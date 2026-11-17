//! The identity and scope of a provider-key pool score.
//!
//! Both the scheduler-side planner and the admin surface derive these two
//! strings, and `read_admin_pool_scores_by_key_id` looks rows up by the id: a
//! second format that differs by one byte would silently return no scores
//! instead of failing. So the derivation lives here, once.

use aether_data_contracts::repository::pool_scores::{
    PoolMemberIdentity, PoolScoreScope, POOL_SCORE_CAPABILITY_ACCOUNT,
    POOL_SCORE_SCOPE_KIND_ACCOUNT,
};

/// The scope every provider-key score is filed under.
pub fn provider_key_pool_score_scope() -> PoolScoreScope {
    PoolScoreScope {
        capability: POOL_SCORE_CAPABILITY_ACCOUNT.to_string(),
        scope_kind: POOL_SCORE_SCOPE_KIND_ACCOUNT.to_string(),
        scope_id: None,
    }
}

/// The stable row id for one provider key's score.
pub fn provider_key_pool_score_id(identity: &PoolMemberIdentity, scope: &PoolScoreScope) -> String {
    let raw = format!(
        "{}:{}:{}:{}:{}:{}:{}",
        identity.pool_kind,
        identity.pool_id,
        identity.member_kind,
        identity.member_id,
        scope.capability,
        scope.scope_kind,
        scope.scope_id.as_deref().unwrap_or("*")
    );
    format!(
        "pms-{:016x}-{:016x}",
        aether_ai_formats::planner_pure::stable_hash(raw.as_bytes()),
        aether_ai_formats::planner_pure::stable_hash(identity.member_id.as_bytes())
    )
}
