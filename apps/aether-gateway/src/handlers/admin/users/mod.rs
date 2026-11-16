//! The user-management family: a thin shim over `aether-admin-users`.
//!
//! Everything this module used to own — 5,560 lines of route dispatch, payload
//! shaping, batch orchestration and user/group/session/API-key/billing-entitlement
//! handling — now lives in [`aether_admin_users`]. What is left here is the only
//! part that has to know about this process:
//!
//! * the re-exports, so `crate::handlers::admin::users::…` call sites did not
//!   move;
//! * `impl UsersHost for AppState`, the single place that says "this process is
//!   the user-management host";
//! * the one family test that needs both an `AppState` host and the app's own
//!   `AdminAuditEvent` type. The rest of the family's tests live where they
//!   always did, in `crate::tests::control::admin::{users,users_batch}` and
//!   `crate::control::tests::admin_users` — they drive `AppState` through the
//!   in-memory user/wallet/session stores and never named this module.
//!
//! # Why every method's body is one `map_err`
//!
//! The crate returns [`aether_contracts::ContractError`]; the app returns its own
//! `GatewayError`. [`GatewayError::into_contract_error`] is the only conversion
//! that preserves `Client { status }`, so each delegation narrows the error there
//! and nowhere else. Reach for `AppState::x(self, …)` rather than `self.x(…)` on
//! purpose: the fully-qualified form keeps each delegation one readable line and
//! stops a future inherent method from being mistaken for the trait's.

use std::future::Future;

use aether_admin_users::{AdminCreditPaymentOrderOutcome, AdminUserSessionView, UsersHost};
use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::{
    CreateUserApiKeyRecord, StoredAuthApiKeyExportRecord,
};
use aether_data_contracts::repository::users::{
    StoredUserAuthRecord, StoredUserGroup, StoredUserSummary,
};
use aether_data_contracts::repository::wallet::{
    AdminWalletTransactionRecord, InitializeAuthWalletOutcome, StoredWalletSnapshot,
    WalletLookupKey,
};
use aether_system_config::ports::SecretKeyRing;
use axum::body::Body;
use axum::response::Response;
use chrono::{DateTime, Utc};
use std::collections::BTreeMap;

use crate::{AppState, GatewayError};

// The values the rest of the app reaches through this path. Everything else the
// family exports was internal to it and stayed internal.
pub(crate) use aether_admin_users::{
    default_admin_user_api_key_name, format_optional_instant_rfc3339,
    generate_admin_user_api_key_plaintext, hash_admin_user_api_key, masked_user_api_key_display,
    maybe_build_local_admin_users_response, normalize_admin_list_policy_mode,
    normalize_admin_optional_api_key_name, normalize_admin_rate_limit_policy_mode,
    normalize_admin_user_api_formats, normalize_admin_user_ip_rules,
    normalize_admin_user_string_list,
};

pub(crate) use crate::handlers::shared::normalize_feature_settings as normalize_admin_feature_settings;

#[cfg(test)]
mod tests;

/// `AppState` is the user-management host.
impl UsersHost for AppState {
    // --- capability gates ------------------------------------------------

    fn has_auth_user_write_capability(&self) -> bool {
        AppState::has_auth_user_write_capability(self)
    }

    fn has_auth_wallet_write_capability(&self) -> bool {
        AppState::has_auth_wallet_write_capability(self)
    }

    // --- user reads ------------------------------------------------------

    fn find_user_auth_by_id<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::find_user_auth_by_id(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn find_user_auth_by_identifier<'a>(
        &'a self,
        identifier: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::find_user_auth_by_identifier(self, identifier)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn resolve_auth_user_summaries_by_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<BTreeMap<String, StoredUserSummary>, ContractError>> + Send + 'a
    {
        async move {
            AppState::resolve_auth_user_summaries_by_ids(self, user_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn count_active_admin_users<'a>(
        &'a self,
    ) -> impl Future<Output = Result<u64, ContractError>> + Send + 'a {
        async move {
            AppState::count_active_admin_users(self)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn count_user_pending_refunds<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<u64, ContractError>> + Send + 'a {
        async move {
            AppState::count_user_pending_refunds(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn count_user_pending_payment_orders<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<u64, ContractError>> + Send + 'a {
        async move {
            AppState::count_user_pending_payment_orders(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn is_other_user_auth_email_taken<'a>(
        &'a self,
        email: &'a str,
        user_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::is_other_user_auth_email_taken(self, email, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn is_other_user_auth_username_taken<'a>(
        &'a self,
        username: &'a str,
        user_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::is_other_user_auth_username_taken(self, username, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- user writes -----------------------------------------------------

    fn create_local_auth_user_with_settings<'a>(
        &'a self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        password_hash: String,
        role: String,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::create_local_auth_user_with_settings(
                self,
                email,
                email_verified,
                username,
                password_hash,
                role,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_local_auth_user_profile<'a>(
        &'a self,
        user_id: &'a str,
        email_present: bool,
        email: Option<String>,
        email_verified: Option<bool>,
        username: Option<String>,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::update_local_auth_user_profile(
                self,
                user_id,
                email_present,
                email,
                email_verified,
                username,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_local_auth_user_admin_fields<'a>(
        &'a self,
        user_id: &'a str,
        role: Option<String>,
        is_active: Option<bool>,
    ) -> impl Future<Output = Result<Option<StoredUserAuthRecord>, ContractError>> + Send + 'a {
        async move {
            AppState::update_local_auth_user_admin_fields(self, user_id, role, is_active)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn reset_local_auth_user_password_and_revoke_sessions<'a>(
        &'a self,
        user_id: &'a str,
        password_hash: String,
        changed_at: DateTime<Utc>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::reset_local_auth_user_password_and_revoke_sessions(
                self,
                user_id,
                password_hash,
                changed_at,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn delete_local_auth_user<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::delete_local_auth_user(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn rollback_provisional_auth_user_with_wallet<'a>(
        &'a self,
        user_id: &'a str,
        wallet_id: Option<&'a str>,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a {
        async move {
            AppState::rollback_provisional_auth_user_with_wallet(self, user_id, wallet_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- host-local caches -----------------------------------------------

    fn invalidate_auth_context_cache(&self) {
        AppState::invalidate_auth_context_cache(self)
    }

    fn list_user_groups_for_user<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredUserGroup>, ContractError>> + Send + 'a {
        async move {
            AppState::list_user_groups_for_user(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- default-group orchestration -------------------------------------

    fn effective_default_user_group_id<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a {
        async move {
            AppState::effective_default_user_group_id(self)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn include_default_user_group_ids_for_role<'a>(
        &'a self,
        group_ids: &'a [String],
        role: &'a str,
    ) -> impl Future<Output = Result<Vec<String>, ContractError>> + Send + 'a {
        async move {
            AppState::include_default_user_group_ids_for_role(self, group_ids, role)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn set_default_user_group_id<'a>(
        &'a self,
        group_id: Option<&'a str>,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a {
        async move {
            // The config key and its description are this process's, not the
            // family's — which is why the crate asks for the intent.
            match group_id {
                Some(group_id) => AppState::upsert_system_config_json_value(
                    self,
                    crate::constants::DEFAULT_USER_GROUP_CONFIG_KEY,
                    &serde_json::json!(group_id),
                    Some("Default group for self-registered users"),
                )
                .await
                .map(|_| ()),
                None => AppState::delete_system_config_value(
                    self,
                    crate::constants::DEFAULT_USER_GROUP_CONFIG_KEY,
                )
                .await
                .map(|_| ()),
            }
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn add_all_users_to_group<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a {
        async move {
            AppState::add_all_users_to_group(self, group_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- sessions --------------------------------------------------------

    fn list_admin_user_sessions<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Vec<AdminUserSessionView>, ContractError>> + Send + 'a {
        async move {
            let sessions = AppState::list_user_sessions(self, user_id)
                .await
                .map_err(GatewayError::into_contract_error)?;
            Ok(sessions.into_iter().map(admin_user_session_view).collect())
        }
    }

    fn has_user_session<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            Ok(AppState::find_user_session(self, user_id, session_id)
                .await
                .map_err(GatewayError::into_contract_error)?
                .is_some())
        }
    }

    fn revoke_user_session<'a>(
        &'a self,
        user_id: &'a str,
        session_id: &'a str,
        revoked_at: DateTime<Utc>,
        reason: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::revoke_user_session(self, user_id, session_id, revoked_at, reason)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn revoke_all_user_sessions<'a>(
        &'a self,
        user_id: &'a str,
        revoked_at: DateTime<Utc>,
        reason: &'a str,
    ) -> impl Future<Output = Result<u64, ContractError>> + Send + 'a {
        async move {
            AppState::revoke_all_user_sessions(self, user_id, revoked_at, reason)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- wallets ---------------------------------------------------------

    fn find_wallet<'a>(
        &'a self,
        lookup: WalletLookupKey<'a>,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a {
        async move {
            AppState::find_wallet(self, lookup)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn initialize_auth_user_wallet<'a>(
        &'a self,
        user_id: &'a str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a {
        async move {
            AppState::initialize_auth_user_wallet(self, user_id, initial_gift_usd, unlimited)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn initialize_auth_user_wallet_with_outcome<'a>(
        &'a self,
        user_id: &'a str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> impl Future<Output = Result<Option<InitializeAuthWalletOutcome>, ContractError>> + Send + 'a
    {
        async move {
            AppState::initialize_auth_user_wallet_with_outcome(
                self,
                user_id,
                initial_gift_usd,
                unlimited,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_auth_user_wallet_limit_mode<'a>(
        &'a self,
        user_id: &'a str,
        limit_mode: &'a str,
    ) -> impl Future<Output = Result<Option<StoredWalletSnapshot>, ContractError>> + Send + 'a {
        async move {
            AppState::update_auth_user_wallet_limit_mode(self, user_id, limit_mode)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_adjust_wallet_balance<'a>(
        &'a self,
        wallet_id: &'a str,
        amount_usd: f64,
        balance_type: &'a str,
        operator_id: Option<&'a str>,
        description: Option<&'a str>,
        clamp_deduction_to_available_balance: bool,
    ) -> impl Future<
        Output = Result<
            Option<(StoredWalletSnapshot, Option<AdminWalletTransactionRecord>)>,
            ContractError,
        >,
    > + Send
           + 'a {
        async move {
            AppState::admin_adjust_wallet_balance(
                self,
                wallet_id,
                amount_usd,
                balance_type,
                operator_id,
                description,
                clamp_deduction_to_available_balance,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn admin_credit_payment_order<'a>(
        &'a self,
        order_id: &'a str,
        gateway_order_id: Option<&'a str>,
        pay_amount: Option<f64>,
        pay_currency: Option<&'a str>,
        exchange_rate: Option<f64>,
        gateway_response_patch: Option<serde_json::Value>,
        operator_id: Option<&'a str>,
    ) -> impl Future<Output = Result<AdminCreditPaymentOrderOutcome, ContractError>> + Send + 'a
    {
        async move {
            let outcome = AppState::admin_credit_payment_order(
                self,
                order_id,
                gateway_order_id,
                pay_amount,
                pay_currency,
                exchange_rate,
                gateway_response_patch,
                operator_id,
            )
            .await
            .map_err(GatewayError::into_contract_error)?;
            Ok(match outcome {
                crate::AdminWalletMutationOutcome::Applied((order, credited)) => {
                    AdminCreditPaymentOrderOutcome::Applied(order, credited)
                }
                crate::AdminWalletMutationOutcome::NotFound => {
                    AdminCreditPaymentOrderOutcome::NotFound
                }
                crate::AdminWalletMutationOutcome::Invalid(detail) => {
                    AdminCreditPaymentOrderOutcome::Invalid(detail)
                }
                crate::AdminWalletMutationOutcome::Unavailable => {
                    AdminCreditPaymentOrderOutcome::Unavailable
                }
            })
        }
    }

    // --- API keys --------------------------------------------------------

    fn create_user_api_key<'a>(
        &'a self,
        record: CreateUserApiKeyRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, ContractError>> + Send + 'a
    {
        async move {
            AppState::create_user_api_key(self, record)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- system config ---------------------------------------------------

    fn read_system_config_json_value<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a {
        async move {
            AppState::read_system_config_json_value(self, key)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- secrets ---------------------------------------------------------

    fn secret_key_ring(&self) -> &dyn SecretKeyRing {
        self
    }

    fn decrypt_or_migrate_auth_api_key_secret<'a>(
        &'a self,
        record: &'a StoredAuthApiKeyExportRecord,
    ) -> impl Future<Output = Result<String, ContractError>> + Send + 'a {
        async move {
            crate::handlers::shared::decrypt_or_migrate_auth_api_key_secret(self, record)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- audit -----------------------------------------------------------

    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body> {
        crate::handlers::shared::attach_admin_audit_response(
            response,
            event_name,
            action,
            target_type,
            target_id,
        )
    }
}

/// Narrow a runtime session view to the fields the admin session list renders.
fn admin_user_session_view(session: crate::GatewayUserSessionView) -> AdminUserSessionView {
    AdminUserSessionView {
        id: session.id,
        device_label: session.device_label,
        ip_address: session.ip_address,
        last_seen_at: session.last_seen_at,
        revoked_at: session.revoked_at,
        revoke_reason: session.revoke_reason,
        created_at: session.created_at,
        updated_at: session.updated_at,
    }
}
