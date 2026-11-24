use super::*;

pub(crate) async fn prevalidate_admin_system_config_import<H: SystemTransferHost>(
    state: &H,
    request_body: &[u8],
    mode: SystemImportMode,
) -> Result<Result<(), (http::StatusCode, Value)>, ContractError> {
    macro_rules! invalid {
        ($expr:expr) => {
            match $expr {
                Ok(value) => value,
                Err(detail) => return Ok(Err(invalid_request(detail))),
            }
        };
    }
    macro_rules! routed {
        ($expr:expr) => {
            match $expr {
                Ok(value) => value,
                Err(err) => return Ok(Err(err)),
            }
        };
    }

    let parsed = routed!(parse_admin_system_config_import_request(request_body));
    let root = parsed.root;
    let credentials_not_exported = invalid!(imported_config_credentials_not_exported(&root));
    let merge_mode = parsed.request.merge_mode;
    let imported_global_models = routed!(parse_admin_system_config_array::<ImportedGlobalModel>(
        &root,
        "global_models"
    ));
    let imported_providers = routed!(parse_admin_system_config_array::<ImportedProvider>(
        &root,
        "providers",
    ));
    let imported_proxy_nodes = routed!(parse_admin_system_config_array::<ImportedProxyNode>(
        &root,
        "proxy_nodes",
    ));
    if mode.restores_credentials() && !imported_proxy_nodes.is_empty() {
        return Ok(Err(invalid_request(
            "恢复备份包含 proxy_nodes，但当前恢复入口不支持安全恢复代理节点",
        )));
    }
    let imported_ldap = routed!(parse_admin_system_config_optional_object::<
        ImportedLdapConfig,
    >(&root, "ldap_config"));
    let imported_oauth_providers = routed!(
        parse_admin_system_config_array::<ImportedOAuthProvider>(&root, "oauth_providers")
    );
    let imported_system_configs = routed!(parse_admin_system_config_array::<ImportedSystemConfig>(
        &root,
        "system_configs"
    ));
    let (imported_external_models_configs, mut imported_system_configs): (Vec<_>, Vec<_>) =
        imported_system_configs.into_iter().partition(|item| {
            normalize_imported_system_config_key(&item.value.key)
                == ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY
        });
    // Destination-bound secrets must be applied after their destination fields.  Recovery
    // documents are user-controlled JSON and do not guarantee any ordering.
    imported_system_configs.sort_by_key(|item| {
        matches!(
            normalize_imported_system_config_key(&item.value.key).as_str(),
            "smtp_password" | "module.bark_push.device_key"
        )
    });
    let mut existing_system_config_keys = state
        .data_list_system_config_entries()
        .await?
        .into_iter()
        .map(|entry| normalize_imported_system_config_key(&entry.key))
        .collect::<BTreeSet<_>>();
    for imported_config_item in imported_external_models_configs {
        let config = imported_config_item.value;
        let exists =
            existing_system_config_keys.contains(ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY);
        match (exists, merge_mode) {
            (true, AdminImportMergeMode::Skip) => continue,
            (true, AdminImportMergeMode::Error) => {
                return Ok(Err(invalid_request(format!(
                    "SystemConfig '{ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY}' 已存在"
                ))));
            }
            _ => {}
        }
        match config.value {
            Value::Null => {}
            Value::String(value) if !value.trim().is_empty() => {}
            Value::String(_) => {
                return Ok(Err(invalid_request(
                    "external_models_proxy_node_id 不能为空",
                )));
            }
            _ => {
                return Ok(Err(invalid_request(
                    "external_models_proxy_node_id 必须是字符串或 null",
                )));
            }
        }
        existing_system_config_keys.insert(ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY.to_string());
    }

    let mut global_models_by_name =
        crate::export::list_all_admin_global_models_for_system_transfer(state)
            .await?
            .into_iter()
            .map(|model| (model.name.clone(), (model.id.clone(), Some(model))))
            .collect::<BTreeMap<_, _>>();
    for imported_model_item in &imported_global_models {
        let model = &imported_model_item.value;
        let name = invalid!(trim_required(&model.name, "name"));
        let display_name = invalid!(trim_required(&model.display_name, "display_name"));
        let default_price_per_request = invalid!(normalize_optional_price(
            model.default_price_per_request,
            "default_price_per_request",
        ));
        let existing_model = global_models_by_name
            .get(&name)
            .and_then(|(_, model)| model.as_ref());
        let default_tiered_pricing = invalid!(normalize_json_object(
            prepare_imported_secret_safe_json(
                existing_model.and_then(|model| model.default_tiered_pricing.as_ref()),
                model.default_tiered_pricing.clone(),
                credentials_not_exported,
            ),
            "default_tiered_pricing",
        ));
        let supported_capabilities =
            normalize_supported_capabilities(model.supported_capabilities.clone());
        let config = invalid!(normalize_json_object(
            prepare_imported_secret_safe_json(
                existing_model.and_then(|model| model.config.as_ref()),
                model.config.clone(),
                credentials_not_exported,
            ),
            "config",
        ));
        if let Some((existing_id, _)) = global_models_by_name.get(&name).cloned() {
            match merge_mode {
                AdminImportMergeMode::Skip => continue,
                AdminImportMergeMode::Error => {
                    return Ok(Err(invalid_request(format!("GlobalModel '{name}' 已存在"))));
                }
                AdminImportMergeMode::Overwrite => {
                    invalid!(UpdateAdminGlobalModelRecord::new(
                        existing_id,
                        display_name,
                        model.is_active,
                        default_price_per_request,
                        default_tiered_pricing,
                        supported_capabilities,
                        config,
                    )
                    .map_err(|err| err.to_string()));
                }
            }
        } else {
            let id = Uuid::new_v4().to_string();
            invalid!(CreateAdminGlobalModelRecord::new(
                id.clone(),
                name.clone(),
                display_name,
                model.is_active,
                default_price_per_request,
                default_tiered_pricing,
                supported_capabilities,
                config,
            )
            .map_err(|err| err.to_string()));
            global_models_by_name.insert(name, (id, None));
        }
    }

    let mut providers_by_name = ProviderHost::list_provider_catalog_providers(state, false)
        .await?
        .into_iter()
        .map(|provider| (provider.name.clone(), provider))
        .collect::<BTreeMap<_, _>>();
    let mut endpoints_by_provider = BTreeMap::<
        String,
        BTreeMap<
            String,
            aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint,
        >,
    >::new();
    let mut keys_by_provider = BTreeMap::<
        String,
        Vec<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey>,
    >::new();
    let mut models_by_provider = BTreeMap::<
        String,
        BTreeMap<
            String,
            (
                String,
                Option<aether_data_contracts::repository::global_models::StoredAdminProviderModel>,
            ),
        >,
    >::new();
    let node_id_map = BTreeMap::<String, String>::new();

    for imported_provider_item in &imported_providers {
        let raw_provider = &imported_provider_item.raw;
        let imported_provider = &imported_provider_item.value;
        let provider_name = invalid!(trim_required(&imported_provider.name, "name"));
        invalid!(
            aether_provider_transport::validate_anthropic_compatibility_profile_config(
                imported_provider.config.as_ref(),
            )
            .map_err(|_| "无效的 Anthropic compatibility profile".to_string())
        );

        let existing_provider = providers_by_name.get(&provider_name).cloned();
        if existing_provider.is_some() && merge_mode == AdminImportMergeMode::Error {
            return Ok(Err(invalid_request(format!(
                "Provider '{provider_name}' 已存在"
            ))));
        }
        let provider = if let Some(existing) = existing_provider {
            if merge_mode == AdminImportMergeMode::Skip {
                existing
            } else {
                let patch = AdminProviderUpdatePatch::from_object(raw_provider.clone())
                    .map_err(|_| "Provider 配置格式无效".to_string());
                let patch = invalid!(patch);
                let mut updated = invalid!(
                    state
                        .build_admin_update_provider_record(&existing, patch)
                        .await
                );
                updated.proxy = prepare_imported_secret_safe_proxy(
                    existing.proxy.as_ref(),
                    imported_provider.proxy.clone(),
                    credentials_not_exported,
                    &node_id_map,
                );
                let provider_ops_fallback_base_url =
                    imported_provider_ops_fallback_base_url(raw_provider);
                updated.config = invalid!(prepare_imported_provider_config(
                    state,
                    &updated.id,
                    provider_ops_fallback_base_url.as_deref(),
                    existing.config.as_ref(),
                    imported_provider.config.clone(),
                    credentials_not_exported,
                ));
                updated
            }
        } else {
            let payload = serde_json::from_value::<AdminProviderCreateRequest>(Value::Object(
                raw_provider.clone(),
            ))
            .map_err(|_| format!("Provider '{provider_name}' 配置格式无效"));
            let payload = invalid!(payload);
            let (mut record, _) = invalid!(state.build_admin_create_provider_record(payload).await);
            record.name = provider_name.clone();
            if let Some(enable_format_conversion) = imported_provider.enable_format_conversion {
                record.enable_format_conversion = enable_format_conversion;
            }
            record.proxy = prepare_imported_secret_safe_proxy(
                None,
                imported_provider.proxy.clone(),
                credentials_not_exported,
                &node_id_map,
            );
            let provider_ops_fallback_base_url =
                imported_provider_ops_fallback_base_url(raw_provider);
            record.config = invalid!(prepare_imported_provider_config(
                state,
                &record.id,
                provider_ops_fallback_base_url.as_deref(),
                None,
                imported_provider.config.clone(),
                credentials_not_exported,
            ));
            record
        };

        let mut existing_endpoints_by_format = match endpoints_by_provider.remove(&provider_name) {
            Some(endpoints) => endpoints,
            None => ProviderHost::list_provider_catalog_endpoints_by_provider_ids(
                state,
                std::slice::from_ref(&provider.id),
            )
            .await?
            .into_iter()
            .map(|endpoint| (endpoint.api_format.clone(), endpoint))
            .collect(),
        };
        let imported_endpoints = routed!(
            parse_admin_system_config_nested_array::<ImportedEndpoint>(raw_provider, "endpoints")
        );
        for imported_endpoint_item in imported_endpoints {
            let (raw_endpoint, imported_endpoint) = imported_endpoint_item.into_parts();
            let normalized_api_format = invalid!(normalize_import_endpoint_format(
                &imported_endpoint.api_format,
            ));
            invalid!(
                aether_provider_transport::validate_anthropic_compatibility_profile_config(
                    imported_endpoint.config.as_ref(),
                )
                .map_err(|_| "无效的 Anthropic compatibility profile".to_string())
            );
            if !fixed_provider_import_endpoint_supported(
                &provider.provider_type,
                &normalized_api_format,
            ) {
                existing_endpoints_by_format.remove(&normalized_api_format);
                continue;
            }
            let existing_endpoint = existing_endpoints_by_format
                .get(&normalized_api_format)
                .cloned();
            if existing_endpoint.is_some() {
                if merge_mode == AdminImportMergeMode::Error {
                    return Ok(Err(invalid_request(format!(
                        "Endpoint '{normalized_api_format}' 已存在于 Provider '{provider_name}'"
                    ))));
                }
                if merge_mode == AdminImportMergeMode::Skip {
                    continue;
                }
            }
            let Some((signature, api_family, endpoint_kind)) =
                admin_endpoint_signature_parts(&normalized_api_format)
            else {
                return Ok(Err(invalid_request(format!(
                    "无效的 api_format: {}",
                    imported_endpoint.api_format
                ))));
            };
            let endpoint = if let Some(existing) = existing_endpoint.as_ref() {
                let patch = AdminProviderEndpointUpdatePatch::from_object(raw_endpoint)
                    .map_err(|_| "Provider Endpoint 配置格式无效".to_string());
                let patch = invalid!(patch);
                let (fields, payload) = patch.into_parts();
                let normalized_base_url = payload
                    .base_url
                    .as_deref()
                    .map(normalize_admin_base_url)
                    .transpose();
                let normalized_base_url = invalid!(normalized_base_url);
                let update_fields =
                    admin_provider_endpoints_pure::AdminProviderEndpointUpdateFields {
                        base_url: normalized_base_url,
                        custom_path: payload.custom_path,
                        header_rules: prepare_imported_secret_safe_header_rules(
                            existing.header_rules.as_ref(),
                            payload.header_rules,
                            credentials_not_exported,
                        ),
                        body_rules: prepare_imported_secret_safe_body_rules(
                            existing.body_rules.as_ref(),
                            payload.body_rules,
                            credentials_not_exported,
                        ),
                        max_retries: payload.max_retries,
                        is_active: payload.is_active,
                        config: prepare_imported_secret_safe_json(
                            existing.config.as_ref(),
                            payload.config,
                            credentials_not_exported,
                        ),
                        proxy: payload.proxy,
                        format_acceptance_config: prepare_imported_secret_safe_json(
                            existing.format_acceptance_config.as_ref(),
                            payload.format_acceptance_config,
                            credentials_not_exported,
                        ),
                    };
                let mut updated = invalid!(
                    admin_provider_endpoints_pure::apply_admin_provider_endpoint_update_fields(
                        existing,
                        |field| fields.contains(field),
                        |field| fields.is_null(field),
                        &update_fields,
                    )
                );
                updated.api_format = signature.to_string();
                updated.api_family = Some(api_family.to_string());
                updated.endpoint_kind = Some(endpoint_kind.to_string());
                updated
            } else {
                invalid!(
                    admin_provider_endpoints_pure::build_admin_provider_endpoint_record(
                        Uuid::new_v4().to_string(),
                        provider.id.clone(),
                        signature.to_string(),
                        api_family.to_string(),
                        endpoint_kind.to_string(),
                        invalid!(normalize_admin_base_url(&imported_endpoint.base_url)),
                        imported_endpoint.custom_path,
                        prepare_imported_secret_safe_header_rules(
                            None,
                            imported_endpoint.header_rules,
                            credentials_not_exported,
                        ),
                        prepare_imported_secret_safe_body_rules(
                            None,
                            imported_endpoint.body_rules,
                            credentials_not_exported,
                        ),
                        imported_endpoint.max_retries.unwrap_or(2),
                        prepare_imported_secret_safe_json(
                            None,
                            imported_endpoint.config,
                            credentials_not_exported,
                        ),
                        prepare_imported_secret_safe_proxy(
                            None,
                            imported_endpoint.proxy,
                            credentials_not_exported,
                            &node_id_map,
                        ),
                        prepare_imported_secret_safe_json(
                            None,
                            imported_endpoint.format_acceptance_config,
                            credentials_not_exported,
                        ),
                        0,
                    )
                )
            };
            existing_endpoints_by_format.insert(normalized_api_format, endpoint);
        }

        let endpoint_formats = existing_endpoints_by_format
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>();
        let mut existing_keys = match keys_by_provider.remove(&provider_name) {
            Some(keys) => keys,
            None => {
                ProviderHost::list_provider_catalog_keys_by_provider_ids(
                    state,
                    std::slice::from_ref(&provider.id),
                )
                .await?
            }
        };
        let imported_keys = routed!(
            parse_admin_system_config_nested_array::<ImportedProviderKey>(raw_provider, "api_keys")
        );
        let mut imported_credential_identities = BTreeSet::new();
        for imported_key_item in imported_keys {
            let (raw_key, imported_key) = imported_key_item.into_parts();
            let (normalized_api_formats, _) =
                normalize_import_key_formats(&imported_key, &endpoint_formats);
            if normalized_api_formats.is_empty() {
                continue;
            }
            let normalized_auth_config = invalid!(normalize_import_auth_config(
                imported_key.auth_config.clone()
            ));
            let auth_type = imported_key_auth_type(&imported_key);
            let credentials_not_exported = invalid!(
                validate_imported_provider_key_credential_state(&imported_key)
            );
            if imported_provider_credential_identity(
                &imported_key,
                &auth_type,
                normalized_auth_config.as_ref(),
            )
            .is_some_and(|identity| !imported_credential_identities.insert(identity))
            {
                return Ok(Err(invalid_request(format!(
                    "Provider '{provider_name}' 的凭据在导入文档中重复"
                ))));
            }
            let normalized_raw_key = normalize_import_key_raw_payload(
                &raw_key,
                &auth_type,
                &normalized_api_formats,
                normalized_auth_config.clone(),
                credentials_not_exported,
            );
            let existing_key_index = if credentials_not_exported {
                build_import_key_match_name(&imported_key).and_then(|target_name| {
                    existing_keys.iter().position(|existing_key| {
                        existing_key
                            .auth_type
                            .trim()
                            .eq_ignore_ascii_case(&auth_type)
                            && existing_key.name == target_name
                    })
                })
            } else {
                invalid!(find_imported_provider_key_index(
                    state,
                    &imported_key,
                    &auth_type,
                    normalized_auth_config.as_ref(),
                    &existing_keys,
                ))
            };
            if credentials_not_exported && existing_key_index.is_none() {
                continue;
            }
            if existing_key_index.is_some() && merge_mode == AdminImportMergeMode::Skip {
                continue;
            }
            let mut record = if let Some(existing_index) = existing_key_index {
                if merge_mode == AdminImportMergeMode::Error {
                    return Ok(Err(invalid_request(format!(
                        "Provider '{provider_name}' 中存在重复 Key"
                    ))));
                }
                let patch = AdminProviderKeyUpdatePatch::from_object(normalized_raw_key)
                    .map_err(|_| "Provider Key 配置格式无效".to_string());
                let patch = invalid!(patch);
                let mut record =
                    invalid!(build_admin_update_provider_key_record_with_existing_keys(
                        &AdminAppState::new(state),
                        &provider,
                        &existing_keys[existing_index],
                        &existing_keys,
                        patch,
                    ));
                if credentials_not_exported {
                    record.encrypted_api_key =
                        existing_keys[existing_index].encrypted_api_key.clone();
                    record.encrypted_auth_config =
                        existing_keys[existing_index].encrypted_auth_config.clone();
                }
                record
            } else {
                invalid!(prevalidate_imported_provider_key_uniqueness(
                    state,
                    &imported_key,
                    &auth_type,
                    normalized_auth_config.as_ref(),
                    &existing_keys,
                ));
                let payload = serde_json::from_value::<AdminProviderKeyCreateRequest>(
                    Value::Object(normalized_raw_key),
                )
                .map_err(|_| "Provider Key 配置格式无效".to_string());
                invalid!(
                    aether_domain_provider::write::keys::build_admin_create_provider_key_record(
                        &AdminAppState::new(state),
                        &provider,
                        invalid!(payload)
                    )
                    .await
                )
            };
            if auth_type == "oauth" {
                invalid!(apply_imported_oauth_key_credentials(
                    state,
                    &provider.provider_type,
                    None,
                    &raw_key,
                    normalized_auth_config.as_ref(),
                    &mut record,
                ));
            }
            if existing_key_index.is_none() || merge_mode != AdminImportMergeMode::Skip {
                invalid!(normalize_json_object(
                    imported_key.global_priority_by_format.clone(),
                    "global_priority_by_format",
                ));
                invalid!(normalize_json_object(
                    imported_key.fingerprint.clone(),
                    "fingerprint",
                ));
            }
            if let Some(index) = existing_key_index {
                existing_keys[index] = record;
            } else {
                existing_keys.push(record);
            }
        }

        let imported_models = routed!(parse_admin_system_config_nested_array::<
            ImportedProviderModel,
        >(raw_provider, "models"));
        let mut existing_models_by_name = match models_by_provider.remove(&provider_name) {
            Some(models) => models,
            None => crate::export::list_all_admin_provider_models_for_system_transfer(
                state,
                &provider.id,
            )
            .await?
            .into_iter()
            .map(|model| {
                (
                    model.provider_model_name.clone(),
                    (model.id.clone(), Some(model)),
                )
            })
            .collect::<BTreeMap<_, _>>(),
        };
        for imported_model_item in imported_models {
            let imported_model = imported_model_item.value;
            let Some(global_model_name) = imported_model
                .global_model_name
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            let Some((global_model_id, _)) = global_models_by_name.get(global_model_name) else {
                continue;
            };
            let provider_model_name = invalid!(trim_required(
                &imported_model.provider_model_name,
                "provider_model_name",
            ));
            if existing_models_by_name.contains_key(&provider_model_name) {
                if merge_mode == AdminImportMergeMode::Error {
                    return Ok(Err(invalid_request(format!(
                        "Model '{provider_model_name}' 已存在于 Provider '{provider_name}'"
                    ))));
                }
                if merge_mode == AdminImportMergeMode::Skip {
                    continue;
                }
            }
            let existing_model = existing_models_by_name
                .get(&provider_model_name)
                .and_then(|(_, model)| model.as_ref());
            invalid!(build_import_provider_model_record(
                &provider.id,
                existing_models_by_name
                    .get(&provider_model_name)
                    .map(|(id, _)| id.as_str()),
                existing_model,
                global_model_id,
                &imported_model,
                credentials_not_exported,
            ));
            existing_models_by_name
                .entry(provider_model_name)
                .or_insert_with(|| (Uuid::new_v4().to_string(), None));
        }

        providers_by_name.insert(provider_name.clone(), provider);
        endpoints_by_provider.insert(provider_name.clone(), existing_endpoints_by_format);
        keys_by_provider.insert(provider_name.clone(), existing_keys);
        models_by_provider.insert(provider_name, existing_models_by_name);
    }

    if let Some(imported_ldap) = imported_ldap.filter(|_| state.has_auth_module_writer()) {
        let ldap_config = imported_ldap.value;
        let existing = state.get_ldap_module_config().await?;
        let server_url = invalid!(trim_required(&ldap_config.server_url, "LDAP 服务器地址"));
        let server_url = invalid!(normalize_ldap_transport_server_url(
            &server_url,
            ldap_config.use_starttls,
        )
        .ok_or_else(|| {
            "LDAP 服务器地址必须使用 ldaps://，或在启用 StartTLS 时使用 ldap://；不得包含凭据、查询参数或片段"
                .to_string()
        }));
        let bind_dn = invalid!(trim_required(&ldap_config.bind_dn, "绑定 DN"));
        let base_dn = invalid!(trim_required(&ldap_config.base_dn, "Base DN"));
        if !ldap_distinguished_name_is_valid(&bind_dn)
            || !ldap_distinguished_name_is_valid(&base_dn)
        {
            return Ok(Err(invalid_request(
                "LDAP 绑定 DN 或 Base DN 格式无效或过长",
            )));
        }
        let user_search_filter = invalid!(trim_required(
            ldap_config
                .user_search_filter
                .as_deref()
                .unwrap_or("(uid={username})"),
            "搜索过滤器",
        ));
        if !ldap_search_filter_is_valid(&user_search_filter) {
            return Ok(Err(invalid_request(
                "LDAP 搜索过滤器格式无效，必须包含 {username} 且使用有限的括号结构",
            )));
        }
        let username_attr = invalid!(trim_required(
            ldap_config.username_attr.as_deref().unwrap_or("uid"),
            "用户名属性",
        ));
        let email_attr = invalid!(trim_required(
            ldap_config.email_attr.as_deref().unwrap_or("mail"),
            "邮箱属性",
        ));
        let display_name_attr = invalid!(trim_required(
            ldap_config.display_name_attr.as_deref().unwrap_or("cn"),
            "显示名称属性",
        ));
        if [
            username_attr.as_str(),
            email_attr.as_str(),
            display_name_attr.as_str(),
        ]
        .into_iter()
        .any(|attribute| !ldap_attribute_description_is_valid(attribute))
        {
            return Ok(Err(invalid_request(
                "LDAP 用户名、邮箱或显示名称属性格式无效",
            )));
        }
        let connect_timeout = ldap_config.connect_timeout.unwrap_or(10);
        if !(1..=60).contains(&connect_timeout) {
            return Ok(Err(invalid_request(
                "LDAP connect_timeout 必须在 1 到 60 秒之间",
            )));
        }
        let config = StoredLdapModuleConfig {
            server_url,
            bind_dn,
            // Password mutation is explicit and separate from the replacement snapshot.
            // In particular, Preserve never copies a previously read ciphertext here.
            bind_password_encrypted: None,
            base_dn,
            user_search_filter: Some(user_search_filter),
            username_attr: Some(username_attr),
            email_attr: Some(email_attr),
            display_name_attr: Some(display_name_attr),
            is_enabled: ldap_config.is_enabled,
            is_exclusive: ldap_config.is_exclusive,
            use_starttls: ldap_config.use_starttls,
            connect_timeout: Some(connect_timeout),
        };
        let bind_password = ldap_config
            .bind_password
            .as_deref()
            .map(str::trim)
            .map(ToOwned::to_owned);
        if bind_password
            .as_deref()
            .is_some_and(is_imported_redacted_secret)
        {
            return Ok(Err(invalid_request("LDAP 脱敏占位符不能作为绑定密码导入")));
        }
        let bind_password_update = match bind_password {
            Some(password) if password.is_empty() => LdapBindPasswordUpdate::Clear,
            Some(password) => LdapBindPasswordUpdate::Set(invalid!(
                aether_system_config::encrypt_ldap_bind_password(state, &config, &password)
                    .ok_or_else(|| {
                        "LDAP 绑定密码加密失败，请检查 Rust 数据加密配置".to_string()
                    })
            )),
            None => LdapBindPasswordUpdate::Preserve,
        };
        if matches!(&bind_password_update, LdapBindPasswordUpdate::Preserve) {
            if let Some(existing) = existing.as_ref() {
                if existing
                    .bind_password_encrypted
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                {
                    let binding_matches = invalid!(
                        aether_system_config::ldap_bind_password_binding_matches(existing, &config,)
                    );
                    if !binding_matches {
                        return Ok(Err(invalid_request(
                            "导入 LDAP 时修改了服务器、StartTLS、bind DN 或 Base DN，必须提供绑定密码",
                        )));
                    }
                }
            }
        }
        let will_have_password = match &bind_password_update {
            LdapBindPasswordUpdate::Set(ciphertext) => !ciphertext.trim().is_empty(),
            LdapBindPasswordUpdate::Clear => false,
            LdapBindPasswordUpdate::Preserve => existing
                .as_ref()
                .and_then(|config| config.bind_password_encrypted.as_deref())
                .map(str::trim)
                .is_some_and(|value| !value.is_empty()),
        };
        if existing.is_none() && !matches!(&bind_password_update, LdapBindPasswordUpdate::Set(_)) {
            return Ok(Err(invalid_request("首次配置 LDAP 时必须设置绑定密码")));
        }
        if ldap_config.is_exclusive && !ldap_config.is_enabled {
            return Ok(Err(invalid_request(
                "仅允许 LDAP 登录 需要先启用 LDAP 认证",
            )));
        }
        if ldap_config.is_enabled && !will_have_password {
            return Ok(Err(invalid_request("启用 LDAP 认证 需要先设置绑定密码")));
        }
        if ldap_config.is_enabled && ldap_config.is_exclusive {
            let admin_count = state
                .count_active_local_admin_users_with_valid_password()
                .await?;
            if admin_count < 1 {
                return Ok(Err(invalid_request(
                    "启用 LDAP 独占模式前，必须至少保留 1 个有效的本地管理员账户（含有效密码）作为紧急恢复通道",
                )));
            }
        }
        if existing.is_some() && merge_mode == AdminImportMergeMode::Error {
            return Ok(Err(invalid_request("LDAP 配置已存在")));
        }
    }

    let existing_oauth_providers = state.data_list_oauth_provider_configs().await?;
    let existing_oauth_by_type = existing_oauth_providers
        .iter()
        .map(|provider| (provider.provider_type.clone(), provider))
        .collect::<BTreeMap<_, _>>();
    let mut oauth_provider_types = existing_oauth_by_type
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>();
    for imported_oauth_item in imported_oauth_providers {
        let oauth_provider = imported_oauth_item.value;
        let provider_type = invalid!(trim_required(
            &oauth_provider.provider_type,
            "provider_type",
        ));
        if oauth_provider_types.contains(&provider_type) {
            match merge_mode {
                AdminImportMergeMode::Skip => continue,
                AdminImportMergeMode::Error => {
                    return Ok(Err(invalid_request(format!(
                        "OAuth Provider '{provider_type}' 已存在"
                    ))));
                }
                AdminImportMergeMode::Overwrite => {}
            }
        }
        // Construct and validate the complete record before sealing the secret.  The
        // envelope binding includes client_id, redirect URI, and endpoint overrides;
        // sealing against provider_type alone would allow a secret to be replayed after
        // those fields change.
        let mut record = invalid!(build_imported_oauth_provider_record(
            &oauth_provider,
            EncryptedSecretUpdate::Preserve,
        ));
        let client_secret_update = match oauth_provider.client_secret.as_deref().map(str::trim) {
            Some(secret) if is_imported_redacted_secret(secret) => EncryptedSecretUpdate::Preserve,
            Some(secret) if !secret.is_empty() => EncryptedSecretUpdate::Set(invalid!(
                aether_system_config::seal_identity_oauth_provider_client_secret(
                    state, &record, secret,
                )
                .map_err(str::to_string)
            )),
            _ => EncryptedSecretUpdate::Preserve,
        };
        record.client_secret_encrypted = client_secret_update;
        if matches!(
            &record.client_secret_encrypted,
            EncryptedSecretUpdate::Preserve
        ) {
            if let Some(existing) = existing_oauth_by_type.get(&provider_type) {
                if existing
                    .client_secret_encrypted
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                {
                    let binding_matches = invalid!(
                        aether_system_config::identity_oauth_provider_secret_binding_matches(
                            existing, &record,
                        )
                    );
                    if !binding_matches {
                        return Ok(Err(invalid_request(
                            "导入 OAuth Provider 时修改了 Client ID、端点或 redirect_uri，必须提供 client_secret",
                        )));
                    }
                }
            }
        }
        oauth_provider_types.insert(provider_type);
    }

    let mut referral_settings = serde_json::Map::new();
    for imported_config_item in imported_system_configs {
        let config = imported_config_item.value;
        let normalized_key = normalize_imported_system_config_key(&config.key);
        if credentials_not_exported
            && (is_sensitive_admin_system_config_key(&normalized_key)
                || is_interactive_export_private_system_config_key(&normalized_key))
        {
            continue;
        }
        let exists = existing_system_config_keys.contains(&normalized_key);
        match (exists, merge_mode) {
            (true, AdminImportMergeMode::Skip) => continue,
            (true, AdminImportMergeMode::Error) => {
                return Ok(Err(invalid_request(format!(
                    "SystemConfig '{normalized_key}' 已存在"
                ))));
            }
            _ => {}
        }
        let request_body = serde_json::to_vec(&json!({
            "value": config.value,
            "description": config.description,
        }))
        .map_err(|err| ContractError::Internal(err.to_string()))?;
        let update = routed!(parse_admin_system_config_update(&config.key, &request_body));
        if is_referral_settings_key(&normalized_key) {
            referral_settings.insert(update.normalized_key.clone(), update.value.clone());
        }
        if is_sensitive_admin_system_config_key(&update.normalized_key)
            && update.value.as_str().is_some_and(|raw| !raw.is_empty())
        {
            let Some(_) = aether_system_config::encrypt_system_config_secret(
                state,
                &update.normalized_key,
                update
                    .value
                    .as_str()
                    .expect("sensitive imported config value was a string"),
            ) else {
                return Ok(Err((
                    http::StatusCode::SERVICE_UNAVAILABLE,
                    json!({ "detail": "系统配置写入需要可用的加密密钥" }),
                )));
            };
        }
        existing_system_config_keys.insert(normalized_key);
    }

    if !referral_settings.is_empty() {
        validate_referral_settings_overlay(state, &referral_settings).await?;
    }
    Ok(Ok(()))
}

pub(crate) async fn prevalidate_admin_system_users_import<H: SystemTransferHost>(
    state: &H,
    request_body: &[u8],
    operator_id: Option<&str>,
    mode: SystemImportMode,
) -> Result<Result<(), (http::StatusCode, Value)>, ContractError> {
    macro_rules! invalid {
        ($expr:expr) => {
            match $expr {
                Ok(value) => value,
                Err(detail) => return Ok(Err(invalid_request(detail))),
            }
        };
    }

    let root = match serde_json::from_slice::<Value>(request_body) {
        Ok(Value::Object(map)) => map,
        _ => return Ok(Err(invalid_request("请求数据验证失败"))),
    };
    let merge_mode = match serde_json::from_value::<AdminImportMergeMode>(
        root.get("merge_mode").cloned().unwrap_or(Value::Null),
    ) {
        Ok(value) => value,
        Err(_) => {
            return Ok(Err(invalid_request(
                "merge_mode 仅支持 skip / overwrite / error",
            )))
        }
    };
    let _users_export_version = invalid!(validate_imported_system_users_export_version(
        root.get("version")
    ));
    let empty = Vec::new();
    let users = match root.get("users") {
        Some(Value::Array(items)) => items,
        Some(_) => return Ok(Err(invalid_request("users 必须是数组"))),
        None => &empty,
    };
    let standalone_keys = match root.get("standalone_keys") {
        Some(Value::Array(items)) => items,
        Some(_) => return Ok(Err(invalid_request("standalone_keys 必须是数组"))),
        None => &empty,
    };
    let imported_user_groups = match root.get("user_groups") {
        Some(Value::Array(items)) => items,
        Some(_) => return Ok(Err(invalid_request("user_groups 必须是数组"))),
        None => &empty,
    };
    // Aggregate rollback restores identity/configuration only. Runtime usage rows are left
    // untouched so a request that completes concurrently cannot be overwritten by the
    // checkpoint. Skip both parsing and conflict validation in this mode; the rollback body
    // also strips these fields before it reaches the regular importer.
    let usage_aggregate_snapshot = if mode.is_rollback_checkpoint() {
        AdminSystemUsageAggregateSnapshot::default()
    } else {
        let supplemental = invalid!(build_imported_user_usage_total_aggregates(
            users,
            root.get("exported_at")
        ));
        let snapshot = invalid!(build_imported_usage_aggregate_snapshot(
            root.get("usage_aggregates"),
            &supplemental,
        ));
        invalid!(validate_imported_usage_aggregate_storage(&snapshot));
        snapshot
    };

    let default_group_id = state.effective_default_user_group_id().await?;
    let mut groups_by_name = state
        .list_user_groups()
        .await?
        .into_iter()
        .map(|group| {
            (
                aether_data_contracts::repository::users::normalize_user_group_name(&group.name)
                    .to_ascii_lowercase(),
                group,
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut imported_group_id_map = BTreeMap::<String, String>::new();
    let mut imported_group_name_map = BTreeMap::<String, String>::new();
    for (index, raw_group) in imported_user_groups.iter().enumerate() {
        let group = invalid!(imported_object_field(
            raw_group,
            &format!("user_groups[{index}]"),
        ));
        let (export_id, normalized_name, record) = invalid!(build_imported_user_group_record(
            group,
            &format!("user_groups[{index}]")
        ));
        if default_group_id
            .as_deref()
            .is_some_and(|group_id| export_id.as_deref() == Some(group_id))
            || normalized_name == "default"
        {
            if let Some(default_group_id) = default_group_id.as_ref() {
                if let Some(export_id) = export_id {
                    imported_group_id_map.insert(export_id, default_group_id.clone());
                }
                imported_group_name_map.insert(normalized_name, default_group_id.clone());
            }
            continue;
        }
        let existing_by_id = mode
            .is_rollback_checkpoint()
            .then(|| {
                export_id.as_deref().and_then(|export_id| {
                    groups_by_name.values().find(|group| group.id == export_id)
                })
            })
            .flatten();
        if mode.is_rollback_checkpoint() && export_id.is_some() && existing_by_id.is_none() {
            return Ok(Err(invalid_request(format!(
                "回滚检查点用户组 '{}' 不存在；拒绝按名称匹配",
                export_id.as_deref().unwrap_or_default()
            ))));
        }
        if let Some(existing) = existing_by_id.or_else(|| groups_by_name.get(&normalized_name)) {
            if merge_mode == AdminImportMergeMode::Error {
                return Ok(Err(invalid_request(format!(
                    "用户组 '{}' 已存在",
                    existing.name
                ))));
            }
            if let Some(export_id) = export_id {
                imported_group_id_map.insert(export_id, existing.id.clone());
            }
            imported_group_name_map.insert(normalized_name, existing.id.clone());
        } else {
            let synthetic_id = format!("prevalidated-group-{index}");
            let stored = aether_data_contracts::repository::users::StoredUserGroup::new(
                synthetic_id.clone(),
                record.name.clone(),
                normalized_name.clone(),
                record.description.clone(),
                record.priority,
                record.allowed_providers.clone().map(Value::from),
                record.allowed_providers_mode.clone(),
                record.allowed_api_formats.clone().map(Value::from),
                record.allowed_api_formats_mode.clone(),
                record.allowed_models.clone().map(Value::from),
                record.allowed_models_mode.clone(),
                record.rate_limit,
                record.rate_limit_mode.clone(),
                None,
                None,
            )
            .map_err(|err| ContractError::Internal(err.to_string()))?;
            if let Some(export_id) = export_id {
                imported_group_id_map.insert(export_id, synthetic_id.clone());
            }
            imported_group_name_map.insert(normalized_name.clone(), synthetic_id);
            groups_by_name.insert(normalized_name, stored);
        }
    }

    let standalone_owner_id = match operator_id {
        Some(candidate) => match UsersHost::find_user_auth_by_id(state, candidate).await? {
            Some(user) if aether_domain_users::is_full_admin_role(&user.role) => Some(user.id),
            _ => None,
        },
        None => None,
    };
    let mut simulated_users_by_id = BTreeMap::<String, SimulatedImportedUser>::new();
    let mut simulated_email_owners = BTreeMap::<String, String>::new();
    let mut simulated_username_owners = BTreeMap::<String, String>::new();
    let mut released_emails = BTreeSet::<String>::new();
    let mut released_usernames = BTreeSet::<String>::new();
    let mut api_keys_by_hash = BTreeMap::<String, SimulatedImportedApiKey>::new();
    let mut imported_api_key_hashes = BTreeSet::<String>::new();
    let mut imported_user_id_map = BTreeMap::<String, String>::new();
    let mut imported_api_key_id_map = BTreeMap::<String, String>::new();
    for user in state.list_export_users().await? {
        replace_simulated_imported_user(
            &mut simulated_users_by_id,
            &mut simulated_email_owners,
            &mut simulated_username_owners,
            &mut released_emails,
            &mut released_usernames,
            SimulatedImportedUser {
                id: user.id,
                email: user.email,
                username: user.username,
                role: user.role,
                existed_before_import: true,
            },
        );
    }
    if let Some(users) = state.host_local_auth_users() {
        for user in users {
            replace_simulated_imported_user(
                &mut simulated_users_by_id,
                &mut simulated_email_owners,
                &mut simulated_username_owners,
                &mut released_emails,
                &mut released_usernames,
                simulated_imported_user_from_auth_record(&user),
            );
        }
    }
    for record in state
        .data_list_auth_api_key_export_standalone_records()
        .await?
    {
        let simulated = SimulatedImportedApiKey {
            owner_id: record.user_id,
            is_standalone: true,
            target_id: record.api_key_id.clone(),
            existed_before_import: true,
        };
        api_keys_by_hash.insert(record.key_hash, simulated.clone());
        if mode.is_rollback_checkpoint() {
            api_keys_by_hash
                .entry(imported_api_key_tombstone(&record.api_key_id))
                .or_insert(simulated);
        }
    }
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);

    for (index, raw_user) in users.iter().enumerate() {
        let user = invalid!(imported_object_field(raw_user, &format!("users[{index}]")));
        let source_user_id = invalid!(imported_optional_string(user.get("id")));
        invalid!(validate_rollback_user_source_id(
            mode,
            source_user_id.as_deref(),
        ));
        let Some(role) = invalid!(normalize_imported_system_user_role(user.get("role"), mode))
        else {
            invalid!(imported_optional_string(user.get("email")));
            invalid!(imported_optional_string(user.get("username")));
            continue;
        };
        let email = invalid!(imported_optional_string(user.get("email")))
            .map(|value| value.to_ascii_lowercase());
        let username = invalid!(imported_optional_string(user.get("username")))
            .or_else(|| {
                email.as_ref().map(|value| {
                    value
                        .split('@')
                        .next()
                        .unwrap_or(value.as_str())
                        .to_string()
                })
            })
            .unwrap_or_else(|| format!("imported-user-{index}"));
        invalid!(imported_optional_bool(user.get("email_verified")));
        invalid!(resolve_imported_password_hash(user));
        let group_ids = invalid!(resolve_imported_user_group_ids(
            user,
            &imported_group_id_map,
            &imported_group_name_map,
            &groups_by_name,
        ));
        if user.contains_key("group_ids") || user.contains_key("group_names") {
            let group_ids =
                UsersHost::include_default_user_group_ids_for_role(state, &group_ids, "user")
                    .await?;
            let known_group_ids = groups_by_name
                .values()
                .map(|group| group.id.as_str())
                .collect::<BTreeSet<_>>();
            if group_ids
                .iter()
                .any(|group_id| !known_group_ids.contains(group_id.as_str()))
            {
                return Ok(Err(invalid_request(format!(
                    "用户 '{}' 的用户组不存在",
                    email.clone().unwrap_or(username.clone())
                ))));
            }
        }
        invalid!(imported_optional_bool(user.get("is_active")));
        invalid!(imported_optional_json_object(
            user.get("model_capability_settings"),
            "model_capability_settings",
        ));
        invalid!(
            imported_optional_json_object(user.get("feature_settings"), "feature_settings",)
                .and_then(normalize_admin_feature_settings)
        );
        let wallet = match user.get("wallet") {
            Some(Value::Object(map)) => Some(map),
            Some(Value::Null) | None => None,
            Some(_) => return Ok(Err(invalid_request("wallet 必须是对象"))),
        };
        if let Some(wallet) = wallet {
            invalid!(normalize_imported_wallet_target(Some(wallet), false));
        }

        // Rollback checkpoints originate from this deployment and carry stable user IDs.
        // Never fall back to mutable email/username fields: if the checkpoint ID disappeared
        // concurrently, guessing could overwrite an unrelated user.
        let existing_user = if mode.is_rollback_checkpoint() {
            let mut existing = source_user_id
                .as_deref()
                .and_then(|user_id| simulated_users_by_id.get(user_id).cloned());
            if existing.is_none() {
                if let Some(source_user_id) = source_user_id.as_deref() {
                    if let Some(record) =
                        UsersHost::find_user_auth_by_id(state, source_user_id).await?
                    {
                        let simulated = simulated_imported_user_from_auth_record(&record);
                        replace_simulated_imported_user(
                            &mut simulated_users_by_id,
                            &mut simulated_email_owners,
                            &mut simulated_username_owners,
                            &mut released_emails,
                            &mut released_usernames,
                            simulated.clone(),
                        );
                        existing = Some(simulated);
                    }
                }
            }
            if existing.is_none() {
                let source_user_id = source_user_id.as_deref().unwrap_or_default();
                return Ok(Err(invalid_request(format!(
                    "回滚检查点用户 '{source_user_id}' 不存在；拒绝按 email/username 匹配"
                ))));
            }
            existing
        } else {
            let mut existing_user = None;
            if let Some(email) = email.as_deref() {
                if let Some(user_id) = simulated_imported_user_id_by_identifier(
                    &simulated_email_owners,
                    &simulated_username_owners,
                    email,
                ) {
                    existing_user = simulated_users_by_id.get(&user_id).cloned();
                } else if !released_emails.contains(email) && !released_usernames.contains(email) {
                    if let Some(record) = state.find_user_auth_by_identifier(email).await? {
                        let simulated = simulated_imported_user_from_auth_record(&record);
                        replace_simulated_imported_user(
                            &mut simulated_users_by_id,
                            &mut simulated_email_owners,
                            &mut simulated_username_owners,
                            &mut released_emails,
                            &mut released_usernames,
                            simulated.clone(),
                        );
                        existing_user = Some(simulated);
                    }
                }
            }
            if existing_user.is_none() {
                if let Some(user_id) = simulated_imported_user_id_by_identifier(
                    &simulated_email_owners,
                    &simulated_username_owners,
                    &username,
                ) {
                    existing_user = simulated_users_by_id.get(&user_id).cloned();
                } else if !released_emails.contains(&username)
                    && !released_usernames.contains(&username)
                {
                    if let Some(record) = state.find_user_auth_by_identifier(&username).await? {
                        let simulated = simulated_imported_user_from_auth_record(&record);
                        replace_simulated_imported_user(
                            &mut simulated_users_by_id,
                            &mut simulated_email_owners,
                            &mut simulated_username_owners,
                            &mut released_emails,
                            &mut released_usernames,
                            simulated.clone(),
                        );
                        existing_user = Some(simulated);
                    }
                }
            }
            existing_user
        };

        let label = email.clone().unwrap_or(username.clone());
        let simulated_user = if let Some(existing) = existing_user {
            if imported_existing_user_is_protected(&existing.role, mode) {
                continue;
            }
            match merge_mode {
                AdminImportMergeMode::Skip => continue,
                AdminImportMergeMode::Error => {
                    return Ok(Err(invalid_request(format!("用户 '{label}' 已存在"))));
                }
                AdminImportMergeMode::Overwrite => {}
            }
            if let Some(email) = email.as_deref() {
                let taken_in_simulation = simulated_email_owners
                    .get(email)
                    .is_some_and(|owner_id| owner_id != &existing.id);
                let taken_in_database = !released_emails.contains(email)
                    && state
                        .is_other_user_auth_email_taken(email, &existing.id)
                        .await?;
                if taken_in_simulation || taken_in_database {
                    return Ok(Err(invalid_request(format!("邮箱已存在: {email}"))));
                }
            }
            let username_taken_in_simulation = simulated_username_owners
                .get(&username)
                .is_some_and(|owner_id| owner_id != &existing.id);
            let username_taken_in_database = !released_usernames.contains(&username)
                && state
                    .is_other_user_auth_username_taken(&username, &existing.id)
                    .await?;
            if username_taken_in_simulation || username_taken_in_database {
                return Ok(Err(invalid_request(format!("用户名已存在: {username}"))));
            }
            SimulatedImportedUser {
                id: existing.id,
                email: email.clone().or(existing.email),
                username,
                role,
                existed_before_import: existing.existed_before_import,
            }
        } else {
            if email.as_ref().is_some_and(|email| {
                simulated_email_owners.contains_key(email)
                    || (!released_emails.contains(email)
                        && simulated_username_owners.contains_key(email))
            }) || simulated_username_owners.contains_key(&username)
            {
                return Ok(Err(invalid_request(format!("用户 '{label}' 已存在"))));
            }
            SimulatedImportedUser {
                id: format!("prevalidated-user-{index}"),
                email,
                username,
                role,
                existed_before_import: false,
            }
        };
        let user_id = simulated_user.id.clone();
        let existed_before_import = simulated_user.existed_before_import;
        replace_simulated_imported_user(
            &mut simulated_users_by_id,
            &mut simulated_email_owners,
            &mut simulated_username_owners,
            &mut released_emails,
            &mut released_usernames,
            simulated_user,
        );
        if let Some(source_user_id) = source_user_id {
            invalid!(insert_imported_id_mapping(
                &mut imported_user_id_map,
                source_user_id,
                user_id.clone(),
                "users[].id",
            ));
        }

        if existed_before_import {
            for record in state
                .data_list_auth_api_key_export_records_by_user_ids(std::slice::from_ref(&user_id))
                .await?
                .into_iter()
                .filter(|record| !record.is_standalone)
            {
                let simulated = SimulatedImportedApiKey {
                    owner_id: user_id.clone(),
                    is_standalone: false,
                    target_id: record.api_key_id.clone(),
                    existed_before_import: true,
                };
                api_keys_by_hash
                    .entry(record.key_hash)
                    .or_insert_with(|| simulated.clone());
                if mode.is_rollback_checkpoint() {
                    api_keys_by_hash
                        .entry(imported_api_key_tombstone(&record.api_key_id))
                        .or_insert(simulated);
                }
            }
        }

        let imported_api_keys = match user.get("api_keys") {
            Some(Value::Array(items)) => items,
            Some(_) => return Ok(Err(invalid_request("api_keys 必须是数组"))),
            None => &empty,
        };
        for (key_index, raw_key) in imported_api_keys.iter().enumerate() {
            let key = invalid!(imported_object_field(
                raw_key,
                &format!("users[{index}].api_keys[{key_index}]"),
            ));
            invalid!(prevalidate_imported_auth_api_key(state, key));
            let source_api_key_id = invalid!(imported_optional_string(key.get("api_key_id")));
            let Some(key_material) =
                invalid!(resolve_imported_system_user_api_key_material(state, key))
            else {
                continue;
            };
            let key_hash = key_material.key_hash;
            if !imported_api_key_hashes.insert(key_hash.clone()) {
                return Ok(Err(invalid_request("API Key 在导入文档中重复")));
            }
            if !api_keys_by_hash.contains_key(&key_hash) {
                if let Some(snapshot) = state
                    .read_auth_api_key_snapshot_by_key_hash_strong(&key_hash, now_unix_secs)
                    .await
                    .map_err(|err| ContractError::Internal(err.to_string()))?
                {
                    api_keys_by_hash.insert(
                        key_hash.clone(),
                        SimulatedImportedApiKey {
                            owner_id: snapshot.user_id,
                            is_standalone: snapshot.api_key_is_standalone,
                            target_id: snapshot.api_key_id,
                            existed_before_import: true,
                        },
                    );
                }
            }
            if let Some(existing_key) = api_keys_by_hash.get(&key_hash) {
                if existing_key.owner_id != user_id || existing_key.is_standalone {
                    return Ok(Err(invalid_request(
                        "API Key 已存在且属于其他用户或独立余额 Key",
                    )));
                }
                if merge_mode == AdminImportMergeMode::Error {
                    return Ok(Err(invalid_request(format!(
                        "用户 '{label}' 的 API Key 已存在"
                    ))));
                }
                if merge_mode == AdminImportMergeMode::Overwrite {
                    if let Some(source_api_key_id) = source_api_key_id {
                        invalid!(insert_imported_id_mapping(
                            &mut imported_api_key_id_map,
                            source_api_key_id,
                            existing_key.target_id.clone(),
                            "api_key_id",
                        ));
                    }
                }
            } else {
                let target_id = format!("prevalidated-api-key-{index}-{key_index}");
                if let Some(source_api_key_id) = source_api_key_id {
                    invalid!(insert_imported_id_mapping(
                        &mut imported_api_key_id_map,
                        source_api_key_id,
                        target_id.clone(),
                        "api_key_id",
                    ));
                }
                api_keys_by_hash.insert(
                    key_hash,
                    SimulatedImportedApiKey {
                        owner_id: user_id.clone(),
                        is_standalone: false,
                        target_id,
                        existed_before_import: false,
                    },
                );
            }
        }
    }

    if let Some(standalone_owner_id) = standalone_owner_id {
        for (index, raw_key) in standalone_keys.iter().enumerate() {
            let key = invalid!(imported_object_field(
                raw_key,
                &format!("standalone_keys[{index}]"),
            ));
            invalid!(prevalidate_imported_auth_api_key(state, key));
            let source_api_key_id = invalid!(imported_optional_string(key.get("api_key_id")));
            let Some(key_material) =
                invalid!(resolve_imported_system_user_api_key_material(state, key))
            else {
                continue;
            };
            let key_hash = key_material.key_hash;
            if !imported_api_key_hashes.insert(key_hash.clone()) {
                return Ok(Err(invalid_request("API Key 在导入文档中重复")));
            }
            let wallet = match key.get("wallet") {
                Some(Value::Object(map)) => Some(map),
                Some(Value::Null) | None => None,
                Some(_) => return Ok(Err(invalid_request("wallet 必须是对象"))),
            };
            let unlimited = invalid!(imported_optional_bool(key.get("unlimited"))).unwrap_or(false);
            if let Some(wallet) = wallet {
                invalid!(normalize_imported_wallet_target(Some(wallet), unlimited));
            }
            if !api_keys_by_hash.contains_key(&key_hash) {
                if let Some(snapshot) = state
                    .read_auth_api_key_snapshot_by_key_hash_strong(&key_hash, now_unix_secs)
                    .await
                    .map_err(|err| ContractError::Internal(err.to_string()))?
                {
                    api_keys_by_hash.insert(
                        key_hash.clone(),
                        SimulatedImportedApiKey {
                            owner_id: snapshot.user_id,
                            is_standalone: snapshot.api_key_is_standalone,
                            target_id: snapshot.api_key_id,
                            existed_before_import: true,
                        },
                    );
                }
            }
            if let Some(existing_key) = api_keys_by_hash.get(&key_hash) {
                if !existing_key.is_standalone {
                    return Ok(Err(invalid_request("独立余额 Key 已存在且属于普通用户")));
                }
                if merge_mode == AdminImportMergeMode::Error {
                    return Ok(Err(invalid_request("独立余额 Key 已存在")));
                }
                if merge_mode == AdminImportMergeMode::Overwrite {
                    if let Some(source_api_key_id) = source_api_key_id {
                        invalid!(insert_imported_id_mapping(
                            &mut imported_api_key_id_map,
                            source_api_key_id,
                            existing_key.target_id.clone(),
                            "api_key_id",
                        ));
                    }
                }
            } else {
                let target_id = format!("prevalidated-standalone-key-{index}");
                if let Some(source_api_key_id) = source_api_key_id {
                    invalid!(insert_imported_id_mapping(
                        &mut imported_api_key_id_map,
                        source_api_key_id,
                        target_id.clone(),
                        "api_key_id",
                    ));
                }
                api_keys_by_hash.insert(
                    key_hash,
                    SimulatedImportedApiKey {
                        owner_id: standalone_owner_id.clone(),
                        is_standalone: true,
                        target_id,
                        existed_before_import: false,
                    },
                );
            }
        }
    }

    invalid!(validate_imported_usage_aggregate_dimensions(
        &usage_aggregate_snapshot,
        &imported_user_id_map,
        &imported_api_key_id_map,
    ));

    if merge_mode == AdminImportMergeMode::Error {
        let persisted_user_target_ids = simulated_users_by_id
            .values()
            .filter(|user| user.existed_before_import)
            .map(|user| user.id.clone())
            .collect::<BTreeSet<_>>();
        let persisted_api_key_target_ids = api_keys_by_hash
            .values()
            .filter(|key| key.existed_before_import)
            .map(|key| key.target_id.clone())
            .collect::<BTreeSet<_>>();
        invalid!(
            prevalidate_imported_usage_aggregate_conflicts(
                state,
                &usage_aggregate_snapshot,
                &imported_user_id_map,
                &imported_api_key_id_map,
                &persisted_user_target_ids,
                &persisted_api_key_target_ids,
            )
            .await
        );
    }

    Ok(Ok(()))
}

pub(crate) fn prevalidate_imported_auth_api_key<H: SystemTransferHost>(
    state: &H,
    key: &Map<String, Value>,
) -> Result<(), String> {
    if resolve_imported_system_user_api_key_material(state, key)?.is_none() {
        return Ok(());
    }
    imported_optional_string(key.get("api_key_id"))?;
    imported_optional_string(key.get("name"))?;
    normalize_imported_user_string_list(key, "allowed_providers")?;
    normalize_imported_user_api_formats(key, "allowed_api_formats")?;
    normalize_imported_user_string_list(key, "allowed_models")?;
    normalize_imported_user_ip_rules(key)?;
    imported_optional_i32(key.get("rate_limit"), "rate_limit")?;
    let concurrent_limit = imported_optional_i32(key.get("concurrent_limit"), "concurrent_limit")?;
    if concurrent_limit.is_some_and(|value| value < 0) {
        return Err("concurrent_limit 必须是非负整数".to_string());
    }
    imported_optional_bool(key.get("is_active"))?;
    imported_rfc3339_to_unix_secs(key.get("expires_at"), "expires_at")?;
    imported_optional_bool(key.get("auto_delete_on_expiry"))?;
    if let Some(value) = imported_optional_u64(key.get("total_requests"), "total_requests")? {
        validate_imported_u64_storage(value, "total_requests")?;
    }
    if let Some(value) = imported_optional_u64(key.get("total_tokens"), "total_tokens")? {
        validate_imported_u64_storage(value, "total_tokens")?;
    }
    imported_optional_f64(key.get("total_cost_usd"), "total_cost_usd")?;
    imported_optional_json_object(key.get("feature_settings"), "feature_settings")
        .and_then(normalize_admin_feature_settings)?;
    Ok(())
}

pub(crate) async fn prevalidate_imported_usage_aggregate_conflicts<H: SystemTransferHost>(
    state: &H,
    snapshot: &AdminSystemUsageAggregateSnapshot,
    user_id_map: &BTreeMap<String, String>,
    api_key_id_map: &BTreeMap<String, String>,
    persisted_user_target_ids: &BTreeSet<String>,
    persisted_api_key_target_ids: &BTreeSet<String>,
) -> Result<(), String> {
    if snapshot.stats_daily.is_empty()
        && snapshot.stats_user_daily.is_empty()
        && snapshot.stats_daily_api_key.is_empty()
    {
        return Ok(());
    }

    if !state.has_backends() {
        return Ok(());
    }

    let persisted_user_ids = user_id_map
        .iter()
        .filter(|(_, target_id)| persisted_user_target_ids.contains(*target_id))
        .map(|(source_id, target_id)| (source_id.clone(), target_id.clone()))
        .collect::<BTreeMap<_, _>>();
    let persisted_api_key_ids = api_key_id_map
        .iter()
        .filter(|(_, target_id)| persisted_api_key_target_ids.contains(*target_id))
        .map(|(source_id, target_id)| (source_id.clone(), target_id.clone()))
        .collect::<BTreeMap<_, _>>();

    match state
        .import_admin_system_usage_aggregates(
            snapshot,
            &persisted_user_ids,
            &persisted_api_key_ids,
            AdminSystemUsageAggregateImportMode::ValidateError,
        )
        .await
        .map_err(Into::into)
    {
        Err(ContractError::Client { message, .. }) => Err(message),
        Err(_) => {
            tracing::error!(
                event_name = "admin_system_import_usage_prevalidation_error",
                operation = "prevalidate_usage_aggregate_conflicts",
                error_category = "repository_unavailable",
                "admin system import usage prevalidation failed"
            );
            Err("Usage aggregate data temporarily unavailable".to_string())
        }
        Ok(_) => Ok(()),
    }
}
