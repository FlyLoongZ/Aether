use aether_contracts::rfc3339_utc_opt;
use aether_data_contracts::repository::management_tokens::{
    StoredManagementToken, StoredManagementTokenUserSummary,
};
use serde_json::json;

use crate::control::management_token_permission_mode_and_summary;

fn build_management_token_user_payload(
    user: &StoredManagementTokenUserSummary,
) -> serde_json::Value {
    json!({
        "id": user.id,
        "email": user.email,
        "username": user.username,
        "role": user.role,
    })
}

pub(crate) fn build_management_token_payload(
    token: &StoredManagementToken,
    user: Option<&StoredManagementTokenUserSummary>,
) -> serde_json::Value {
    let (permission_mode, permission_summary) =
        management_token_permission_mode_and_summary(token.permissions.as_ref());
    let mut payload = json!({
        "id": token.id,
        "user_id": token.user_id,
        "name": token.name,
        "description": token.description,
        "token_display": token.token_display(),
        "allowed_ips": token.allowed_ips,
        "permissions": token.permissions,
        "permission_mode": permission_mode,
        "permission_summary": permission_summary,
        "expires_at": rfc3339_utc_opt(token.expires_at),
        "last_used_at": rfc3339_utc_opt(token.last_used_at),
        "last_used_ip": token.last_used_ip,
        "usage_count": token.usage_count,
        "is_active": token.is_active,
        "created_at": rfc3339_utc_opt(token.created_at),
        "updated_at": rfc3339_utc_opt(token.updated_at),
    });
    if let Some(user) = user {
        payload["user"] = build_management_token_user_payload(user);
    }
    payload
}
