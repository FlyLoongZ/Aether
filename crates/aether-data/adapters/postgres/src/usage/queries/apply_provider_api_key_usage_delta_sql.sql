UPDATE provider_api_keys
SET
  request_count = GREATEST(COALESCE(request_count, 0) + $2, 0),
  success_count = GREATEST(COALESCE(success_count, 0) + $3, 0),
  error_count = GREATEST(COALESCE(error_count, 0) + $4, 0),
  total_tokens = GREATEST(total_tokens + $5, 0),
  total_cost_usd = CAST(
    GREATEST(CAST(total_cost_usd AS DOUBLE PRECISION) + $6, 0) AS NUMERIC(20,8)
  ),
  total_response_time_ms = GREATEST(COALESCE(total_response_time_ms, 0) + $7, 0),
  last_used_at = CASE
    WHEN $8 IS NOT NULL THEN CASE
      WHEN last_used_at IS NULL THEN $8
      ELSE GREATEST(last_used_at, $8)
    END
    -- Same whole-second comparison the epoch form used, so a row written by the
    -- previous release still matches and the rebuild branch fires.
    WHEN $9 IS NOT NULL
      AND last_used_at IS NOT NULL
      AND date_trunc('second', last_used_at) = date_trunc('second', $9)
    THEN (
      SELECT MAX(created_at)
      FROM "usage"
      WHERE provider_api_key_id = $1
        AND status NOT IN ('pending', 'streaming')
    )
    ELSE last_used_at
  END
WHERE id = $1
