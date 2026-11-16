//! The `user_group_id` scope shared by the stats, usage and leaderboard routes.
//!
//! This used to be `handlers/admin/observability/mod.rs`'s free functions plus
//! `AppState::resolve_usage_user_group_member_ids`. Both only ever read
//! `GatewayDataState`, so both live here now and the trait never learns their
//! names: `resolve_usage_user_group_member_ids` had exactly one caller (this
//! family) and its body was three data calls and a filter chain.

use aether_admin_api::AdminAppState;
use aether_contracts::handler_values::query_param_value;
use aether_contracts::ContractError;
use aether_data_contracts::repository::users::StoredUserSummary;

use crate::host::ObservabilityHost;

/// Resolve the `user_group_id` query parameter into the user ids it scopes to.
///
/// `Ok(Ok(None))` means "not scoped"; `Ok(Err(detail))` is a client error the
/// caller turns into a 400; the outer error is the data layer talking.
pub async fn resolve_usage_user_group_scope<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    query: Option<&str>,
    include_inactive: bool,
    exclude_admin: bool,
) -> Result<Result<Option<Vec<String>>, String>, ContractError> {
    let group_id = query_param_value(query, "user_group_id");
    let Some(group_id) = group_id else {
        return Ok(Ok(None));
    };
    if query_param_value(query, "user_id").is_some() {
        return Ok(Err(
            "user_id and user_group_id cannot be used together".to_string()
        ));
    }
    if !state.data().has_user_reader() {
        return Ok(Err("user group data is unavailable".to_string()));
    }

    if group_id == UNGROUPED_USAGE_ID {
        let ids = ungrouped_usage_users(state)
            .await?
            .into_iter()
            .filter(|user| include_inactive || user.is_active)
            .filter(|user| !exclude_admin || !user.role.eq_ignore_ascii_case("admin"))
            .map(|user| user.id)
            .collect();
        return Ok(Ok(Some(ids)));
    }
    match resolve_usage_user_group_member_ids(state, &group_id, include_inactive, exclude_admin)
        .await?
    {
        Some(user_ids) => Ok(Ok(Some(user_ids))),
        None => Ok(Err("user_group_id does not exist".to_string())),
    }
}

/// The member ids of one user group, filtered by the request's flags.
///
/// `None` when the group does not exist, which the scope resolver reports as a
/// client error rather than an empty scope.
pub async fn resolve_usage_user_group_member_ids<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    group_id: &str,
    include_inactive: bool,
    exclude_admin: bool,
) -> Result<Option<Vec<String>>, ContractError> {
    if state
        .data()
        .find_user_group_by_id(group_id)
        .await
        .map_err(crate::data_layer_error)?
        .is_none()
    {
        return Ok(None);
    }

    let mut user_ids = state
        .data()
        .list_user_group_members(group_id)
        .await
        .map_err(crate::data_layer_error)?
        .into_iter()
        .filter(|member| !member.is_deleted)
        .filter(|member| include_inactive || member.is_active)
        .filter(|member| !exclude_admin || !member.role.eq_ignore_ascii_case("admin"))
        .map(|member| member.user_id)
        .collect::<Vec<_>>();
    user_ids.sort();
    user_ids.dedup();
    Ok(Some(user_ids))
}

/// Reserved statistics-only scope; never a permission group.
pub const UNGROUPED_USAGE_ID: &str = "__ungrouped__";

pub async fn ungrouped_usage_users<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<Vec<StoredUserSummary>, ContractError> {
    use aether_data_contracts::repository::users::UserExportListQuery;
    let mut users = Vec::new();
    let mut skip = 0;
    loop {
        let page = state
            .data()
            .list_export_users_page(&UserExportListQuery {
                skip,
                limit: 500,
                ..Default::default()
            })
            .await
            .map_err(crate::data_layer_error)?;
        let count = page.len();
        if count == 0 {
            break;
        }
        let ids = page.into_iter().map(|user| user.id).collect::<Vec<_>>();
        let grouped = state
            .data()
            .list_user_group_memberships_by_user_ids(&ids)
            .await
            .map_err(crate::data_layer_error)?
            .into_iter()
            .map(|membership| membership.user_id)
            .collect::<std::collections::BTreeSet<_>>();
        let ids = ids
            .into_iter()
            .filter(|id| !grouped.contains(id))
            .collect::<Vec<_>>();
        users.extend(
            state
                .data()
                .list_users_by_ids(&ids)
                .await
                .map_err(crate::data_layer_error)?
                .into_iter()
                .filter(|user| !user.is_deleted),
        );
        skip += count;
        if count < 500 {
            break;
        }
    }
    Ok(users)
}

/// Current group provider policy, resolved to the provider-name dimension used by usage rollups.
/// None is unrestricted; Some(empty) deliberately matches no usage.
pub async fn usage_group_provider_names<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    group: &aether_data_contracts::repository::users::StoredUserGroup,
) -> Result<Option<Vec<String>>, ContractError> {
    if matches!(
        group.allowed_providers_mode.as_str(),
        "unrestricted" | "inherit"
    ) {
        return Ok(None);
    }
    if group.allowed_providers_mode != "specific" {
        return Ok(Some(Vec::new()));
    }
    let allowed = group.allowed_providers.as_deref().unwrap_or_default();
    let providers = state.list_provider_catalog_providers(false).await?;
    let mut names = providers
        .into_iter()
        .filter(|provider| {
            allowed.iter().any(|value| {
                let value = value.trim();
                value.eq_ignore_ascii_case(&provider.id)
                    || value.eq_ignore_ascii_case(&provider.name)
                    || value.eq_ignore_ascii_case(&provider.provider_type)
            })
        })
        .map(|provider| provider.name)
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    Ok(Some(names))
}

pub async fn resolve_usage_group_provider_names<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    query: Option<&str>,
) -> Result<Option<Vec<String>>, ContractError> {
    let Some(id) = query_param_value(query, "user_group_id") else {
        return Ok(None);
    };
    if id == UNGROUPED_USAGE_ID {
        return Ok(None);
    }
    let Some(group) = state
        .data()
        .find_user_group_by_id(&id)
        .await
        .map_err(crate::data_layer_error)?
    else {
        return Ok(Some(Vec::new()));
    };
    usage_group_provider_names(state, &group).await
}
