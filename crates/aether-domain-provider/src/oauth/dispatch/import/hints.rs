use super::*;

pub(super) fn apply_single_import_hints(
    provider_type: &str,
    payload: &serde_json::Map<String, serde_json::Value>,
    auth_config: &mut serde_json::Map<String, serde_json::Value>,
) {
    let provider_type = provider_type.trim().to_ascii_lowercase();
    if provider_type == "antigravity" {
        if let Some(project_id) = import_payload_project_id_any(
            payload,
            &[
                "project_id",
                "projectId",
                "cloudaicompanionProject",
                "cloudAiCompanionProject",
            ],
        ) {
            auth_config
                .entry("project_id".to_string())
                .or_insert_with(|| json!(project_id));
        }
        for (target, keys) in [
            // Antigravity token responses omit the account email, so retain the
            // identity carried by the imported credential payload.
            ("email", &["email", "oauth_email"][..]),
            (
                "client_version",
                &[
                    "client_version",
                    "clientVersion",
                    "antigravityClientVersion",
                ][..],
            ),
            (
                "session_id",
                &[
                    "session_id",
                    "sessionId",
                    "vscode_session_id",
                    "vscodeSessionId",
                ][..],
            ),
            ("user_agent", &["user_agent", "userAgent"][..]),
        ] {
            let Some(value) = import_payload_string_any(payload, keys) else {
                continue;
            };
            auth_config
                .entry(target.to_string())
                .or_insert_with(|| json!(value));
        }
        return;
    }
    if provider_type == "claude_code" {
        for (target, keys) in [
            (
                "org_uuid",
                &["org_uuid", "organization_uuid", "organizationUuid"][..],
            ),
            (
                "subscription_type",
                &["subscription_type", "subscriptionType"][..],
            ),
            ("rate_limit_tier", &["rate_limit_tier", "rateLimitTier"][..]),
        ] {
            if let Some(value) = import_payload_string_any(payload, keys) {
                auth_config
                    .entry(target.to_string())
                    .or_insert_with(|| json!(value));
            }
        }
        if let Some(scopes) = payload.get("scopes").cloned() {
            auth_config.entry("scopes".to_string()).or_insert(scopes);
        }
        return;
    }
    if provider_type != "codex" {
        return;
    }

    for (target, keys) in [
        ("email", &["email", "oauth_email"][..]),
        (
            "account_id",
            &[
                "account_id",
                "accountId",
                "chatgpt_account_id",
                "chatgptAccountId",
            ][..],
        ),
        (
            "account_user_id",
            &[
                "account_user_id",
                "accountUserId",
                "chatgpt_account_user_id",
                "chatgptAccountUserId",
            ][..],
        ),
        (
            "plan_type",
            &[
                "plan_type",
                "planType",
                "chatgpt_plan_type",
                "chatgptPlanType",
            ][..],
        ),
        (
            "user_id",
            &["user_id", "userId", "chatgpt_user_id", "chatgptUserId"][..],
        ),
        ("account_name", &["account_name", "accountName"][..]),
        ("user_agent", &["user_agent", "userAgent"][..]),
    ] {
        let Some(value) = import_payload_string_any(payload, keys) else {
            continue;
        };
        auth_config.entry(target.to_string()).or_insert_with(|| {
            if target == "plan_type" {
                json!(value.to_ascii_lowercase())
            } else {
                json!(value)
            }
        });
    }

    if let Some(access_token) = import_payload_export_access_token(payload) {
        auth_config
            .entry("access_token".to_string())
            .or_insert_with(|| json!(access_token));
    }

    if let Some(request_headers) = normalize_provider_oauth_import_headers_from_object(payload) {
        auth_config
            .entry("headers".to_string())
            .or_insert_with(|| json!(request_headers));
    }
}

pub(super) async fn resolve_admin_provider_oauth_single_import_tokens<H: ProviderOAuthHost>(
    state: &AdminAppState<'_, H>,
    template: Option<AdminProviderOAuthTemplate>,
    provider_type: &str,
    refresh_token: Option<&str>,
    access_token: Option<&str>,
    imported_expires_at: Option<u64>,
    request_proxy: Option<ProxySnapshot>,
) -> Result<AdminProviderOAuthSingleImportTokens, Response<Body>> {
    if let Some(refresh_token) = refresh_token
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let Some(template) = template else {
            if provider_type_supports_access_token_import(provider_type) {
                if let Some(access_token) = access_token
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    let (auth_config, expires_at) = build_provider_access_token_import_auth_config(
                        provider_type,
                        access_token,
                        Some(refresh_token),
                        imported_expires_at,
                        Some("Provider 不支持 Refresh Token 交换，已回退为 Session Token 导入"),
                    );
                    return Ok(AdminProviderOAuthSingleImportTokens {
                        access_token: access_token.to_string(),
                        auth_config,
                        expires_at,
                    });
                }
            }
            return Err(build_internal_control_error_response(
                http::StatusCode::BAD_REQUEST,
                "该 Provider 不支持 Refresh Token 导入，请提供 access_token",
            )
            .into());
        };

        let token_payload = match exchange_admin_provider_oauth_refresh_token(
            state,
            template,
            refresh_token,
            request_proxy.clone(),
        )
        .await
        {
            Ok(payload) => payload,
            Err(response) => {
                if !provider_type.eq_ignore_ascii_case("claude_code")
                    && provider_type_supports_access_token_import(provider_type)
                {
                    if let Some(access_token) = access_token
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                    {
                        let (auth_config, expires_at) =
                            build_provider_access_token_import_auth_config(
                                provider_type,
                                access_token,
                                Some(refresh_token),
                                imported_expires_at,
                                Some("Refresh Token 验证失败，已回退为 Access Token 导入"),
                            );
                        return Ok(AdminProviderOAuthSingleImportTokens {
                            access_token: access_token.to_string(),
                            auth_config,
                            expires_at,
                        });
                    }
                }
                return Err(response);
            }
        };

        let (mut auth_config, access_token, returned_refresh_token, expires_at) =
            build_provider_oauth_auth_config_from_token_payload(provider_type, &token_payload);
        let Some(access_token) = access_token else {
            return Err(build_internal_control_error_response(
                http::StatusCode::BAD_REQUEST,
                "token refresh 返回缺少 access_token",
            )
            .into());
        };
        let refresh_token = returned_refresh_token
            .or_else(|| Some(refresh_token.to_string()))
            .filter(|value| !value.trim().is_empty());
        if let Some(refresh_token) = refresh_token.as_ref() {
            auth_config.insert("refresh_token".to_string(), json!(refresh_token));
        }
        return Ok(AdminProviderOAuthSingleImportTokens {
            access_token,
            auth_config,
            expires_at,
        });
    }

    let Some(access_token) = access_token
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Err(build_internal_control_error_response(
            http::StatusCode::BAD_REQUEST,
            "Refresh Token 或 Access Token 不能为空",
        )
        .into());
    };
    if provider_type.eq_ignore_ascii_case("claude_code") {
        let now_unix_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        if let Err(detail) =
            validate_claude_access_token_import(access_token, imported_expires_at, now_unix_secs)
        {
            return Err(build_internal_control_error_response(
                http::StatusCode::BAD_REQUEST,
                detail,
            )
            .into());
        }
    }
    if !provider_type_supports_access_token_import(provider_type) {
        return Err(build_internal_control_error_response(
            http::StatusCode::BAD_REQUEST,
            "Access Token 导入仅支持 Claude Code / Codex / xAI Provider",
        )
        .into());
    }

    let (auth_config, expires_at) = build_provider_access_token_import_auth_config(
        provider_type,
        access_token,
        None,
        imported_expires_at,
        None,
    );
    Ok(AdminProviderOAuthSingleImportTokens {
        access_token: access_token.to_string(),
        auth_config,
        expires_at,
    })
}

