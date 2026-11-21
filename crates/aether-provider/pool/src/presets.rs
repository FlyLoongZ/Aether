use std::collections::BTreeSet;

use aether_pool_core::PoolSchedulingPreset;
use aether_provider_pool_policy::presets::{
    build_admin_pool_scheduling_presets_payload as build_admin_pool_scheduling_presets_payload_for,
    provider_pool_preset_mutex_group, provider_pool_preset_supported,
    AdminPoolSchedulingPresetProvider,
};
use serde_json::Value;

use crate::provider::ProviderPoolAdapter;
use crate::service::ProviderPoolService;

pub fn normalize_provider_scheduling_presets(
    adapter: &dyn ProviderPoolAdapter,
    scheduling_presets: &[PoolSchedulingPreset],
) -> Vec<PoolSchedulingPreset> {
    let mut entries = Vec::<(usize, PoolSchedulingPreset)>::new();
    let mut seen = BTreeSet::new();

    for (index, item) in scheduling_presets.iter().enumerate() {
        let preset = item.preset.trim().to_ascii_lowercase();
        if preset.is_empty() || !seen.insert(preset.clone()) {
            continue;
        }
        if !provider_pool_adapter_supports_preset(adapter, &preset) {
            continue;
        }
        entries.push((
            index,
            PoolSchedulingPreset {
                preset,
                enabled: item.enabled,
                mode: item.mode.clone(),
            },
        ));
    }

    if !entries.is_empty() {
        for preset in adapter.default_scheduling_presets() {
            let preset_name = preset.preset.trim().to_ascii_lowercase();
            if preset_name.is_empty() || seen.contains(&preset_name) {
                continue;
            }
            if !provider_pool_adapter_supports_preset(adapter, &preset_name) {
                continue;
            }
            seen.insert(preset_name.clone());
            entries.push((
                entries.len(),
                PoolSchedulingPreset {
                    preset: preset_name,
                    enabled: preset.enabled,
                    mode: preset.mode,
                },
            ));
        }
    }

    let mut distribution_mode = None::<(usize, PoolSchedulingPreset)>;
    let mut strategy_presets = Vec::<(usize, PoolSchedulingPreset)>::new();

    for (index, preset) in entries {
        if !preset.enabled {
            continue;
        }
        if let Some(mutex_group) = provider_pool_preset_mutex_group(&preset.preset) {
            if mutex_group == "distribution_mode"
                && distribution_mode
                    .as_ref()
                    .is_none_or(|current| index < current.0)
            {
                distribution_mode = Some((index, preset));
            }
        } else {
            strategy_presets.push((index, preset));
        }
    }

    let mut normalized = Vec::new();
    if let Some((_, preset)) = distribution_mode.filter(|(_, preset)| preset.preset != "lru") {
        normalized.push(preset);
    }

    strategy_presets.sort_by_key(|left| left.0);
    normalized.extend(strategy_presets.into_iter().map(|(_, preset)| preset));
    normalized
}

/// The adapter facts the pure preset payload renders.
///
/// The policy crate owns the payload rules; this is the request-path side of
/// that boundary: provider types, capabilities and default-enabled presets come
/// from the builtin adapter registry.
pub fn provider_pool_scheduling_preset_providers() -> Vec<AdminPoolSchedulingPresetProvider> {
    let service = ProviderPoolService::with_builtin_adapters();
    service
        .provider_types()
        .map(|provider_type| {
            let adapter = service.adapter(provider_type);
            let capabilities = adapter.capabilities();
            AdminPoolSchedulingPresetProvider::new(provider_type)
                .with_capabilities(capabilities.plan_tier, capabilities.quota_reset)
                .with_default_enabled_presets(
                    adapter
                        .default_scheduling_presets()
                        .into_iter()
                        .filter(|preset| preset.enabled)
                        .map(|preset| preset.preset),
                )
        })
        .collect()
}

pub fn build_admin_pool_scheduling_presets_payload() -> Value {
    build_admin_pool_scheduling_presets_payload_for(&provider_pool_scheduling_preset_providers())
}

fn provider_pool_adapter_supports_preset(adapter: &dyn ProviderPoolAdapter, preset: &str) -> bool {
    let capabilities = adapter.capabilities();
    provider_pool_preset_supported(preset, capabilities.plan_tier, capabilities.quota_reset)
}

#[cfg(test)]
mod tests {
    use super::{
        build_admin_pool_scheduling_presets_payload, provider_pool_scheduling_preset_providers,
    };
    use serde_json::json;

    #[test]
    fn cache_affinity_preset_exposes_secondary_distribution_modes() {
        let payload = build_admin_pool_scheduling_presets_payload();
        let cache_affinity = payload
            .as_array()
            .expect("preset payload should be an array")
            .iter()
            .find(|preset| preset["name"] == "cache_affinity")
            .expect("cache affinity preset should exist");

        assert_eq!(cache_affinity["default_mode"], json!("single_account"));
        assert_eq!(
            cache_affinity["modes"],
            json!([
                {"value": "single_account", "label": "单号优先"},
                {"value": "lru", "label": "LRU 轮号"}
            ])
        );
    }

    #[test]
    fn preset_providers_mirror_the_builtin_adapter_registry() {
        let providers = provider_pool_scheduling_preset_providers();

        assert_eq!(
            providers
                .iter()
                .map(|provider| provider.provider_type.as_str())
                .collect::<Vec<_>>(),
            [
                "antigravity",
                "claude_code",
                "codex",
                "kiro",
                "vertex_ai",
                "xai"
            ]
        );
        let codex = providers
            .iter()
            .find(|provider| provider.provider_type == "codex")
            .expect("codex adapter should be registered");
        assert!(codex.plan_tier);
        assert!(codex.quota_reset);
        assert_eq!(codex.default_enabled_presets, ["recent_refresh"]);
    }
}
