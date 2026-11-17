//! `/api/admin/modules/**`: the module registry and its status payloads.
//!
//! Two files merged here. `handlers/admin/system/shared/modules.rs` held the
//! registry, the runtime-state probe and the status payload; the routes lived in
//! `handlers/admin/system/modules.rs`; and the three entry points they call were
//! `AppState` extensions in `handlers/admin/request/system/modules.rs`, whose only
//! callers were those routes. Below the app they are ordinary functions over the
//! host.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_admin_values::system as admin_system_kernel;
use aether_contracts::ContractError;
use aether_system_config::{module_available_from_env, system_config_bool};
use axum::body::Bytes;
use axum::http;
use axum::response::Json;
use serde_json::json;

use crate::host::SystemHost;

/// The S3 backup module's enable switch.
///
/// Duplicated from `aether-gateway-backup` (`S3_BACKUP_ENABLED_KEY`, read by its config
/// parser), rather than reached through the host: the registry below is the one place that
/// maps a module name to its config key, so the key has to be nameable here. The backup
/// subsystem is the owner and a rename has to reach both copies.
const S3_BACKUP_ENABLED_KEY: &str = "backup_s3_enabled";

/// The referral module's enable switch, shared with the referral reward settings.
///
/// Duplicated from `apps/aether-gateway/src/handlers/shared/module_status.rs`,
/// which is gone: the public surface's copy of this map now lives in
/// `aether-public-catalog`'s `system_modules::module_switch`, for the same
/// reason. A rename has to reach all three.
const REFERRAL_ENABLED_CONFIG_KEY: &str = "referral_enabled";

pub struct AdminModuleDefinition {
    pub name: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
    pub category: &'static str,
    pub env_key: &'static str,
    pub default_available: bool,
    pub admin_route: Option<&'static str>,
    pub admin_menu_icon: Option<&'static str>,
    pub admin_menu_group: Option<&'static str>,
    pub admin_menu_order: i32,
}

pub const ADMIN_MODULE_DEFINITIONS: &[AdminModuleDefinition] = &[
    AdminModuleDefinition {
        name: "oauth",
        display_name: "OAuth 登录",
        description: "支持通过第三方 OAuth Provider 登录/绑定账号",
        category: "auth",
        env_key: "OAUTH_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/oauth"),
        admin_menu_icon: Some("Key"),
        admin_menu_group: None,
        admin_menu_order: 55,
    },
    AdminModuleDefinition {
        name: "ldap",
        display_name: "LDAP 认证",
        description: "支持通过 LDAP/Active Directory 进行用户认证",
        category: "auth",
        env_key: "LDAP_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/ldap"),
        admin_menu_icon: Some("Users"),
        admin_menu_group: Some("system"),
        admin_menu_order: 50,
    },
    AdminModuleDefinition {
        name: "management_tokens",
        display_name: "访问令牌",
        description: "管理 API 访问令牌，支持细粒度权限控制和 IP 限制",
        category: "security",
        env_key: "MANAGEMENT_TOKENS_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/management-tokens"),
        admin_menu_icon: None,
        admin_menu_group: None,
        admin_menu_order: 0,
    },
    AdminModuleDefinition {
        name: "chat_pii_redaction",
        display_name: "敏感信息保护",
        description: "发送给供应商前将聊天消息中的敏感信息替换为占位符，返回客户端前自动还原。",
        category: "security",
        env_key: "CHAT_PII_REDACTION_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/modules/chat-pii-redaction"),
        admin_menu_icon: Some("ShieldCheck"),
        admin_menu_group: Some("system"),
        admin_menu_order: 59,
    },
    AdminModuleDefinition {
        name: "important_notification",
        display_name: "通知服务",
        description: "统一管理通知项、模板和推送服务选择，供后台任务和用户通知使用",
        category: "integration",
        env_key: "IMPORTANT_NOTIFICATION_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/notification-service"),
        admin_menu_icon: Some("BellRing"),
        admin_menu_group: None,
        admin_menu_order: 58,
    },
    AdminModuleDefinition {
        name: "server_chan_push",
        display_name: "Server 酱推送",
        description: "第三方推送服务，配置 Server 酱 Turbo SendKey 并测试微信推送",
        category: "integration",
        env_key: "SERVER_CHAN_PUSH_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/modules/server-chan"),
        admin_menu_icon: Some("Send"),
        admin_menu_group: Some("system"),
        admin_menu_order: 59,
    },
    AdminModuleDefinition {
        name: "bark_push",
        display_name: "Bark 推送",
        description: "第三方推送服务，配置 Bark Device Key 并测试 iOS 推送",
        category: "integration",
        env_key: "BARK_PUSH_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/modules/bark"),
        admin_menu_icon: Some("Send"),
        admin_menu_group: Some("system"),
        admin_menu_order: 59,
    },
    AdminModuleDefinition {
        name: "model_directives",
        display_name: "模型后缀参数",
        description: "允许通过模型名后缀覆盖推理参数或服务层级",
        category: "integration",
        env_key: "MODEL_DIRECTIVES_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/model-directives"),
        admin_menu_icon: Some("SlidersHorizontal"),
        admin_menu_group: None,
        admin_menu_order: 59,
    },
    AdminModuleDefinition {
        name: "s3_backup",
        display_name: "S3 备份",
        description: "将配置、用户或完整数据定期备份到 S3-compatible 对象存储",
        category: "integration",
        env_key: "S3_BACKUP_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/modules/s3-backup"),
        admin_menu_icon: Some("CloudUpload"),
        admin_menu_group: None,
        admin_menu_order: 60,
    },
    AdminModuleDefinition {
        name: "gemini_files",
        display_name: "文件缓存",
        description: "管理 Gemini Files API 上传的文件，支持文件上传、查看和删除",
        category: "integration",
        env_key: "GEMINI_FILES_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/gemini-files"),
        admin_menu_icon: Some("FileUp"),
        admin_menu_group: Some("system"),
        admin_menu_order: 60,
    },
    AdminModuleDefinition {
        name: "proxy_nodes",
        display_name: "代理节点",
        description: "手动管理 HTTP/SOCKS 代理节点，由网关直接转发请求",
        category: "integration",
        env_key: "PROXY_NODES_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/proxy-nodes"),
        admin_menu_icon: Some("Server"),
        admin_menu_group: Some("system"),
        admin_menu_order: 60,
    },
    AdminModuleDefinition {
        name: "payment_gateways",
        display_name: "支付配置",
        description: "配置易支付、支付宝官方、微信支付官方和 Stripe 等支付网关",
        category: "integration",
        env_key: "PAYMENT_GATEWAYS_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/payment-gateways"),
        admin_menu_icon: Some("CreditCard"),
        admin_menu_group: None,
        admin_menu_order: 70,
    },
    AdminModuleDefinition {
        name: "referral",
        display_name: "邀请返利",
        description: "管理用户邀请关系与返利记录，支持比例返利和人头返利",
        category: "integration",
        env_key: "REFERRAL_AVAILABLE",
        default_available: true,
        admin_route: Some("/admin/referrals"),
        admin_menu_icon: Some("Gift"),
        admin_menu_group: Some("management"),
        admin_menu_order: 75,
    },
];

#[derive(Debug, Clone, serde::Deserialize)]
pub struct AdminSetModuleEnabledRequest {
    pub enabled: bool,
}

pub struct AdminModuleRuntimeState {
    oauth_providers:
        Vec<aether_data_contracts::repository::auth_modules::StoredOAuthProviderModuleConfig>,
    ldap_config: Option<aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig>,
    gemini_files_has_capable_key: bool,
    important_notification_configured: bool,
    server_chan_push_configured: bool,
    bark_push_configured: bool,
    s3_backup_configured: bool,
}

pub fn admin_module_by_name(name: &str) -> Option<&'static AdminModuleDefinition> {
    let name = if name == "notification_email" {
        "important_notification"
    } else {
        name
    };
    ADMIN_MODULE_DEFINITIONS
        .iter()
        .find(|module| module.name == name)
}

pub fn admin_module_name_from_status_path(request_path: &str) -> Option<String> {
    admin_system_kernel::admin_module_name_from_status_path(request_path)
}

pub fn admin_module_name_from_enabled_path(request_path: &str) -> Option<String> {
    admin_system_kernel::admin_module_name_from_enabled_path(request_path)
}

/// The config key a module's enable switch lives under.
///
/// Two of the five keys are literal copies (see the constants above) — the
/// backup subsystem and the referral settings are app-owned, so neither side can
/// name the other's constant; `aether-public-catalog`'s `module_switch` carries
/// the same two. The model-directives and notification keys come from their
/// owning crates.
pub fn admin_module_enabled_config_key(module: &AdminModuleDefinition) -> String {
    match module.name {
        "model_directives" => {
            aether_ai_formats::system_features::ENABLE_MODEL_DIRECTIVES_CONFIG_KEY.to_string()
        }
        "important_notification" => {
            aether_notification::dispatch::IMPORTANT_NOTIFICATION_ENABLED_KEY.to_string()
        }
        "s3_backup" => S3_BACKUP_ENABLED_KEY.to_string(),
        // 邀请返利入口与实际奖励共用系统设置，避免两个开关互相脱节。
        "referral" => REFERRAL_ENABLED_CONFIG_KEY.to_string(),
        _ => format!("module.{}.enabled", module.name),
    }
}

fn admin_module_available(module: &AdminModuleDefinition) -> bool {
    if module.name == "important_notification" {
        let legacy_default =
            module_available_from_env("NOTIFICATION_EMAIL_AVAILABLE", module.default_available);
        return module_available_from_env(module.env_key, legacy_default);
    }
    module_available_from_env(module.env_key, module.default_available)
}

/// Whether a module is switched on, given that it is available at all.
async fn read_module_enabled<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    module: &AdminModuleDefinition,
    available: bool,
) -> Result<bool, ContractError> {
    if !available {
        return Ok(false);
    }
    let enabled_value = state
        .read_system_config_value(&admin_module_enabled_config_key(module))
        .await?;
    let enabled_value = if module.name == "important_notification" && enabled_value.is_none() {
        state
            .read_system_config_value(
                aether_notification::dispatch::LEGACY_NOTIFICATION_EMAIL_ENABLED_KEY,
            )
            .await?
    } else {
        enabled_value
    };
    Ok(system_config_bool(enabled_value.as_ref(), false))
}

pub async fn build_admin_module_runtime_state<H: SystemHost>(
    state: &AdminAppState<'_, H>,
) -> Result<AdminModuleRuntimeState, ContractError> {
    let oauth_providers = state
        .data()
        .list_enabled_oauth_module_providers()
        .await
        .map_err(crate::host::data_layer_error)?;
    let ldap_config = state
        .data()
        .get_ldap_module_config()
        .await
        .map_err(crate::host::data_layer_error)?;

    let provider_ids = state
        .list_provider_catalog_providers(false)
        .await
        .ok()
        .unwrap_or_default()
        .into_iter()
        .map(|provider| provider.id)
        .collect::<Vec<_>>();
    let gemini_files_has_capable_key = if provider_ids.is_empty() {
        false
    } else {
        state
            .data()
            .list_provider_catalog_key_summaries_by_provider_ids(&provider_ids)
            .await
            .ok()
            .unwrap_or_default()
            .into_iter()
            .any(|key| {
                key.is_active
                    && key
                        .capabilities
                        .as_ref()
                        .and_then(|value| value.get("gemini_files"))
                        .and_then(serde_json::Value::as_bool)
                        == Some(true)
            })
    };

    let notification_configured =
        aether_notification::dispatch::important_notification_configured(state.app()).await?;
    let server_chan_configured =
        aether_notification::server_chan::server_chan_push_configured(state.app()).await?;
    let bark_configured = aether_notification::bark::bark_push_configured(state.app()).await?;
    let backup_configured = state.s3_backup_configured().await.unwrap_or(false);

    Ok(AdminModuleRuntimeState {
        oauth_providers,
        ldap_config,
        gemini_files_has_capable_key,
        important_notification_configured: notification_configured,
        server_chan_push_configured: server_chan_configured,
        bark_push_configured: bark_configured,
        s3_backup_configured: backup_configured,
    })
}

pub fn build_admin_module_validation_result(
    module: &AdminModuleDefinition,
    runtime: &AdminModuleRuntimeState,
) -> (bool, Option<String>) {
    admin_system_kernel::build_admin_module_validation_result(
        admin_system_kernel::AdminModuleValidationInput {
            module_name: module.name,
            oauth_providers: &runtime.oauth_providers,
            ldap_config: runtime.ldap_config.as_ref(),
            gemini_files_has_capable_key: runtime.gemini_files_has_capable_key,
            important_notification_configured: runtime.important_notification_configured,
            server_chan_push_configured: runtime.server_chan_push_configured,
            bark_push_configured: runtime.bark_push_configured,
            s3_backup_configured: runtime.s3_backup_configured,
        },
    )
}

pub fn build_admin_module_health(
    module: &AdminModuleDefinition,
    runtime: &AdminModuleRuntimeState,
) -> &'static str {
    admin_system_kernel::build_admin_module_health(
        module.name,
        runtime.gemini_files_has_capable_key,
    )
}

pub async fn build_admin_module_status_payload<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    module: &AdminModuleDefinition,
    runtime: &AdminModuleRuntimeState,
) -> Result<serde_json::Value, ContractError> {
    let available = admin_module_available(module);
    let enabled = read_module_enabled(state, module, available).await?;
    let (config_validated, config_error) = if available {
        build_admin_module_validation_result(module, runtime)
    } else {
        (false, None)
    };
    let health = if available {
        build_admin_module_health(module, runtime)
    } else {
        "unknown"
    };
    Ok(admin_system_kernel::build_admin_module_status_payload(
        module.name,
        module.display_name,
        module.description,
        module.category,
        module.admin_route,
        module.admin_menu_icon,
        module.admin_menu_group,
        module.admin_menu_order,
        available,
        enabled,
        config_validated,
        config_error,
        health,
    ))
}

pub async fn build_admin_modules_status_payload<H: SystemHost>(
    state: &AdminAppState<'_, H>,
) -> Result<serde_json::Value, ContractError> {
    let runtime = build_admin_module_runtime_state(state).await?;
    let mut payload = serde_json::Map::new();
    for module in ADMIN_MODULE_DEFINITIONS {
        payload.insert(
            module.name.to_string(),
            build_admin_module_status_payload(state, module, &runtime).await?,
        );
    }
    Ok(serde_json::Value::Object(payload))
}

/// One module's status, resolved by name.
pub async fn build_admin_module_status_by_name<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    module_name: &str,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    let Some(module) = admin_module_by_name(module_name) else {
        return Ok(Err((
            http::StatusCode::NOT_FOUND,
            json!({ "detail": format!("模块 '{module_name}' 不存在") }),
        )));
    };
    let runtime = build_admin_module_runtime_state(state).await?;
    Ok(Ok(build_admin_module_status_payload(
        state, module, &runtime,
    )
    .await?))
}

/// Switch one module on or off, validating its configuration first.
pub async fn set_admin_module_enabled<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    module_name: &str,
    request_body: &Bytes,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    let Some(module) = admin_module_by_name(module_name) else {
        return Ok(Err((
            http::StatusCode::NOT_FOUND,
            json!({ "detail": format!("模块 '{module_name}' 不存在") }),
        )));
    };
    let available = module_available_from_env(module.env_key, module.default_available);
    if !available {
        return Ok(Err((
            http::StatusCode::BAD_REQUEST,
            json!({
                "detail": format!(
                    "模块 '{}' 不可用，无法启用。请检查环境变量 {} 和依赖库。",
                    module.name, module.env_key
                )
            }),
        )));
    }
    let payload = match serde_json::from_slice::<AdminSetModuleEnabledRequest>(request_body) {
        Ok(payload) => payload,
        Err(_) => {
            return Ok(Err((
                http::StatusCode::BAD_REQUEST,
                json!({ "detail": "请求体格式错误，需要 enabled 字段" }),
            )));
        }
    };

    let runtime = build_admin_module_runtime_state(state).await?;
    if payload.enabled {
        let (config_validated, config_error) =
            build_admin_module_validation_result(module, &runtime);
        if !config_validated {
            return Ok(Err((
                http::StatusCode::BAD_REQUEST,
                json!({
                    "detail": format!(
                        "模块配置未验证通过: {}",
                        config_error.unwrap_or_else(|| "未知错误".to_string())
                    )
                }),
            )));
        }
    }

    let enabled_config_key = admin_module_enabled_config_key(module);
    if module.name == "referral" {
        state
            .update_referral_settings(
                [(enabled_config_key.clone(), json!(payload.enabled))]
                    .into_iter()
                    .collect(),
            )
            .await?;
    } else {
        let _ = state
            .upsert_system_config_json_value(
                &enabled_config_key,
                &json!(payload.enabled),
                Some(&format!("模块 [{}] 启用状态", module.display_name)),
            )
            .await?;
    }
    let updated_runtime = build_admin_module_runtime_state(state).await?;
    Ok(Ok(build_admin_module_status_payload(
        state,
        module,
        &updated_runtime,
    )
    .await?))
}

// ---------------------------------------------------------------------------
// Route dispatch
// ---------------------------------------------------------------------------

fn module_not_found_response() -> axum::response::Response<axum::body::Body> {
    use axum::response::IntoResponse;
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "模块不存在" })),
    )
        .into_response()
}

pub async fn maybe_build_local_admin_modules_response<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<axum::response::Response<axum::body::Body>>, ContractError> {
    use axum::response::IntoResponse;

    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("modules_manage") {
        return Ok(None);
    }

    if decision.route_kind.as_deref() == Some("status_list")
        && request_context.method() == http::Method::GET
        && request_context.path() == "/api/admin/modules/status"
    {
        return Ok(Some(
            Json(build_admin_modules_status_payload(state).await?).into_response(),
        ));
    }

    if decision.route_kind.as_deref() == Some("status_detail")
        && request_context.method() == http::Method::GET
        && request_context
            .path()
            .starts_with("/api/admin/modules/status/")
    {
        let Some(module_name) = admin_module_name_from_status_path(request_context.path()) else {
            return Ok(Some(module_not_found_response()));
        };
        return Ok(Some(
            match build_admin_module_status_by_name(state, &module_name).await? {
                Ok(payload) => Json(payload).into_response(),
                Err((status, payload)) => (status, Json(payload)).into_response(),
            },
        ));
    }

    if decision.route_kind.as_deref() == Some("set_enabled")
        && request_context.method() == http::Method::PUT
        && request_context
            .path()
            .starts_with("/api/admin/modules/status/")
        && request_context.path().ends_with("/enabled")
    {
        let Some(module_name) = admin_module_name_from_enabled_path(request_context.path()) else {
            return Ok(Some(module_not_found_response()));
        };
        let Some(request_body) = request_body else {
            return Ok(Some(
                (
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": "请求体不能为空" })),
                )
                    .into_response(),
            ));
        };
        return Ok(Some(
            match set_admin_module_enabled(state, &module_name, request_body).await? {
                Ok(payload) => Json(payload).into_response(),
                Err((status, payload)) => (status, Json(payload)).into_response(),
            },
        ));
    }

    Ok(None)
}
