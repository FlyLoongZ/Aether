SELECT
  "usage".id,
  "usage".request_id,
  "usage".user_id,
  "usage".api_key_id,
  NULL::character varying(100) AS username,
  NULL::character varying(200) AS api_key_name,
  "usage".provider_name,
  "usage".model,
  "usage".target_model,
  "usage".provider_id,
  "usage".provider_endpoint_id,
  "usage".provider_api_key_id,
  "usage".request_type,
  "usage".api_format,
  "usage".api_family,
  "usage".endpoint_kind,
  "usage".endpoint_api_format,
  "usage".provider_api_family,
  "usage".provider_endpoint_kind,
  COALESCE("usage".has_format_conversion, FALSE) AS has_format_conversion,
  COALESCE("usage".is_stream, FALSE) AS is_stream,
  CAST(COALESCE(billing.input_tokens, 0) AS INTEGER) AS input_tokens,
  CAST(COALESCE(billing.output_tokens, 0) AS INTEGER) AS output_tokens,
  CAST(COALESCE(billing.total_tokens, 0) AS INTEGER) AS total_tokens,
  CAST(COALESCE(billing.cache_creation_input_tokens, 0) AS INTEGER) AS cache_creation_input_tokens,
  CAST(COALESCE(billing.cache_creation_input_tokens_5m, 0) AS INTEGER) AS cache_creation_ephemeral_5m_input_tokens,
  CAST(COALESCE(billing.cache_creation_input_tokens_1h, 0) AS INTEGER) AS cache_creation_ephemeral_1h_input_tokens,
  CAST(COALESCE(billing.cache_read_input_tokens, 0) AS INTEGER) AS cache_read_input_tokens,
  billing.cache_creation_cost_usd,
  billing.cache_read_cost_usd,
  billing.output_price_per_1m,
  billing.total_cost_usd,
  billing.actual_total_cost_usd,
  "usage".status_code,
  "usage".error_message,
  "usage".error_category,
  "usage".response_time_ms,
  "usage".first_byte_time_ms,
  "usage".status,
  usage_settlement_snapshots.billing_status AS billing_status,
  COALESCE(
    NULLIF(BTRIM("usage".request_metadata->'client_session_affinity'->>'client_family'), ''),
    NULLIF(BTRIM("usage".request_metadata->>'client_family'), '')
  ) AS client_family,
  -- HTTP capture: the exchange with the client, and the exchange with the
  -- upstream that produced this row's outcome. One column each, so the read
  -- model mirrors the capture table directly.
  usage_http_headers.client_request AS request_headers,
  usage_http_headers.provider_request AS provider_request_headers,
  usage_http_headers.provider_response AS response_headers,
  usage_http_headers.client_response AS client_response_headers,
  "usage".request_metadata,
  usage_routing_snapshots.candidate_id AS routing_candidate_id,
  usage_routing_snapshots.candidate_index AS routing_candidate_index,
  usage_routing_snapshots.key_name AS routing_key_name,
  usage_routing_snapshots.planner_kind AS routing_planner_kind,
  usage_routing_snapshots.route_family AS routing_route_family,
  usage_routing_snapshots.route_kind AS routing_route_kind,
  usage_routing_snapshots.execution_path AS routing_execution_path,
  usage_routing_snapshots.local_execution_runtime_miss_reason AS routing_local_execution_runtime_miss_reason,
  usage_settlement_snapshots.billing_snapshot_schema_version AS settlement_billing_snapshot_schema_version,
  usage_settlement_snapshots.billing_snapshot_status AS settlement_billing_snapshot_status,
  CAST(usage_settlement_snapshots.rate_multiplier AS DOUBLE PRECISION) AS settlement_rate_multiplier,
  usage_settlement_snapshots.is_free_tier AS settlement_is_free_tier,
  CAST(usage_settlement_snapshots.input_price_per_1m AS DOUBLE PRECISION) AS settlement_input_price_per_1m,
  CAST(usage_settlement_snapshots.output_price_per_1m AS DOUBLE PRECISION) AS settlement_output_price_per_1m,
  CAST(usage_settlement_snapshots.cache_creation_price_per_1m AS DOUBLE PRECISION) AS settlement_cache_creation_price_per_1m,
  CAST(usage_settlement_snapshots.cache_read_price_per_1m AS DOUBLE PRECISION) AS settlement_cache_read_price_per_1m,
  CAST(usage_settlement_snapshots.price_per_request AS DOUBLE PRECISION) AS settlement_price_per_request,
  usage_settlement_snapshots.settlement_snapshot_schema_version AS settlement_snapshot_schema_version,
  usage_settlement_snapshots.settlement_snapshot AS settlement_snapshot,
  usage_settlement_snapshots.billing_dimensions AS settlement_billing_dimensions,
  usage_settlement_snapshots.billing_input_tokens AS settlement_billing_input_tokens,
  usage_settlement_snapshots.billing_effective_input_tokens AS settlement_billing_effective_input_tokens,
  usage_settlement_snapshots.billing_output_tokens AS settlement_billing_output_tokens,
  usage_settlement_snapshots.billing_cache_creation_tokens AS settlement_billing_cache_creation_tokens,
  usage_settlement_snapshots.billing_cache_creation_5m_tokens AS settlement_billing_cache_creation_5m_tokens,
  usage_settlement_snapshots.billing_cache_creation_1h_tokens AS settlement_billing_cache_creation_1h_tokens,
  usage_settlement_snapshots.billing_cache_read_tokens AS settlement_billing_cache_read_tokens,
  usage_settlement_snapshots.billing_total_input_context AS settlement_billing_total_input_context,
  CAST(usage_settlement_snapshots.billing_cache_creation_cost_usd AS DOUBLE PRECISION) AS settlement_billing_cache_creation_cost_usd,
  CAST(usage_settlement_snapshots.billing_cache_read_cost_usd AS DOUBLE PRECISION) AS settlement_billing_cache_read_cost_usd,
  CAST(usage_settlement_snapshots.billing_total_cost_usd AS DOUBLE PRECISION) AS settlement_billing_total_cost_usd,
  CAST(usage_settlement_snapshots.billing_actual_total_cost_usd AS DOUBLE PRECISION) AS settlement_billing_actual_total_cost_usd,
  usage_settlement_snapshots.billing_pricing_source AS settlement_billing_pricing_source,
  usage_settlement_snapshots.billing_rule_id AS settlement_billing_rule_id,
  usage_settlement_snapshots.billing_rule_version AS settlement_billing_rule_version,
  -- The three instants are read as timestamptz so the contract can hand out
  -- `DateTime<Utc>` values instead of epoch integers whose unit the field name
  -- had to guess. `updated_at` carries the revision stamp; every writer supplies
  -- it and the column is NOT NULL, so no read-time COALESCE chain is needed.
  "usage".created_at,
  "usage".updated_at,
  usage_settlement_snapshots.finalized_at
FROM "usage"
LEFT JOIN usage_billing_facts billing
  ON billing.request_id = "usage".request_id
LEFT JOIN usage_http_headers
  ON usage_http_headers.request_id = "usage".request_id
-- Bodies are attached separately (see attach_usage_http_bodies): the detail
-- reader asks for them once, and the accounting row itself never needed the
-- payload columns this join would have dragged along.
LEFT JOIN usage_routing_snapshots
  ON usage_routing_snapshots.request_id = "usage".request_id
LEFT JOIN usage_settlement_snapshots
  ON usage_settlement_snapshots.request_id = "usage".request_id
WHERE "usage".request_id = $1
LIMIT 1
