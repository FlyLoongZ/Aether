//! Registration support: recording privacy-policy
//! acceptance and joining the configured default user group.
//!
//! [`assign_default_group_to_self_registered_user`] composes
//! `UsersHost::effective_default_user_group_id`, one `data().add_user_to_group`
//! write and `UsersHost::invalidate_auth_context_cache`, in that order so the cache
//! drop happens exactly when the row changed.

use aether_contracts::ContractError;

use crate::host::PublicAuthHost;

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
