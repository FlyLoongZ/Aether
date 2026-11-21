//! Pure scheduling-preset rules.
//!
//! The admin payload is assembled here, but the adapter facts it renders —
//! which providers exist, which capabilities they support and which presets
//! they enable by default — are supplied by the caller as
//! [`AdminPoolSchedulingPresetProvider`]. The request-path crate owns the
//! adapters; this crate owns the rules over them.

use serde_json::{json, Value};

/// One provider's scheduling-preset adapter facts.
///
/// `provider_type` is the type reported by the adapter, `plan_tier` /
/// `quota_reset` mirror its capabilities, and `default_enabled_presets` lists
/// the presets that adapter enables by default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdminPoolSchedulingPresetProvider {
    pub provider_type: String,
    pub plan_tier: bool,
    pub quota_reset: bool,
    pub default_enabled_presets: Vec<String>,
}

impl AdminPoolSchedulingPresetProvider {
    pub fn new(provider_type: impl Into<String>) -> Self {
        Self {
            provider_type: provider_type.into(),
            ..Self::default()
        }
    }

    pub fn with_capabilities(mut self, plan_tier: bool, quota_reset: bool) -> Self {
        self.plan_tier = plan_tier;
        self.quota_reset = quota_reset;
        self
    }

    pub fn with_default_enabled_presets(
        mut self,
        presets: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.default_enabled_presets = presets.into_iter().map(Into::into).collect();
        self
    }
}

/// The capability a preset depends on, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminPoolPresetCapability {
    PlanTier,
    QuotaReset,
}

/// Which capability a preset depends on, if any.
pub fn provider_pool_preset_capability(preset: &str) -> Option<AdminPoolPresetCapability> {
    match preset {
        "free_first" | "free_team_first" | "plus_first" | "pro_first" | "team_first" => {
            Some(AdminPoolPresetCapability::PlanTier)
        }
        "recent_refresh" => Some(AdminPoolPresetCapability::QuotaReset),
        _ => None,
    }
}

/// Whether a preset is configurable for a provider with these capabilities.
pub fn provider_pool_preset_supported(preset: &str, plan_tier: bool, quota_reset: bool) -> bool {
    match provider_pool_preset_capability(preset) {
        Some(AdminPoolPresetCapability::PlanTier) => plan_tier,
        Some(AdminPoolPresetCapability::QuotaReset) => quota_reset,
        None => true,
    }
}

/// Presets that share one mutex group; only one enabled entry survives
/// normalization.
pub fn provider_pool_preset_mutex_group(preset: &str) -> Option<&'static str> {
    match preset {
        "lru" | "cache_affinity" | "load_balance" | "single_account" => Some("distribution_mode"),
        _ => None,
    }
}

pub fn build_admin_pool_scheduling_presets_payload(
    providers: &[AdminPoolSchedulingPresetProvider],
) -> Value {
    json!([
        provider_pool_preset_payload(
            "lru",
            "LRU 轮转",
            "最久未使用的 Key 优先",
            None,
            "依据 LRU 时间戳（最近未使用优先）",
            providers,
        ),
        cache_affinity_preset_payload(providers),
        provider_pool_preset_payload(
            "cost_first",
            "成本优先",
            "优先选择窗口消耗更低的账号",
            None,
            "依据窗口成本/Token 用量，缺失时回退配额使用率",
            providers,
        ),
        legacy_free_team_first_preset_payload(providers),
        provider_pool_preset_payload(
            "free_first",
            "Free 优先",
            "优先消耗 Free 账号（依赖 plan_type）",
            Some(AdminPoolPresetCapability::PlanTier),
            "依据 plan_type（Free 账号优先调度）",
            providers,
        ),
        provider_pool_preset_payload(
            "health_first",
            "健康优先",
            "优先选择健康分更高、失败更少的账号",
            None,
            "依据 health_by_format 聚合分（含熔断/失败衰减）",
            providers,
        ),
        provider_pool_preset_payload(
            "latency_first",
            "延迟优先",
            "优先选择最近延迟更低的账号",
            None,
            "依据号池延迟窗口均值（latency_window_seconds）",
            providers,
        ),
        provider_pool_preset_payload(
            "load_balance",
            "负载均衡",
            "随机分散 Key 使用，均匀分摊负载",
            None,
            "每次随机分值，实现完全均匀分散",
            providers,
        ),
        provider_pool_preset_payload(
            "plus_first",
            "Plus 优先",
            "优先消耗 Plus 账号（依赖 plan_type）",
            Some(AdminPoolPresetCapability::PlanTier),
            "依据 plan_type（Plus 账号优先调度）",
            providers,
        ),
        provider_pool_preset_payload(
            "pro_first",
            "Pro 优先",
            "优先消耗 Pro 账号（依赖 plan_type）",
            Some(AdminPoolPresetCapability::PlanTier),
            "依据 plan_type（Pro 账号优先调度）",
            providers,
        ),
        provider_pool_preset_payload(
            "priority_first",
            "优先级优先",
            "按账号优先级顺序调度（数字越小越优先）",
            None,
            "依据 internal_priority（支持拖拽/手工编辑）",
            providers,
        ),
        provider_pool_preset_payload(
            "quota_balanced",
            "额度平均",
            "优先选额度消耗最少的账号",
            None,
            "依据账号配额使用率；无配额时回退到窗口成本使用",
            providers,
        ),
        provider_pool_preset_payload(
            "recent_refresh",
            "额度刷新优先",
            "优先选即将刷新额度的账号",
            Some(AdminPoolPresetCapability::QuotaReset),
            "依据账号额度重置倒计时（next_reset / reset_seconds）",
            providers,
        ),
        provider_pool_preset_payload(
            "single_account",
            "单号优先",
            "集中使用同一账号（反向 LRU）",
            None,
            "先按账号优先级（internal_priority），同级再按反向 LRU 集中",
            providers,
        ),
        provider_pool_preset_payload(
            "team_first",
            "Team 优先",
            "优先消耗 Team 账号（依赖 plan_type）",
            Some(AdminPoolPresetCapability::PlanTier),
            "依据 plan_type（Team 账号优先调度）",
            providers,
        ),
    ])
}

fn legacy_free_team_first_preset_payload(providers: &[AdminPoolSchedulingPresetProvider]) -> Value {
    let mut payload = provider_pool_preset_payload(
        "free_team_first",
        "Free/Team 优先",
        "兼容旧配置：优先消耗 Free、Team 或两者",
        Some(AdminPoolPresetCapability::PlanTier),
        "依据 plan_type，保留旧 free_only/team_only/both 语义",
        providers,
    );
    payload["modes"] = json!([
        {"value": "free_only", "label": "Free"},
        {"value": "team_only", "label": "Team"},
        {"value": "both", "label": "Free + Team"}
    ]);
    payload["default_mode"] = json!("both");
    payload
}

fn cache_affinity_preset_payload(providers: &[AdminPoolSchedulingPresetProvider]) -> Value {
    let mut payload = provider_pool_preset_payload(
        "cache_affinity",
        "缓存亲和",
        "同一用户持续复用 Key，首次分配可集中或轮转",
        None,
        "先复用用户粘性 Key，未命中时按所选二级模式分配",
        providers,
    );
    payload["modes"] = json!([
        {"value": "single_account", "label": "单号优先"},
        {"value": "lru", "label": "LRU 轮号"}
    ]);
    payload["default_mode"] = json!("single_account");
    payload
}

fn provider_pool_preset_payload(
    name: &'static str,
    label: &'static str,
    description: &'static str,
    capability: Option<AdminPoolPresetCapability>,
    evidence_hint: &'static str,
    providers: &[AdminPoolSchedulingPresetProvider],
) -> Value {
    json!({
        "name": name,
        "label": label,
        "description": description,
        "providers": provider_pool_preset_providers(providers, capability),
        "default_enabled": name == "cache_affinity",
        "default_enabled_providers": provider_pool_preset_default_enabled_providers(providers, name),
        "modes": Value::Null,
        "default_mode": Value::Null,
        "mutex_group": provider_pool_preset_mutex_group(name),
        "evidence_hint": evidence_hint,
    })
}

fn provider_pool_preset_providers(
    providers: &[AdminPoolSchedulingPresetProvider],
    capability: Option<AdminPoolPresetCapability>,
) -> Vec<String> {
    let Some(capability) = capability else {
        return Vec::new();
    };
    providers
        .iter()
        .filter(|provider| match capability {
            AdminPoolPresetCapability::PlanTier => provider.plan_tier,
            AdminPoolPresetCapability::QuotaReset => provider.quota_reset,
        })
        .map(|provider| provider.provider_type.clone())
        .collect()
}

fn provider_pool_preset_default_enabled_providers(
    providers: &[AdminPoolSchedulingPresetProvider],
    name: &str,
) -> Vec<String> {
    providers
        .iter()
        .filter(|provider| {
            provider
                .default_enabled_presets
                .iter()
                .any(|preset| preset.trim().eq_ignore_ascii_case(name))
        })
        .map(|provider| provider.provider_type.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{build_admin_pool_scheduling_presets_payload, AdminPoolSchedulingPresetProvider};
    use serde_json::json;

    fn builtin_providers() -> Vec<AdminPoolSchedulingPresetProvider> {
        vec![
            AdminPoolSchedulingPresetProvider::new("antigravity"),
            AdminPoolSchedulingPresetProvider::new("claude_code"),
            AdminPoolSchedulingPresetProvider::new("codex")
                .with_capabilities(true, true)
                .with_default_enabled_presets(["recent_refresh"]),
            AdminPoolSchedulingPresetProvider::new("kiro").with_capabilities(true, true),
            AdminPoolSchedulingPresetProvider::new("vertex_ai"),
            AdminPoolSchedulingPresetProvider::new("xai").with_capabilities(true, true),
        ]
    }

    fn preset<'a>(payload: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
        payload
            .as_array()
            .expect("preset payload should be an array")
            .iter()
            .find(|preset| preset["name"] == name)
            .expect("preset should exist")
    }

    #[test]
    fn cache_affinity_preset_exposes_secondary_distribution_modes() {
        let payload = build_admin_pool_scheduling_presets_payload(&builtin_providers());
        let cache_affinity = preset(&payload, "cache_affinity");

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
    fn preset_payload_derives_provider_support_from_capabilities() {
        let payload = build_admin_pool_scheduling_presets_payload(&builtin_providers());

        assert_eq!(
            preset(&payload, "free_first")["providers"],
            json!(["codex", "kiro", "xai"])
        );
        assert_eq!(
            preset(&payload, "recent_refresh")["providers"],
            json!(["codex", "kiro", "xai"])
        );
        assert_eq!(
            preset(&payload, "recent_refresh")["default_enabled_providers"],
            json!(["codex"])
        );
        assert_eq!(
            preset(&payload, "free_first")["default_enabled"],
            json!(false)
        );
        assert_eq!(preset(&payload, "priority_first")["providers"], json!([]));
        assert_eq!(
            preset(&payload, "free_team_first")["mutex_group"],
            json!(null)
        );
        assert_eq!(
            preset(&payload, "lru")["mutex_group"],
            json!("distribution_mode")
        );
    }

    #[test]
    fn legacy_free_team_first_keeps_modes() {
        let payload = build_admin_pool_scheduling_presets_payload(&builtin_providers());
        let legacy_free_team = preset(&payload, "free_team_first");

        assert_eq!(legacy_free_team["default_mode"], json!("both"));
        assert_eq!(legacy_free_team["modes"].as_array().map(Vec::len), Some(3));
    }
}
