use aether_domain_values::provider::quota as admin_provider_quota_pure;

pub fn parse_kiro_usage_response(
    value: &serde_json::Value,
    updated_at: u64,
) -> Option<serde_json::Value> {
    admin_provider_quota_pure::parse_kiro_usage_response(value, updated_at)
}
