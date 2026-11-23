//! The admin user-management handler family, below the gateway binary.
//!
//! Four route groups over one user vocabulary: `/api/admin/users` (CRUD, batch
//! actions, selection resolution), `/api/admin/user-groups`, the per-user session
//! revocations, the per-user API-key routes and the per-user billing entitlements.
//! They share the request-shape helpers in `shared` and the role policy in [`roles`].
//!
//! `cfg(test)` branches are [`UsersHost`] methods rather than seams here, because the family's
//! tests build an `AppState` and `cfg(test)` does not cross a crate boundary, so there is no
//! `testkit` feature. [`roles`] and `shared::wallet_authorization` are the single definitions of
//! "may access the admin console" and "may this token mint balance"; the app re-exports both.

use aether_admin_api::{AdminRouteRequest, AdminRouteResult};
use aether_contracts::ContractError;

pub mod host;
pub mod roles;

mod api_keys;
mod batch;
mod billing;
mod groups;
mod lifecycle;
mod routes;
mod sessions;
mod shared;

pub use self::host::{AdminCreditPaymentOrderOutcome, AdminUserSessionView, UsersHost};
pub use self::roles::{
    can_access_admin_console, can_write_admin_console, is_audit_admin_role, is_full_admin_role,
    normalize_assignable_user_role, ROLE_ADMIN, ROLE_AUDIT_ADMIN, ROLE_USER,
};
// Values the rest of the app reaches through `crate::handlers::admin::users::…`.
// Everything else the family exports is internal to it.
pub use self::api_keys::{
    default_admin_user_api_key_name, format_optional_instant_rfc3339,
    generate_admin_user_api_key_plaintext, hash_admin_user_api_key, masked_user_api_key_display,
    normalize_admin_optional_api_key_name,
};
/// The wallet-field authorization policy, shared with the app's standalone
/// API-key family (which re-exports it at the path it always had).
pub use self::shared::wallet_authorization::{
    may_adjust_wallet_balances, warn_dropped_wallet_fields,
};
pub use self::shared::{
    normalize_admin_list_policy_mode, normalize_admin_rate_limit_policy_mode,
    normalize_admin_user_api_formats, normalize_admin_user_ip_rules,
    normalize_admin_user_string_list,
};

use self::api_keys::{
    build_admin_create_user_api_key_response, build_admin_delete_user_api_key_response,
    build_admin_list_user_api_keys_response, build_admin_refresh_user_api_key_response,
    build_admin_reveal_user_api_key_response, build_admin_toggle_user_api_key_lock_response,
    build_admin_update_user_api_key_response,
};
use self::batch::{
    build_admin_resolve_user_selection_response, build_admin_user_batch_action_response,
};
use self::billing::{
    build_admin_grant_user_billing_plan_response,
    build_admin_list_user_billing_entitlements_response,
    build_admin_revoke_user_billing_entitlement_response,
};
use self::groups::{
    build_admin_create_user_group_response, build_admin_delete_user_group_response,
    build_admin_list_user_group_members_response, build_admin_list_user_groups_response,
    build_admin_replace_user_group_members_response, build_admin_set_default_user_group_response,
    build_admin_update_user_group_response,
};
use self::lifecycle::{
    build_admin_create_user_response, build_admin_delete_user_response,
    build_admin_get_user_response, build_admin_list_users_response,
    build_admin_update_user_response,
};
use self::sessions::{
    build_admin_delete_user_session_response, build_admin_delete_user_sessions_response,
    build_admin_list_user_sessions_response,
};
use self::shared::{
    admin_default_user_initial_gift, build_admin_users_bad_request_response,
    build_admin_users_data_unavailable_response, build_admin_users_read_only_response,
    disabled_user_policy_detail, disabled_user_policy_field, format_optional_datetime_iso8601,
    management_token_may_adjust_admin_wallet_balance,
    management_token_may_administer_user_accounts, normalize_admin_optional_user_email,
    normalize_admin_user_group_ids, normalize_admin_user_role, normalize_admin_username,
    validate_admin_user_password, AdminCreateUserApiKeyRequest, AdminCreateUserRequest,
    AdminToggleUserApiKeyLockRequest, AdminUpdateUserApiKeyRequest,
};
pub use aether_contracts::handler_values::normalize_feature_settings as normalize_admin_feature_settings;

/// The two permission-denial builders.
///
/// Exported because the app's `users` test suite asserts the audit category a wallet
/// denial is filed under, and that assertion needs the app's own `AdminAuditEvent`.
pub use self::shared::{
    build_admin_users_permission_denied_response,
    build_admin_users_wallet_permission_denied_response,
};

/// Body text of the `503` the family answers when its data layer is absent.
pub(crate) const ADMIN_USERS_DATA_UNAVAILABLE_DETAIL: &str =
    "Admin user management data unavailable";

/// Dispatch one admin request into the user-management family.
///
/// `None` means "not mine"; the caller tries the next family. The error is
/// [`ContractError`], which the app's shim converts once with `ContractError::from`.
pub async fn maybe_build_local_admin_users_response<H: UsersHost + ?Sized>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult<ContractError> {
    routes::maybe_build_local_admin_users_routes_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await
}
