use axum::body::Bytes;
use axum::http::Uri;
use std::collections::BTreeMap;

use super::super::GatewayControlDecision;
use super::credentials::{contains_string, extract_requested_model};
use super::GatewayControlAuthContext;
use crate::{AppState, GatewayError};
use aether_runtime_state::stage_metrics::observe_gateway_stage_ms;

const DAILY_QUOTA_EPSILON_USD: f64 = 0.000_000_01;
const AUTH_PRICING_VALIDATION_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);
// Billing mutations clear this cache locally. The bounded stale window leaves
// room for cross-node propagation without synchronously reloading at every
// short TTL boundary.
const AUTH_CAPACITY_CACHE_STALE_TTL: std::time::Duration = std::time::Duration::from_secs(60);

pub(crate) use aether_gateway_control::auth_predicates::{
    authorization_task_type, execution_plan_cost_upper_bound_cache_key,
    execution_plan_pricing_validation_cache_key, json_token_count_upper_bound,
    max_output_tokens_from_request, openai_request_input_is_self_contained,
    output_choice_count_upper_bound, report_context_string_field,
};
pub(crate) use aether_gateway_control::control_pure::{
    push_unique_api_format, should_buffer_request_for_local_auth, trusted_auth_local_rejection,
};
pub(crate) use aether_gateway_control::GatewayLocalAuthRejection;

fn model_directive_base_model_is_allowed_for_request(
    decision: &GatewayControlDecision,
    requested_model: &str,
    allowed_models: &[String],
) -> bool {
    let Some(client_api_format) = decision
        .auth_endpoint_signature
        .as_deref()
        .map(crate::ai_serving::normalize_api_format_alias)
        .filter(|value| !value.trim().is_empty())
    else {
        return false;
    };
    for api_format in candidate_api_formats_for_model_resolution(&client_api_format) {
        let resolution = decision
            .model_directive_policy
            .resolve_reasoning(&api_format, Some(requested_model));
        if resolution
            .base_model()
            .is_some_and(|base_model| contains_string(allowed_models, base_model))
        {
            return true;
        }
    }
    false
}

async fn request_model_resolves_to_allowed_model(
    state: &AppState,
    decision: &GatewayControlDecision,
    requested_model: &str,
    allowed_models: &[String],
) -> Result<bool, GatewayError> {
    let Some(client_api_format) = decision
        .auth_endpoint_signature
        .as_deref()
        .map(crate::ai_serving::normalize_api_format_alias)
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(false);
    };

    // Global model names are a reserved routing namespace, so authorization has to
    // resolve a request the same way candidate planning will: a provider whose own
    // model carries the requested name only as an upstream alias must not make the
    // request resolve to that provider's global model.
    let mut reserved_global_model_names: BTreeMap<String, Option<String>> = BTreeMap::new();
    for api_format in candidate_api_formats_for_model_resolution(&client_api_format) {
        let resolution = decision
            .model_directive_policy
            .resolve_reasoning(&api_format, Some(requested_model));
        let routing_model = resolution.base_model().unwrap_or(requested_model);
        let rows = {
            // Model alias authorization runs before candidate planning, so its database read must
            // participate in the same foreground DB admission budget as the rest of auth. Keep
            // the permit scoped to this one read; callers do not hold this gate, and releasing it
            // here avoids carrying a DB permit through pure filtering or subsequent formats.
            let _permit = state.acquire_auth_snapshot_load_gate().await?;
            state
                .list_minimal_candidate_selection_rows_for_api_format(&api_format)
                .await?
        };
        let reserved_global_model_name = match reserved_global_model_names.get(routing_model) {
            Some(cached) => cached.clone(),
            None => {
                let reserved_global_model_name =
                    aether_gateway_data::candidate_selection::resolve_reserved_global_model_name(
                        state.data.as_ref(),
                        &rows,
                        routing_model,
                    )
                    .await
                    // `From<ContractError>` keeps the payload: `Display` on
                    // `ContractError::Internal` is the fixed string "internal error",
                    // so `.to_string()` here would erase the DB error text.
                    .map_err(GatewayError::from)?;
                reserved_global_model_names.insert(
                    routing_model.to_string(),
                    reserved_global_model_name.clone(),
                );
                reserved_global_model_name
            }
        };
        let matching_rows = rows
            .into_iter()
            .filter(|row| {
                aether_scheduler_core::row_supports_requested_model_with_reserved_global_model(
                    row,
                    routing_model,
                    &api_format,
                    false,
                    None,
                    reserved_global_model_name.as_deref(),
                )
            })
            .collect::<Vec<_>>();
        let Some(resolved_global_model) =
            aether_scheduler_core::resolve_requested_global_model_name_with_reserved_global_model(
                &matching_rows,
                routing_model,
                &api_format,
                false,
                None,
                reserved_global_model_name.as_deref(),
            )
        else {
            continue;
        };
        if contains_string(allowed_models, &resolved_global_model) {
            return Ok(true);
        }
    }

    Ok(false)
}

fn candidate_api_formats_for_model_resolution(client_api_format: &str) -> Vec<String> {
    let mut api_formats = Vec::new();
    push_unique_api_format(&mut api_formats, client_api_format);
    for api_format in crate::ai_serving::request_candidate_api_formats(client_api_format, false) {
        push_unique_api_format(&mut api_formats, api_format);
    }
    api_formats
}

pub(crate) async fn request_model_local_rejection(
    state: &AppState,
    decision: Option<&GatewayControlDecision>,
    uri: &Uri,
    headers: &http::HeaderMap,
    body: &Bytes,
) -> Result<Option<GatewayLocalAuthRejection>, GatewayError> {
    let Some(decision) = decision else {
        return Ok(None);
    };
    if decision.route_class.as_deref() != Some("ai_public") {
        return Ok(None);
    }
    let Some(auth_context) = decision.auth_context.as_ref() else {
        return Ok(None);
    };
    let requested_model = extract_requested_model(decision, uri, headers, body);
    if let (Some(allowed_models), Some(requested_model)) = (
        auth_context.allowed_models.as_deref(),
        requested_model.as_deref(),
    ) {
        if !contains_string(allowed_models, requested_model)
            && !model_directive_base_model_is_allowed_for_request(
                decision,
                requested_model,
                allowed_models,
            )
            && !request_model_resolves_to_allowed_model(
                state,
                decision,
                requested_model,
                allowed_models,
            )
            .await?
        {
            return Ok(Some(GatewayLocalAuthRejection::ModelNotAllowed {
                model: requested_model.to_string(),
            }));
        }
    }

    Ok(None)
}

pub(crate) async fn execution_plan_balance_capacity_rejection(
    state: &AppState,
    decision: &GatewayControlDecision,
    plan: &aether_contracts::ExecutionPlan,
    report_context: Option<&serde_json::Value>,
) -> Result<Option<GatewayLocalAuthRejection>, GatewayError> {
    let started_at = std::time::Instant::now();
    let result =
        execution_plan_balance_capacity_rejection_inner(state, decision, plan, report_context)
            .await;
    observe_gateway_stage_ms(
        "auth_capacity_total",
        started_at.elapsed().as_millis() as u64,
    );
    result
}

async fn execution_plan_balance_capacity_rejection_inner(
    state: &AppState,
    decision: &GatewayControlDecision,
    plan: &aether_contracts::ExecutionPlan,
    report_context: Option<&serde_json::Value>,
) -> Result<Option<GatewayLocalAuthRejection>, GatewayError> {
    let Some(auth_context) = decision.auth_context.as_ref() else {
        return Ok(None);
    };
    if auth_context.local_rejection.is_some() {
        return Ok(None);
    }
    if auth_context.api_key_is_standalone {
        validate_execution_plan_pricing_configuration_for_plan(state, plan, report_context).await?;
        return Ok(None);
    }
    let wallet_only = report_context
        .and_then(|context| context.get("plan_wallet_fallback"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let Some(available_usd) =
        available_balance_capacity_usd(state, auth_context, wallet_only).await?
    else {
        validate_execution_plan_pricing_configuration_for_plan(state, plan, report_context).await?;
        return Ok(None);
    };
    match estimate_execution_plan_cost_upper_bound_usd(state, plan, report_context).await? {
        Some(estimated_cost_usd)
            if estimated_cost_usd <= available_usd + DAILY_QUOTA_EPSILON_USD =>
        {
            Ok(None)
        }
        Some(_) | None if available_usd <= DAILY_QUOTA_EPSILON_USD => {
            Ok(Some(GatewayLocalAuthRejection::BalanceDenied {
                remaining: Some(0.0),
            }))
        }
        Some(_) => Ok(Some(GatewayLocalAuthRejection::BalanceDenied {
            remaining: Some(available_usd),
        })),
        None => Ok(None),
    }
}

async fn validate_execution_plan_pricing_configuration_for_plan(
    state: &AppState,
    plan: &aether_contracts::ExecutionPlan,
    report_context: Option<&serde_json::Value>,
) -> Result<(), GatewayError> {
    let model_id = report_context_string_field(report_context, "model_id");
    let global_model_name = report_context_string_field(report_context, "global_model_name");
    let requested_processing_tier =
        aether_data_contracts::repository::usage::extract_provider_service_tier_from_body(
            plan.body.json_body.as_ref(),
        );
    validate_execution_plan_pricing_for_unavailable_estimate(
        state,
        plan,
        model_id,
        global_model_name,
        requested_processing_tier.as_deref(),
    )
    .await
}

async fn available_balance_capacity_usd(
    state: &AppState,
    auth_context: &GatewayControlAuthContext,
    wallet_only: bool,
) -> Result<Option<f64>, GatewayError> {
    let quota_started_at = std::time::Instant::now();
    let quota_result = if wallet_only {
        Ok(None)
    } else {
        state
            .find_user_daily_quota_availability_for_auth(&auth_context.user_id)
            .await
    };
    observe_gateway_stage_ms(
        "auth_capacity_quota",
        quota_started_at.elapsed().as_millis() as u64,
    );
    let quota = quota_result?.filter(|quota| quota.has_active_daily_quota);

    let wallet_started_at = std::time::Instant::now();
    let wallet_result = state
        .read_wallet_snapshot_for_auth(
            &auth_context.user_id,
            &auth_context.api_key_id,
            auth_context.api_key_is_standalone,
        )
        .await;
    observe_gateway_stage_ms(
        "auth_capacity_wallet",
        wallet_started_at.elapsed().as_millis() as u64,
    );
    let wallet = wallet_result?;
    if wallet_only
        && !wallet
            .as_ref()
            .is_some_and(|wallet| wallet.status.eq_ignore_ascii_case("active"))
    {
        return Ok(Some(0.0));
    }
    let wallet_available_usd = wallet.as_ref().and_then(wallet_finite_available_usd);
    let wallet_is_unlimited = wallet
        .as_ref()
        .is_some_and(|wallet| wallet.limit_mode.eq_ignore_ascii_case("unlimited"));
    Ok(match quota.as_ref() {
        Some(_) if wallet_is_unlimited => None,
        Some(quota) if !quota.allow_wallet_overage => Some(quota.remaining_usd.max(0.0)),
        Some(quota) => Some(quota.remaining_usd.max(0.0) + wallet_available_usd.unwrap_or(0.0)),
        None if wallet_is_unlimited => None,
        None => wallet_available_usd,
    })
}

fn wallet_finite_available_usd(
    wallet: &aether_data_contracts::repository::wallet::StoredWalletSnapshot,
) -> Option<f64> {
    if !wallet.status.eq_ignore_ascii_case("active")
        || wallet.limit_mode.eq_ignore_ascii_case("unlimited")
    {
        return None;
    }
    Some(wallet.balance.max(0.0) + wallet.gift_balance.max(0.0))
}

pub(crate) async fn estimate_execution_plan_cost_upper_bound_usd(
    state: &AppState,
    plan: &aether_contracts::ExecutionPlan,
    report_context: Option<&serde_json::Value>,
) -> Result<Option<f64>, GatewayError> {
    let started_at = std::time::Instant::now();
    let result = async {
        let multiplier_snapshot =
            aether_data_contracts::repository::usage::billing_multiplier_snapshot(report_context)
                .map_err(|error| GatewayError::Internal(error.to_string()))?;
        let estimate = estimate_execution_plan_cost_upper_bound_usd_inner(
            state,
            plan,
            report_context,
            multiplier_snapshot.is_some(),
        )
        .await?;
        let Some(snapshot) = multiplier_snapshot else {
            return Ok(estimate);
        };
        // Cache the unmultiplied base estimate so different request snapshots
        // cannot reuse one another's charge. Pricing validation still runs for
        // a zero multiplier, even when the request has no finite token bound.
        if snapshot.multiplier() == 0.0 {
            return Ok(Some(0.0));
        }
        estimate
            .map(|cost| snapshot.cost(cost))
            .transpose()
            .map_err(|error| GatewayError::Internal(error.to_string()))
    }
    .await;
    observe_gateway_stage_ms(
        "auth_capacity_cost_estimate",
        started_at.elapsed().as_millis() as u64,
    );
    result
}

async fn estimate_execution_plan_cost_upper_bound_usd_inner(
    state: &AppState,
    plan: &aether_contracts::ExecutionPlan,
    report_context: Option<&serde_json::Value>,
    use_base_cost: bool,
) -> Result<Option<f64>, GatewayError> {
    let api_format = crate::ai_serving::normalize_api_format_alias(&plan.provider_api_format);
    let body_json = plan.body.json_body.as_ref();
    let requested_processing_tier =
        aether_data_contracts::repository::usage::extract_provider_service_tier_from_body(
            body_json,
        );
    let model_id = report_context_string_field(report_context, "model_id");
    let global_model_name = report_context_string_field(report_context, "global_model_name");
    let Some(task_type) = authorization_task_type(&api_format, report_context) else {
        validate_execution_plan_pricing_for_unavailable_estimate(
            state,
            plan,
            model_id,
            global_model_name,
            requested_processing_tier.as_deref(),
        )
        .await?;
        return Ok(None);
    };
    let Some(body_json) = body_json else {
        validate_execution_plan_pricing_for_unavailable_estimate(
            state,
            plan,
            model_id,
            global_model_name,
            requested_processing_tier.as_deref(),
        )
        .await?;
        return Ok(None);
    };
    if !openai_request_input_is_self_contained(&api_format, body_json) {
        validate_execution_plan_pricing_for_unavailable_estimate(
            state,
            plan,
            model_id,
            global_model_name,
            requested_processing_tier.as_deref(),
        )
        .await?;
        return Ok(None);
    }
    let input_tokens = json_token_count_upper_bound(body_json);
    let Ok(input_tokens) = i64::try_from(input_tokens) else {
        validate_execution_plan_pricing_for_unavailable_estimate(
            state,
            plan,
            model_id,
            global_model_name,
            requested_processing_tier.as_deref(),
        )
        .await?;
        return Ok(None);
    };
    let max_output_tokens = max_output_tokens_from_request(body_json)
        .map(|value| value.saturating_mul(output_choice_count_upper_bound(&api_format, body_json)))
        .and_then(|value| i64::try_from(value).ok());
    let cache_ttl_minutes =
        aether_data_contracts::repository::usage::resolve_provider_cache_ttl_minutes(
            Some(&api_format),
            plan.model_name.as_deref(),
            global_model_name,
            Some(body_json),
        );
    if model_id.is_none() && global_model_name.is_none() {
        return Ok(None);
    }
    let mut cache_key = execution_plan_cost_upper_bound_cache_key(
        plan,
        model_id,
        global_model_name,
        &api_format,
        input_tokens,
        max_output_tokens,
        requested_processing_tier.as_deref(),
        cache_ttl_minutes,
    );
    if use_base_cost {
        // Legacy requests cache provider Key cost; new requests cache base cost.
        // These values must never share a cache entry for the same provider Key.
        cache_key.insert_str(0, "base\x1f");
    }
    let ttl = state.frontdoor_runtime_guards.auth_capacity_cache_ttl;
    if ttl.is_zero() {
        let _permit = state.acquire_auth_snapshot_load_gate().await?;
        return calculate_execution_plan_cost_upper_bound(
            state,
            plan,
            model_id,
            global_model_name,
            &api_format,
            task_type,
            input_tokens,
            max_output_tokens,
            requested_processing_tier.as_deref(),
            cache_ttl_minutes,
            use_base_cost,
        )
        .await;
    }
    state
        .auth_request_cost_upper_bound_cache
        .get_or_load(cache_key, ttl, || async {
            let _permit = state.acquire_auth_snapshot_load_gate().await?;
            calculate_execution_plan_cost_upper_bound(
                state,
                plan,
                model_id,
                global_model_name,
                &api_format,
                task_type,
                input_tokens,
                max_output_tokens,
                requested_processing_tier.as_deref(),
                cache_ttl_minutes,
                use_base_cost,
            )
            .await
        })
        .await
        .map_err(GatewayError::from)
}

#[allow(clippy::too_many_arguments)]
async fn calculate_execution_plan_cost_upper_bound(
    state: &AppState,
    plan: &aether_contracts::ExecutionPlan,
    model_id: Option<&str>,
    global_model_name: Option<&str>,
    api_format: &str,
    task_type: &str,
    input_tokens: i64,
    max_output_tokens: Option<i64>,
    requested_processing_tier: Option<&str>,
    cache_ttl_minutes: Option<i64>,
    use_base_cost: bool,
) -> Result<Option<f64>, GatewayError> {
    let context =
        load_execution_plan_billing_context(state, plan, model_id, global_model_name).await?;
    let Some(context) = context else {
        return Ok(None);
    };
    let mut estimate =
        aether_billing::BillingAuthorizationEstimateInput::new(task_type, input_tokens);
    estimate.api_format = Some(api_format.to_string());
    estimate.requested_processing_tier = requested_processing_tier.map(ToOwned::to_owned);
    estimate.cache_ttl_minutes = cache_ttl_minutes;
    estimate.max_output_tokens = max_output_tokens;
    let mut pricing = aether_billing::BillingModelPricingSnapshot::from(&*context);
    if use_base_cost {
        pricing.provider_billing_type = None;
        pricing.provider_api_key_rate_multipliers = None;
    }
    aether_billing::BillingService::new()
        .estimate_authorization_cost_upper_bound(&pricing, &estimate)
        .map_err(|err| GatewayError::Internal(err.to_string()))
}

async fn validate_execution_plan_pricing_for_unavailable_estimate(
    state: &AppState,
    plan: &aether_contracts::ExecutionPlan,
    model_id: Option<&str>,
    global_model_name: Option<&str>,
    requested_processing_tier: Option<&str>,
) -> Result<(), GatewayError> {
    let started_at = std::time::Instant::now();
    let result = validate_execution_plan_pricing_for_unavailable_estimate_inner(
        state,
        plan,
        model_id,
        global_model_name,
        requested_processing_tier,
    )
    .await;
    observe_gateway_stage_ms(
        "auth_capacity_pricing_validation",
        started_at.elapsed().as_millis() as u64,
    );
    result
}

async fn validate_execution_plan_pricing_for_unavailable_estimate_inner(
    state: &AppState,
    plan: &aether_contracts::ExecutionPlan,
    model_id: Option<&str>,
    global_model_name: Option<&str>,
    requested_processing_tier: Option<&str>,
) -> Result<(), GatewayError> {
    if model_id.is_none() && global_model_name.is_none() {
        return Ok(());
    }

    let capacity_ttl = state.frontdoor_runtime_guards.auth_capacity_cache_ttl;
    if capacity_ttl.is_zero() {
        return validate_execution_plan_pricing_uncached(
            state,
            plan,
            model_id,
            global_model_name,
            requested_processing_tier,
        )
        .await;
    }
    let ttl = capacity_ttl.max(AUTH_PRICING_VALIDATION_CACHE_TTL);

    let cache_key = execution_plan_pricing_validation_cache_key(
        plan,
        model_id,
        global_model_name,
        requested_processing_tier,
    );
    let cache = state.auth_request_cost_upper_bound_cache.clone();
    cache
        .get_or_load_revalidating(
            cache_key,
            ttl,
            AUTH_CAPACITY_CACHE_STALE_TTL,
            || async {
                validate_execution_plan_pricing_uncached(
                    state,
                    plan,
                    model_id,
                    global_model_name,
                    requested_processing_tier,
                )
                .await?;
                Ok::<Option<f64>, GatewayError>(Some(0.0))
            },
            || {
                let state = state.clone();
                let plan = plan.clone();
                let model_id = model_id.map(ToOwned::to_owned);
                let global_model_name = global_model_name.map(ToOwned::to_owned);
                let requested_processing_tier = requested_processing_tier.map(ToOwned::to_owned);
                async move {
                    validate_execution_plan_pricing_uncached(
                        &state,
                        &plan,
                        model_id.as_deref(),
                        global_model_name.as_deref(),
                        requested_processing_tier.as_deref(),
                    )
                    .await?;
                    Ok::<Option<f64>, GatewayError>(Some(0.0))
                }
            },
        )
        .await?;
    Ok(())
}

async fn validate_execution_plan_pricing_uncached(
    state: &AppState,
    plan: &aether_contracts::ExecutionPlan,
    model_id: Option<&str>,
    global_model_name: Option<&str>,
    requested_processing_tier: Option<&str>,
) -> Result<(), GatewayError> {
    let _permit = state.acquire_auth_snapshot_load_gate().await?;
    let Some(context) =
        load_execution_plan_billing_context(state, plan, model_id, global_model_name).await?
    else {
        return Ok(());
    };
    aether_billing::BillingModelPricingSnapshot::from(&*context)
        .validate_authorization_pricing_configuration(requested_processing_tier)
        .map_err(|err| GatewayError::Internal(err.to_string()))
}

async fn load_execution_plan_billing_context(
    state: &AppState,
    plan: &aether_contracts::ExecutionPlan,
    model_id: Option<&str>,
    global_model_name: Option<&str>,
) -> Result<
    Option<std::sync::Arc<aether_data_contracts::repository::billing::StoredBillingModelContext>>,
    GatewayError,
> {
    let context = match model_id {
        Some(model_id) => state
            .data
            .find_billing_model_context_by_model_id(&plan.provider_id, Some(&plan.key_id), model_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?,
        None => state
            .data
            .find_billing_model_context(
                &plan.provider_id,
                Some(&plan.key_id),
                global_model_name.expect("global model name should exist"),
            )
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?,
    };
    Ok(context)
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
