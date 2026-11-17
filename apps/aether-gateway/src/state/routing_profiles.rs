use aether_data_contracts::repository::routing_profiles::{
    CreateRoutingGroupRecord, RoutingGroupLookupKey, RoutingGroupReadRepository,
    StoredRoutingGroup, UpdateRoutingGroupRecord,
};
use aether_routing_core::{RoutingDefaultPolicy, RoutingGroupConfig};
use aether_scheduler_core::SchedulerOrderingConfig;
use std::sync::Arc;
use tracing::warn;

use super::{AppState, GatewayError};

const BOOTSTRAP_SYSTEM_DEFAULT_ROUTING_GROUP_NAME: &str = "system-default";

impl AppState {
    /// Make sure an enabled system-default routing group exists.
    ///
    /// When none exists, one is created from the routing defaults.
    /// Returns the created group, or `None` when nothing had to be created (no
    /// routing storage, no writer, or a system default already exists).
    pub async fn ensure_system_default_routing_group(
        &self,
    ) -> Result<Option<StoredRoutingGroup>, std::io::Error> {
        self.ensure_system_default_routing_group_inner()
            .await
            .map_err(|err| std::io::Error::other(format!("{err:?}")))
    }

    pub(crate) async fn ensure_system_default_routing_group_inner(
        &self,
    ) -> Result<Option<StoredRoutingGroup>, GatewayError> {
        if !self.has_routing_group_data_reader() {
            return Ok(None);
        }
        if self
            .find_routing_group(RoutingGroupLookupKey::SystemDefault)
            .await?
            .is_some()
        {
            return Ok(None);
        }
        if !self.has_routing_group_data_writer() {
            warn!(
                event_name = "routing_system_default_bootstrap_skipped",
                log_type = "event",
                "no system default routing group exists and routing storage is read-only; scheduler uses routing defaults"
            );
            return Ok(None);
        }

        let config = RoutingGroupConfig::default();
        let config_json = serde_json::to_value(config)
            .map_err(|err| GatewayError::Internal(format!("serialize routing config: {err}")))?;

        let name = if self
            .find_routing_group(RoutingGroupLookupKey::Name(
                BOOTSTRAP_SYSTEM_DEFAULT_ROUTING_GROUP_NAME,
            ))
            .await?
            .is_some()
        {
            format!(
                "{BOOTSTRAP_SYSTEM_DEFAULT_ROUTING_GROUP_NAME}-{}",
                &uuid::Uuid::new_v4().simple().to_string()[..8]
            )
        } else {
            BOOTSTRAP_SYSTEM_DEFAULT_ROUTING_GROUP_NAME.to_string()
        };
        // 三个字段共用一个 `now`：创建时它们语义上是同一个时刻，分开取会差几微秒。
        let now = chrono::Utc::now();
        self.create_routing_group(CreateRoutingGroupRecord {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            description: Some("系统默认调度策略".to_string()),
            enabled: true,
            is_system_default: true,
            sort_order: 0,
            config_json,
            version: 1,
            created_at: now,
            updated_at: now,
        })
        .await
    }

    pub(crate) fn has_routing_group_data_reader(&self) -> bool {
        self.data.has_routing_group_reader()
    }

    pub(crate) fn has_routing_group_data_writer(&self) -> bool {
        self.data.has_routing_group_writer()
    }

    pub(crate) fn routing_group_read_repository(
        &self,
    ) -> Option<Arc<dyn RoutingGroupReadRepository>> {
        self.data.routing_group_read_repository()
    }

    pub(crate) async fn find_routing_group(
        &self,
        lookup: RoutingGroupLookupKey<'_>,
    ) -> Result<Option<StoredRoutingGroup>, GatewayError> {
        self.data
            .find_routing_group(lookup)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn create_routing_group(
        &self,
        record: CreateRoutingGroupRecord,
    ) -> Result<Option<StoredRoutingGroup>, GatewayError> {
        let created = self
            .data
            .create_routing_group(record)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if created.is_some() {
            self.invalidate_provider_routing_caches();
        }
        Ok(created)
    }

    pub(crate) async fn update_routing_group(
        &self,
        id: &str,
        patch: UpdateRoutingGroupRecord,
    ) -> Result<Option<StoredRoutingGroup>, GatewayError> {
        let updated = self
            .data
            .update_routing_group(id, patch)
            .await
            .map_err(|err| match err {
                aether_data_contracts::DataLayerError::InvalidInput(ref message)
                    if message == "routing_group_version_conflict" =>
                {
                    GatewayError::Client {
                        status: axum::http::StatusCode::CONFLICT,
                        message: "策略分组已被修改，请刷新后重试".to_string(),
                    }
                }
                _ => GatewayError::Internal(err.to_string()),
            })?;
        if updated.is_some() {
            self.invalidate_provider_routing_caches();
        }
        Ok(updated)
    }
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
mod ordering_config_tests {
    use std::sync::Arc;

    use aether_data_contracts::repository::routing_profiles::{
        CreateRoutingGroupRecord, RoutingGroupLookupKey, RoutingGroupReadRepository,
        RoutingGroupWriteRepository,
    };
    use aether_data_memory::routing_profiles::InMemoryRoutingGroupRepository;
    use serde_json::json;

    use super::*;
    use aether_gateway_data::GatewayDataState;
    use aether_routing_core::{ResolvedRoutingPolicy, DEFAULT_STICKY_KEY_ATTEMPTS};
    use aether_scheduler_core::{SchedulerPriorityMode, SchedulerSchedulingMode};

    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
            .expect("test fixture epoch seconds should be a valid instant")
    }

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
