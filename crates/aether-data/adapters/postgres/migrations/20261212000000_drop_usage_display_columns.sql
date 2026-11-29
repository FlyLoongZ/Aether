-- Drop the deprecated display caches now that read paths and batch writes no
-- longer project them from `usage`. The billing view keeps the two columns as
-- NULL so older consumers observe the same shape during the release window;
-- the analytics view and dashboard function do not reference them.
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

CREATE OR REPLACE VIEW public.usage_billing_facts AS
 SELECT usage_rows.id,
    usage_rows.request_id,
    usage_rows.user_id,
    usage_rows.api_key_id,
    NULL::character varying(100) AS username,
    NULL::character varying(200) AS api_key_name,
    usage_rows.provider_name,
    usage_rows.model,
    usage_rows.target_model,
    usage_rows.provider_id,
    usage_rows.provider_endpoint_id,
    usage_rows.provider_api_key_id,
    usage_rows.request_type,
    usage_rows.api_format,
    usage_rows.api_family,
    usage_rows.endpoint_kind,
    usage_rows.endpoint_api_format,
    usage_rows.provider_api_family,
    usage_rows.provider_endpoint_kind,
    COALESCE(usage_rows.has_format_conversion, false) AS has_format_conversion,
    COALESCE(usage_rows.is_stream, false) AS is_stream,
    usage_rows.status_code,
    usage_rows.error_message,
    usage_rows.error_category,
    usage_rows.response_time_ms,
    usage_rows.first_byte_time_ms,
    usage_rows.status,
    COALESCE(settlement.billing_status, usage_rows.billing_status) AS billing_status,
    usage_rows.created_at,
    settlement.finalized_at,
    GREATEST(COALESCE(settlement.billing_input_tokens, 0::bigint), 0::bigint) AS input_tokens,
    GREATEST(COALESCE(settlement.billing_effective_input_tokens, 0::bigint), 0::bigint) AS effective_input_tokens,
    GREATEST(COALESCE(settlement.billing_output_tokens, 0::bigint), 0::bigint) AS output_tokens,
    GREATEST(COALESCE(settlement.billing_cache_creation_tokens, COALESCE(settlement.billing_cache_creation_5m_tokens, 0::bigint) + COALESCE(settlement.billing_cache_creation_1h_tokens, 0::bigint), 0::bigint), 0::bigint) AS cache_creation_input_tokens,
    GREATEST(COALESCE(settlement.billing_cache_creation_5m_tokens, 0::bigint), 0::bigint) AS cache_creation_input_tokens_5m,
    GREATEST(COALESCE(settlement.billing_cache_creation_1h_tokens, 0::bigint), 0::bigint) AS cache_creation_input_tokens_1h,
    GREATEST(COALESCE(settlement.billing_cache_read_tokens, 0::bigint), 0::bigint) AS cache_read_input_tokens,
    GREATEST(COALESCE(
        CASE
            WHEN settlement.billing_effective_input_tokens IS NOT NULL THEN GREATEST(settlement.billing_effective_input_tokens, 0::bigint) + GREATEST(COALESCE(settlement.billing_output_tokens, 0::bigint), 0::bigint) + GREATEST(COALESCE(settlement.billing_cache_creation_tokens, COALESCE(settlement.billing_cache_creation_5m_tokens, 0::bigint) + COALESCE(settlement.billing_cache_creation_1h_tokens, 0::bigint), 0::bigint), 0::bigint) + GREATEST(COALESCE(settlement.billing_cache_read_tokens, 0::bigint), 0::bigint)
            WHEN settlement.billing_total_input_context IS NOT NULL THEN GREATEST(settlement.billing_total_input_context, 0::bigint) + GREATEST(COALESCE(settlement.billing_output_tokens, 0::bigint), 0::bigint)
            ELSE NULL::bigint
        END, 0::bigint), 0::bigint) AS total_tokens,
    GREATEST(COALESCE(settlement.billing_total_input_context, COALESCE(settlement.billing_effective_input_tokens, 0::bigint) + COALESCE(settlement.billing_cache_creation_tokens, COALESCE(settlement.billing_cache_creation_5m_tokens, 0::bigint) + COALESCE(settlement.billing_cache_creation_1h_tokens, 0::bigint), 0::bigint) + COALESCE(settlement.billing_cache_read_tokens, 0::bigint)), 0::bigint) AS total_input_context,
    0::double precision AS input_cost_usd,
    0::double precision AS output_cost_usd,
    COALESCE(settlement.billing_cache_creation_cost_usd::double precision, 0::double precision) AS cache_creation_cost_usd,
    COALESCE(settlement.billing_cache_read_cost_usd::double precision, 0::double precision) AS cache_read_cost_usd,
    COALESCE(settlement.billing_total_cost_usd::double precision, 0::double precision) AS total_cost_usd,
    COALESCE(settlement.billing_actual_total_cost_usd::double precision, 0::double precision) AS actual_total_cost_usd,
    settlement.output_price_per_1m::double precision AS output_price_per_1m,
    settlement.input_price_per_1m::double precision AS input_price_per_1m,
    settlement.cache_creation_price_per_1m::double precision AS cache_creation_price_per_1m,
    settlement.cache_read_price_per_1m::double precision AS cache_read_price_per_1m,
    settlement.price_per_request::double precision AS price_per_request,
    settlement.billing_pricing_source,
    settlement.billing_rule_id,
    settlement.billing_rule_version,
    COALESCE(usage_rows.upstream_is_stream, COALESCE(usage_rows.is_stream, false)) AS upstream_is_stream
   FROM usage usage_rows
     LEFT JOIN usage_settlement_snapshots settlement ON settlement.request_id::text = usage_rows.request_id::text;

ALTER TABLE public.usage
    DROP COLUMN IF EXISTS username,
    DROP COLUMN IF EXISTS api_key_name;
