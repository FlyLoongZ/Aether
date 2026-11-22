//! The referral half of registration: the invite code, the reward config, the
//! atomic account+relationship insert, and the "join the default group" step.
//!
//! The port is `AdminDataAccess::data()` — the public families' `state.data()` lane, not
//! the admin host's named operations; the exception is the error projection.
//! `DataLayerError::InvalidInput` is a deliberate domain answer with a whitelisted
//! sentence, so [`referral_data_error`] answers 400 (409 for "state moved") or a 500
//! without the message; `data_layer_error` would make a bad invite code a 500.
//!
//! [`assign_default_group_to_self_registered_user`] composes
//! `UsersHost::effective_default_user_group_id`, one `data().add_user_to_group`
//! write and `UsersHost::invalidate_auth_context_cache`, in that order so the cache
//! drop happens exactly when the row changed.

use aether_contracts::ContractError;
use aether_data_contracts::DataLayerError;
use aether_gateway_data::state::LocalAuthRegistration;
use axum::http::StatusCode;
use tracing::warn;

use crate::host::PublicAuthHost;

const REFERRAL_INVALID_INPUT_FALLBACK: &str = "返利请求无效";

/// The system-config key that turns the referral subsystem on.
///
/// The app side spells the same literal. It is stored vocabulary both sides read,
/// so the store pins the two strings, not a re-export.
const REFERRAL_ENABLED_CONFIG_KEY: &str = "referral_enabled";

fn safe_referral_invalid_input_detail(detail: &str) -> &'static str {
    // These messages are deliberate domain-level validation responses. Any
    // future adapter/storage detail must stay server-side instead of becoming
    // an oracle for database state or schema information.
    match detail {
        "邀请码无效" => "邀请码无效",
        "不能使用自己的邀请码注册" => "不能使用自己的邀请码注册",
        "仅失败返利可以补发" => "仅失败返利可以补发",
        "返利金额无效，无法补发" => "返利金额无效，无法补发",
        "仅待发或失败返利可以作废" => "仅待发或失败返利可以作废",
        "返利状态已变化，请刷新后重试" => "返利状态已变化，请刷新后重试",
        "邮箱验证返利必须启用注册邮箱验证" | "邮箱验证返利必须同时启用注册邮箱验证" => {
            "邮箱验证返利必须同时启用注册邮箱验证"
        }
        _ => REFERRAL_INVALID_INPUT_FALLBACK,
    }
}

/// The referral subsystem's error projection; see the module docs.
pub(crate) fn referral_data_error(err: DataLayerError) -> ContractError {
    match err {
        DataLayerError::InvalidInput(detail) => {
            let safe_detail = safe_referral_invalid_input_detail(&detail);
            if safe_detail == REFERRAL_INVALID_INPUT_FALLBACK {
                warn!(
                    event_name = "referral_invalid_input_hidden",
                    error_length = detail.len(),
                    "referral data-layer validation detail hidden from client"
                );
            }
            ContractError::Client {
                status: if safe_detail == "返利状态已变化，请刷新后重试" {
                    StatusCode::CONFLICT.as_u16()
                } else {
                    StatusCode::BAD_REQUEST.as_u16()
                },
                message: safe_detail.to_string(),
            }
        }
        other => ContractError::Internal(other.to_string()),
    }
}

/// Whether this process has the referral data backend wired up.
///
/// `false` selects the non-atomic registration path, so this is a capability
/// question, not a preference.
pub(crate) fn has_referral_data_backend<H>(state: &H) -> bool
where
    H: PublicAuthHost,
{
    state.data().has_referral_data_backend()
}

/// Reject an invite code the store refuses.
pub(crate) async fn validate_referral_invite_code<H>(
    state: &H,
    code: Option<&str>,
) -> Result<(), ContractError>
where
    H: PublicAuthHost,
{
    state
        .data()
        .validate_referral_invite_code(code)
        .await
        .map_err(referral_data_error)
}

/// The five config keys parsed into the reward rules, or `None` when disabled.
pub(crate) async fn referral_reward_config<H>(
    state: &H,
) -> Result<Option<aether_data_contracts::repository::referrals::ReferralRewardConfig>, ContractError>
where
    H: PublicAuthHost,
{
    let mut values = serde_json::Map::new();
    for key in [
        REFERRAL_ENABLED_CONFIG_KEY,
        "referral_reward_mode",
        "referral_recharge_percent",
        "referral_headcount_amount_usd",
        "referral_headcount_trigger",
    ] {
        if let Some(value) = state.read_system_config_json_value(key).await? {
            values.insert(key.to_string(), value);
        }
    }
    Ok(aether_data_contracts::repository::referrals::parse_referral_reward_config(&values))
}

/// Create the account and its invite relationship in one transaction.
///
/// `unlimited` is forced to `false` here, as the app's wrapper did: a
/// self-registered account is never unlimited, whatever the caller passed.
pub(crate) async fn register_local_auth_user_with_referral<H>(
    state: &H,
    input: LocalAuthRegistration<'_>,
) -> Result<
    Option<(
        aether_data_contracts::repository::users::StoredUserAuthRecord,
        aether_data_contracts::repository::wallet::StoredWalletSnapshot,
        bool,
    )>,
    ContractError,
>
where
    H: PublicAuthHost,
{
    state
        .data()
        .register_local_auth_user_with_referral(LocalAuthRegistration {
            unlimited: false,
            ..input
        })
        .await
        .map_err(referral_data_error)
}

/// Pay out the rewards a fresh registration owes.
/// Best-effort by contract: the account and the relationship are already committed, so
/// a failure is logged and recovered by maintenance, not rolled back.
pub(crate) async fn settle_registration_referral_reward<H>(
    state: &H,
    user_id: &str,
) -> Result<(), ContractError>
where
    H: PublicAuthHost,
{
    state
        .data()
        .settle_registration_referral_rewards(user_id)
        .await
        .map_err(|error| ContractError::Internal(error.to_string()))?;
    Ok(())
}

/// Record that the user accepted a privacy-policy version.
pub(crate) async fn record_user_privacy_policy_acceptance<H>(
    state: &H,
    user_id: &str,
    version: &str,
) -> Result<bool, ContractError>
where
    H: PublicAuthHost,
{
    state
        .data()
        .record_user_privacy_policy_acceptance(user_id, version)
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))
}

/// Put a self-registered account into the configured default group.
/// A configured-but-missing group is an error rather than a silent skip: that is
/// `effective_default_user_group_id`'s decision, inherited unchanged.
pub(crate) async fn assign_default_group_to_self_registered_user<H>(
    state: &H,
    user_id: &str,
) -> Result<(), ContractError>
where
    H: PublicAuthHost,
{
    let group_id = state.effective_default_user_group_id().await?;
    let Some(group_id) = group_id else {
        return Ok(());
    };
    let added = state
        .data()
        .add_user_to_group(&group_id, user_id)
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))?;
    if added {
        state.invalidate_auth_context_cache();
    }
    if !added {
        return Err(ContractError::Internal(format!(
            "failed to add user {user_id} to default group {group_id}"
        )));
    }
    Ok(())
}
