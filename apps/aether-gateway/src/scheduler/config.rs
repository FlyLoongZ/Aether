//! Scheduler ordering configuration.
//!
//! The pure mapping lives in `aether_scheduler_core::order`; what remains here is
//! the part that reads the system-default routing group out of `AppState`.

use aether_data_contracts::repository::routing_profiles::RoutingGroupLookupKey;
use aether_routing_core::RoutingDefaultPolicy;
use tracing::warn;

use crate::{AppState, GatewayError};

pub(crate) use aether_scheduler_core::{SchedulerOrderingConfig, SchedulerSchedulingMode};

// The tests below construct policies directly, so they need the routing and
// scheduling types that the implementation no longer names.
#[cfg(test)]
use aether_routing_core::{ResolvedRoutingPolicy, DEFAULT_STICKY_KEY_ATTEMPTS};
#[cfg(test)]
use aether_scheduler_core::SchedulerPriorityMode;

/// 只服务于 `mod tests` 的夹具构造；生产构建里不该存在。
#[cfg(test)]
fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
        .expect("test fixture epoch seconds should be a valid instant")
}

/// Ordering config from the enabled system-default routing group, if any.
pub(crate) async fn read_system_default_routing_ordering_config(
    state: &AppState,
) -> Result<Option<SchedulerOrderingConfig>, GatewayError> {
    let Some(group) = state
        .find_routing_group(RoutingGroupLookupKey::SystemDefault)
        .await?
        .filter(|group| group.enabled)
    else {
        return Ok(None);
    };
    let default_policy = match group.config_json.get("default_policy") {
        None | Some(serde_json::Value::Null) => RoutingDefaultPolicy::default(),
        Some(value) => match serde_json::from_value::<RoutingDefaultPolicy>(value.clone()) {
            Ok(policy) => policy,
            Err(error) => {
                warn!(
                    event_name = "scheduler_system_default_routing_policy_invalid",
                    log_type = "event",
                    group_id = %group.id,
                    error = %error,
                    "system default routing group has an invalid default_policy; ignoring it"
                );
                return Ok(None);
            }
        },
    };
    Ok(Some(SchedulerOrderingConfig::from_routing_default_policy(
        &default_policy,
    )))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aether_data_contracts::repository::routing_profiles::{
        CreateRoutingGroupRecord, RoutingGroupLookupKey, RoutingGroupReadRepository,
        RoutingGroupWriteRepository,
    };
    use aether_data_memory::routing_profiles::InMemoryRoutingGroupRepository;
    use serde_json::json;

    use super::*;
    use crate::data::GatewayDataState;

    #[test]
    fn legacy_resolved_key_snapshot_uses_provider_ordering() {
        let snapshot: ResolvedRoutingPolicy = serde_json::from_value(json!({
            "group_id": "legacy-group",
            "selection_source": "system_default",
            "requested_model": "model-a",
            "resolved_model": "model-a",
            "priority_mode": "provider",
            "scheduling_mode": "fixed_order",
            "keep_priority_on_conversion": true,
            "sticky_key_attempts": 4,
            "ranking_overlay": { "key_priority_overrides": { "key-a": 2 } },
            "mutation_plan": { "body_patch": [], "header_patch": [] }
        }))
        .expect("legacy snapshots must remain readable");

        let ordering = SchedulerOrderingConfig::from_routing_policy(&snapshot);
        assert_eq!(ordering.priority_mode, SchedulerPriorityMode::Provider);
        assert_eq!(
            ordering.scheduling_mode,
            SchedulerSchedulingMode::FixedOrder
        );
        assert!(ordering.keep_priority_on_conversion);
        assert_eq!(ordering.sticky_key_attempts, 4);
        assert_eq!(snapshot.ranking_overlay.key_priority_overrides["key-a"], 2);
    }

    async fn create_system_default(
        repository: &InMemoryRoutingGroupRepository,
        enabled: bool,
        config_json: serde_json::Value,
    ) {
        repository
            .create_routing_group(CreateRoutingGroupRecord {
                id: "system-default".to_string(),
                name: "system-default".to_string(),
                description: None,
                enabled,
                is_system_default: true,
                sort_order: 0,
                config_json,
                version: 1,
                created_at: ts(1),
                updated_at: ts(1),
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn legacy_system_default_routing_group_uses_provider_ordering() {
        let repository = Arc::new(InMemoryRoutingGroupRepository::default());
        create_system_default(
            &repository,
            true,
            json!({
                "default_policy": {
                    "priority_mode": "provider",
                    "scheduling_mode": "fixed_order",
                    "keep_priority_on_conversion": false
                }
            }),
        )
        .await;
        let state = AppState::new().unwrap().with_data_state_for_tests(
            GatewayDataState::disabled().with_routing_group_repository_for_tests(repository),
        );

        let config = read_system_default_routing_ordering_config(&state)
            .await
            .unwrap()
            .unwrap();

        assert_eq!(config.priority_mode, SchedulerPriorityMode::Provider);
        assert_eq!(config.scheduling_mode, SchedulerSchedulingMode::FixedOrder);
        assert!(!config.keep_priority_on_conversion);
    }

    #[tokio::test]
    async fn missing_default_policy_in_system_default_group_uses_routing_defaults() {
        let repository = Arc::new(InMemoryRoutingGroupRepository::default());
        create_system_default(&repository, true, json!({})).await;
        let state = AppState::new().unwrap().with_data_state_for_tests(
            GatewayDataState::disabled().with_routing_group_repository_for_tests(repository),
        );

        let config = read_system_default_routing_ordering_config(&state)
            .await
            .unwrap()
            .unwrap();

        assert_eq!(config, SchedulerOrderingConfig::default());
    }

    #[tokio::test]
    async fn disabled_or_missing_system_default_group_uses_routing_defaults() {
        let repository = Arc::new(InMemoryRoutingGroupRepository::default());
        create_system_default(
            &repository,
            false,
            json!({"default_policy": {"scheduling_mode": "fixed_order"}}),
        )
        .await;
        let with_disabled_group = AppState::new().unwrap().with_data_state_for_tests(
            GatewayDataState::disabled().with_routing_group_repository_for_tests(repository),
        );
        let without_repository = AppState::new()
            .unwrap()
            .with_data_state_for_tests(GatewayDataState::disabled());

        for state in [with_disabled_group, without_repository] {
            let config = read_system_default_routing_ordering_config(&state)
                .await
                .unwrap();
            assert!(config.is_none());
        }
    }

    #[tokio::test]
    async fn bootstrap_creates_system_default_group_from_routing_defaults_once() {
        let repository = Arc::new(InMemoryRoutingGroupRepository::default());
        let state = AppState::new().unwrap().with_data_state_for_tests(
            GatewayDataState::disabled()
                .with_routing_group_repository_for_tests(repository.clone()),
        );

        let created = state
            .ensure_system_default_routing_group_inner()
            .await
            .unwrap()
            .expect("first bootstrap should create the system default group");
        assert!(created.enabled);
        assert!(created.is_system_default);
        assert_eq!(
            created.config_json["default_policy"],
            json!({
                "priority_mode": "provider",
                "scheduling_mode": "cache_affinity",
                "keep_priority_on_conversion": false,
                "sticky_key_attempts": DEFAULT_STICKY_KEY_ATTEMPTS,
                "max_transfer_count": 0,
                "max_transfer_timeout_seconds": 0,
                "failover_rules": {
                    "success_failover_patterns": [],
                    "error_stop_patterns": []
                }
            })
        );

        let second = state
            .ensure_system_default_routing_group_inner()
            .await
            .unwrap();
        assert!(second.is_none(), "bootstrap must be idempotent");
        assert_eq!(
            repository
                .find_routing_group(RoutingGroupLookupKey::SystemDefault)
                .await
                .unwrap()
                .map(|group| group.id),
            Some(created.id)
        );

        let config = read_system_default_routing_ordering_config(&state)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(config, SchedulerOrderingConfig::default());
    }

    #[tokio::test]
    async fn bootstrap_does_not_migrate_legacy_scheduler_keys() {
        let repository = Arc::new(InMemoryRoutingGroupRepository::default());
        let state = AppState::new().unwrap().with_data_state_for_tests(
            GatewayDataState::disabled()
                .with_system_config_values_for_tests([
                    ("provider_priority_mode".to_string(), json!("global_key")),
                    ("scheduling_mode".to_string(), json!("load_balance")),
                    ("keep_priority_on_conversion".to_string(), json!(true)),
                ])
                .with_routing_group_repository_for_tests(repository),
        );

        let created = state
            .ensure_system_default_routing_group_inner()
            .await
            .unwrap()
            .expect("bootstrap should create the strategy");
        assert_eq!(
            created.config_json["default_policy"],
            json!({
                "priority_mode": "provider",
                "scheduling_mode": "cache_affinity",
                "keep_priority_on_conversion": false,
                "sticky_key_attempts": DEFAULT_STICKY_KEY_ATTEMPTS,
                "max_transfer_count": 0,
                "max_transfer_timeout_seconds": 0,
                "failover_rules": {
                    "success_failover_patterns": [],
                    "error_stop_patterns": []
                }
            })
        );
    }
}
