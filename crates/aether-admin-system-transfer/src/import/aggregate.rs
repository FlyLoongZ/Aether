use super::*;

pub async fn import_admin_system_data<H: SystemTransferHost>(
    state: &H,
    request_body: &Bytes,
    operator_id: Option<&str>,
) -> ImportOutcome {
    import_admin_system_data_in_mode(
        state,
        request_body,
        operator_id,
        SystemImportMode::InteractiveUpload,
    )
    .await
}

/// Import an aggregate document in an explicit mode.
///
/// The app's two S3 restore entry points call it with `SystemImportMode::RecoveryBackup` and keep the
/// authenticated-backup handle themselves, because that type is not this crate's.
pub async fn import_admin_system_data_in_mode<H: SystemTransferHost>(
    state: &H,
    request_body: &Bytes,
    operator_id: Option<&str>,
    mode: SystemImportMode,
) -> ImportOutcome {
    import_admin_system_data_with_mode(state, request_body, operator_id, mode).await
}

pub(crate) async fn import_admin_system_data_with_mode<H: SystemTransferHost>(
    state: &H,
    request_body: &Bytes,
    operator_id: Option<&str>,
    mode: SystemImportMode,
) -> Result<Result<Value, (http::StatusCode, Value)>, ContractError> {
    if !state.has_global_model_reader()
        || !state.has_global_model_writer()
        || !state.has_provider_catalog_reader()
        || !state.has_provider_catalog_writer()
        || !state.has_auth_user_write_capability()
        || !state.has_auth_wallet_write_capability()
        || !state.has_auth_api_key_writer()
    {
        return Ok(Err((
            http::StatusCode::SERVICE_UNAVAILABLE,
            json!({ "detail": "Admin system data unavailable" }),
        )));
    }

    let root = match serde_json::from_slice::<Value>(request_body) {
        Ok(Value::Object(map)) => map,
        _ => return Ok(Err(invalid_request("请求数据验证失败"))),
    };

    let version = root
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid_request("version 为必填字段"));
    let version = match version {
        Ok(value) => value,
        Err(err) => return Ok(Err(err)),
    };
    if version != ADMIN_SYSTEM_DATA_EXPORT_VERSION {
        return Ok(Err(invalid_request(format!(
            "不支持的聚合数据版本: {version}，支持的版本: {ADMIN_SYSTEM_DATA_EXPORT_VERSION}"
        ))));
    }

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

    let config_body =
        match build_admin_system_data_import_part_body(&root, "config_data", merge_mode) {
            Ok(value) => value,
            Err(err) => return Ok(Err(err)),
        };
    let users_body = match build_admin_system_data_import_part_body(&root, "user_data", merge_mode)
    {
        Ok(value) => value,
        Err(err) => return Ok(Err(err)),
    };

    match prevalidate_admin_system_config_import(state, &config_body, mode).await? {
        Ok(()) => {}
        Err(err) => return Ok(Err(err)),
    }
    match prevalidate_admin_system_users_import(state, &users_body, operator_id, mode).await? {
        Ok(()) => {}
        Err(err) => return Ok(Err(err)),
    }

    // The config and users repositories are intentionally exposed as independent write
    // handles, so this aggregate operation cannot share a database transaction across all
    // supported drivers. Capture both sides immediately before the first write. Interactive
    // imports use a redacted checkpoint. Recovery restores are authorized to
    // hold a credential-bearing checkpoint briefly in memory; otherwise a failed restore
    // could not put an overwritten secret back. The import lock held by the route serializes
    // other aggregate imports while this checkpoint is being applied.
    let checkpoint_export_mode = if mode == SystemImportMode::RecoveryBackup {
        SystemExportMode::RecoveryBackup
    } else {
        SystemExportMode::RollbackCheckpoint
    };
    let rollback_mode = if mode == SystemImportMode::RecoveryBackup {
        SystemImportMode::RecoveryRollbackCheckpoint
    } else {
        SystemImportMode::RollbackCheckpoint
    };
    let config_checkpoint =
        crate::export::build_admin_system_config_export_payload(state, checkpoint_export_mode)
            .await?;
    let users_checkpoint =
        crate::export::build_admin_system_users_export_payload(state, checkpoint_export_mode)
            .await?;

    let mut mutation_journal = AggregateMutationJournal::default();
    let config_result = match import_admin_system_config_with_mode(
        state,
        &config_body,
        mode,
        Some(&mut mutation_journal),
    )
    .await
    {
        Ok(Ok(payload)) => payload,
        Ok(Err(original)) => {
            match rollback_aggregate_config(
                state,
                &config_checkpoint,
                rollback_mode,
                &mutation_journal,
            )
            .await
            {
                Ok(()) => return Ok(Err(original)),
                Err(rollback_error) => {
                    return Err(aggregate_rollback_http_error(
                        "配置阶段",
                        &original,
                        rollback_error,
                    ));
                }
            }
        }
        Err(error) => {
            let original_error = error.clone();
            rollback_aggregate_config(state, &config_checkpoint, rollback_mode, &mutation_journal)
                .await
                .map_err(|rollback_error| {
                    aggregate_rollback_error("配置阶段", original_error, rollback_error)
                })?;
            return Err(error);
        }
    };

    let users_result = match import_admin_system_users_with_mode(
        state,
        &users_body,
        operator_id,
        mode,
        Some(&mut mutation_journal),
    )
    .await
    {
        Ok(Ok(payload)) => payload,
        Ok(Err(original)) => {
            match rollback_aggregate_import(
                state,
                &config_checkpoint,
                &users_checkpoint,
                operator_id,
                rollback_mode,
                &mutation_journal,
            )
            .await
            {
                Ok(()) => return Ok(Err(original)),
                Err(rollback_error) => {
                    return Err(aggregate_rollback_http_error(
                        "用户阶段",
                        &original,
                        rollback_error,
                    ));
                }
            }
        }
        Err(error) => {
            let original_error = error.clone();
            rollback_aggregate_import(
                state,
                &config_checkpoint,
                &users_checkpoint,
                operator_id,
                rollback_mode,
                &mutation_journal,
            )
            .await
            .map_err(|rollback_error| {
                aggregate_rollback_error("用户阶段", original_error, rollback_error)
            })?;
            return Err(error);
        }
    };

    Ok(Ok(json!({
        "message": "聚合数据导入成功",
        "config": config_result,
        "users": users_result,
    })))
}

