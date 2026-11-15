UPDATE api_keys
SET
  total_requests = GREATEST(COALESCE(total_requests, 0) + $2, 0),
  total_tokens = GREATEST(COALESCE(total_tokens, 0) + $3, 0),
  total_cost_usd = CAST(
    GREATEST(CAST(COALESCE(total_cost_usd, 0) AS DOUBLE PRECISION) + $4, 0) AS NUMERIC(20,8)
  ),
  last_used_at = CASE
    WHEN $5 IS NOT NULL THEN CASE
      WHEN last_used_at IS NULL THEN $5
      ELSE GREATEST(last_used_at, $5)
    END
    -- `$6` is the instant this row used to hold. The old form compared
    -- `EXTRACT(EPOCH ..)::BIGINT` on both sides, i.e. whole seconds; keep that
    -- granularity so a row written by the previous release (whole seconds) still
    -- matches and the rebuild branch fires.
    WHEN $6 IS NOT NULL
      AND last_used_at IS NOT NULL
      AND date_trunc('second', last_used_at) = date_trunc('second', $6)
    THEN (
      SELECT MAX(created_at)
      FROM "usage"
      WHERE api_key_id = $1
        AND status NOT IN ('pending', 'streaming')
    )
    ELSE last_used_at
  END
WHERE id = $1
