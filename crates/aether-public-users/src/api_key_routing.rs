use std::collections::BTreeMap;

use aether_data_contracts::repository::routing_profiles::RoutingGroupLookupKey;
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Map, Value};

use aether_domain_users::host::data_layer_error;
use aether_gateway_data::routing_selection::routing_group_is_user_visible;
use aether_gateway_handler_support::normalize::normalize_feature_settings;
use aether_public_auth::build_auth_error_response;

use crate::host::PublicUsersHost;

const ROUTING_GROUP_ID: &str = "routing_group_id";

pub(super) fn deserialize_routing_group_patch<'de, D>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Some)
}

pub(super) fn api_key_routing_group_id(settings: Option<&Value>) -> Option<&str> {
    settings
        .and_then(|value| value.get(ROUTING_GROUP_ID))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub async fn validate_routing_group_patch<H>(
    state: &H,
    current: Option<&Value>,
    requested: Option<Option<String>>,
) -> Result<Option<Option<String>>, crate::ApiError>
where
    H: PublicUsersHost,
{
    let Some(Some(requested)) = requested else {
        return Ok(requested);
    };
    let id = requested.trim();
    if id.is_empty() || id.len() > 128 {
        return Err(build_auth_error_response(
            StatusCode::BAD_REQUEST,
            "routing_group_id 必须是有效的策略分组 ID；跟随默认请传 null",
            false,
        )
        .into());
    }
    // A group can become hidden or disabled after selection. An unrelated edit
    // (including a form resubmitting its unchanged selection) must remain valid.
    if api_key_routing_group_id(current) == Some(id) {
        return Ok(Some(Some(id.to_string())));
    }
    if !state.data().has_routing_group_reader() {
        return Err(build_auth_error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "策略分组目录暂不可用",
            false,
        )
        .into());
    }
    let group = state
        .data()
        .find_routing_group(RoutingGroupLookupKey::Id(id))
        .await
        .map_err(data_layer_error)
        .map_err(|error| {
            build_auth_error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("user API key routing group lookup failed: {error:?}"),
                false,
            )
        })?;
    if !group
        .as_ref()
        .is_some_and(|group| group.enabled && routing_group_is_user_visible(group))
    {
        return Err(build_auth_error_response(
            StatusCode::BAD_REQUEST,
            "所选策略分组不存在或当前不可选",
            false,
        )
        .into());
    }
    Ok(Some(Some(id.to_string())))
}

/// Compose the initial create record. Existing-key updates must use the atomic
/// repository routing selection patch instead of merging a pre-read snapshot.
pub fn merge_api_key_feature_settings(
    current: Option<&Value>,
    incoming: Option<Option<Value>>,
    routing_group_patch: Option<Option<String>>,
) -> Result<Option<Option<Value>>, String> {
    if incoming.is_none() && routing_group_patch.is_none() {
        return Ok(None);
    }
    let mut settings = normalize_feature_settings(incoming.unwrap_or_else(|| current.cloned()))?
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    settings.remove(ROUTING_GROUP_ID);
    settings.remove("routing_group_name");
    let group_id = routing_group_patch
        .unwrap_or_else(|| api_key_routing_group_id(current).map(ToOwned::to_owned));
    if let Some(group_id) = group_id {
        settings.insert(ROUTING_GROUP_ID.to_string(), Value::String(group_id));
    }
    Ok(Some(
        (!settings.is_empty()).then_some(Value::Object(settings)),
    ))
}

pub fn normalize_api_key_feature_settings_patch(
    value: Option<Option<Value>>,
) -> Result<Option<Option<Value>>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Some(Value::Object(mut settings)) = normalize_feature_settings(value)? else {
        return Ok(Some(None));
    };
    settings.remove(ROUTING_GROUP_ID);
    settings.remove("routing_group_name");
    Ok(Some(
        (!settings.is_empty()).then_some(Value::Object(settings)),
    ))
}

pub async fn routing_group_names<H>(state: &H, needed: bool) -> BTreeMap<String, String>
where
    H: PublicUsersHost,
{
    if !needed || !state.data().has_routing_group_reader() {
        return BTreeMap::new();
    }
    match state
        .data()
        .list_routing_groups()
        .await
        .map_err(data_layer_error)
    {
        Ok(groups) => groups
            .into_iter()
            .map(|group| (group.id, group.name))
            .collect(),
        Err(error) => {
            tracing::warn!(?error, "API key routing group names unavailable");
            BTreeMap::new()
        }
    }
}

pub fn routing_group_payload_fields(
    settings: Option<&Value>,
    names: &BTreeMap<String, String>,
) -> Map<String, Value> {
    let id = api_key_routing_group_id(settings);
    Map::from_iter([
        (ROUTING_GROUP_ID.to_string(), serde_json::json!(id)),
        (
            "routing_group_name".to_string(),
            serde_json::json!(id.and_then(|id| names.get(id))),
        ),
    ])
}
