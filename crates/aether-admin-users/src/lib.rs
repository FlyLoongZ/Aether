//! The admin user-management handler family, below the gateway binary.
//!
//! `handlers/admin/users/**` moved out of `apps/aether-gateway` whole — 5,560
//! lines across 24 files — with its route dispatch, its payload shaping and its
//! pure-function tests. It reaches the process only through [`UsersHost`].
//!
//! # What this family is
//!
//! Four route groups that share one user vocabulary: `/api/admin/users` (CRUD,
//! batch actions, selection resolution), `/api/admin/user-groups`, the per-user
//! session revocations, the per-user API-key routes, and the per-user billing
//! entitlements (`/api/admin/users/{id}/billing/...`). They share the
//! request-shape helpers in `shared` and the role policy in [`roles`], which is
//! why they moved as one family rather than five.
//!
//! # What stayed in the app
//!
//! Three things, and only three:
//!
//! * `impl UsersHost for AppState` — the single place that says "this process is
//!   the user-management host", with `GatewayError::into_contract_error` at each
//!   method so a `Client { status }` survives the boundary.
//! * The family's tests. They construct `AppState`, seed it through
//!   `with_auth_users_for_tests` / `with_auth_wallets_for_tests` /
//!   `GatewayDataState::with_*_for_tests`, and assert on process-level behaviour.
//!   A crate-side host would have to reimplement all of it — which is why every
//!   `cfg(test)` branch is a [`UsersHost`] method rather than a
//!   `cfg(any(test, feature = "testkit"))` seam here, and why this crate has no
//!   `testkit` feature at all.
//! * Thin re-exports, so `crate::handlers::admin::users::…` call sites did not
//!   move.
//!
//! # What moved *in* from elsewhere
//!
//! [`roles`] used to be `apps/aether-gateway/src/roles.rs`. It is 56 lines of
//! pure string comparison with no host dependency, and this family is its
//! heaviest consumer (18 of the app's 44 call sites). Leaving a copy behind
//! would put the definition of "may access the admin console" in two crates, so
//! the app's file is now a re-export of this module.
//!
//! `shared::wallet_authorization` moved the same way, for the same reason: the
//! standalone API-key family makes the identical "may this token mint balance"
//! decision, and the app's `handlers/admin/shared/wallet_authorization.rs` is now
//! a re-export of it.
//!
//! # How a handler reaches the host
//!
//! Every entry point takes `&AdminAppState<'_, H>` where `H: UsersHost + ?Sized`.
//! `AdminAppState` derefs to `H`, so `state.<trait method>()` resolves through
//! the deref and the spelled name did not change when the trait appeared. Two
//! kinds of call site did change:
//!
//! * the 24 one-line app forwards became `state.data().<x>()` — listed in
//!   [`host`];
//! * `state.app()` disappeared: the five billing calls are now `data()` calls,
//!   and the two raw-host reaches became a capability (`secret_key_ring()`,
//!   `decrypt_or_migrate_auth_api_key_secret()`).
//!
//! # The 24 `state.*` methods that did *not* become trait methods
//!
//! Each was a one-line forward to the same name on `GatewayDataState`, so the
//! crate calls `state.data()` instead:
//!
//! `count_export_users`, `find_export_user_by_id`, `find_user_group_by_id`,
//! `has_auth_api_key_writer`, `list_auth_api_key_export_records_by_user_ids`,
//! `list_auth_api_key_snapshots_by_ids`, `list_export_users`,
//! `list_export_users_page`, `list_user_auth_by_ids`, `list_user_group_members`,
//! `list_user_group_memberships_by_user_ids`, `list_user_groups`,
//! `list_user_groups_by_ids`, `list_wallet_snapshots_by_user_ids` (whose
//! data-lane name is `list_wallets_by_user_ids`),
//! `summarize_usage_totals_by_user_ids`, and the nine writes whose only app-side
//! extra step was `invalidate_auth_context_cache()` — `create/update/
//! delete_user_group`, `replace_user_group_members`,
//! `replace_user_groups_for_user`, `delete_user_api_key`,
//! `update_user_api_key_basic`, `set_user_api_key_locked`,
//! `update_user_feature_settings` — which are now `data()` plus an explicit
//! `state.invalidate_auth_context_cache()`.
//!
//! The five billing calls the family used to make as `state.app().<x>()` are
//! data-lane forwards too: `list_billing_plans`, `find_billing_plan`,
//! `list_user_plan_entitlements_with_history`, `create_plan_purchase_order`, and
//! `revoke_user_plan_entitlement` (data + invalidate). Two more,
//! `upsert_system_config_json_value` and `delete_system_config_value`, collapse
//! into `UsersHost::set_default_user_group_id`.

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
    build_admin_list_user_api_keys_response, build_admin_reveal_user_api_key_response,
    build_admin_toggle_user_api_key_lock_response, build_admin_update_user_api_key_response,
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
use aether_contracts::handler_values::normalize_feature_settings as normalize_admin_feature_settings;

/// The two permission-denial builders.
///
/// Exported rather than kept internal because the app's `users` test suite
/// asserts that a wallet denial is filed under the wallet audit category rather
/// than the account one, and that assertion has to read
/// `crate::audit::AdminAuditEvent` — the app's own type, which never leaves the
/// binary. The test therefore cannot live here, and driving a reimplementation
/// from there would assert nothing about this crate.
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
/// [`ContractError`] rather than the app's, which is why the app's shim converts
/// once with `ContractError::from`.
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
