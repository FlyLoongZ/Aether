-- `stats_daily` / `stats_hourly` / `stats_user_daily` / `stats_hourly_user` stop
-- storing their settled-cost time bounds as epoch seconds.
--
-- These two columns per table are `MIN` / `MAX` of `usage.finalized_at` over the
-- rows that actually settled (see `SELECT_STATS_DAILY_AGGREGATE_SQL` in
-- `aether-data-runtime`). They are only a display bound for the wallet usage panel:
-- the value is handed straight to the client as `first_finalized_at` /
-- `last_finalized_at`, never compared for identity and never used as a key.
--
-- Precision note: the old projection wrapped the aggregate in
-- `CAST(EXTRACT(EPOCH FROM finalized_at) AS BIGINT)`, so every stored value was
-- already rounded to whole seconds. After this migration the column keeps the
-- microsecond instant `usage.finalized_at` carries. `CAST(x AS BIGINT)` is monotone,
-- so `MIN(round(x)) = round(MIN(x))` and `MAX(round(x)) = round(MAX(x))` — the
-- *selection* is unchanged, only the stored resolution improves.
--
-- Both columns are nullable and `NULL` means "this bucket has no settled row yet".
-- The conversion therefore has to stay `NULL`, not invent the epoch.
--
-- Guarded on the old columns still existing: the baseline, the historical
-- `20260422110000_add_stats_aggregate_read_path_support.sql` and
-- `runtime/schema/bootstrap/postgres/000_snapshot.sql` all create these columns as
-- `timestamp with time zone` already, so a fresh database returns immediately.
--
-- No index references the converted columns, so dropping them cannot take an index
-- with it.

SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

DO $mig$
DECLARE
    target_table text;
BEGIN
    FOREACH target_table IN ARRAY ARRAY[
        'stats_daily',
        'stats_hourly',
        'stats_user_daily',
        'stats_hourly_user'
    ] LOOP
        CONTINUE WHEN NOT EXISTS (
            SELECT 1
            FROM information_schema.columns
            WHERE table_schema = 'public'
              AND table_name = target_table
              AND column_name = 'settled_first_finalized_at_unix_secs'
        );

        EXECUTE format(
            'ALTER TABLE public.%I
                 ADD COLUMN IF NOT EXISTS settled_first_finalized_at timestamp with time zone,
                 ADD COLUMN IF NOT EXISTS settled_last_finalized_at timestamp with time zone',
            target_table
        );

        EXECUTE format(
            'UPDATE public.%I
                SET settled_first_finalized_at = CASE
                        WHEN settled_first_finalized_at_unix_secs IS NULL THEN NULL
                        ELSE to_timestamp(GREATEST(settled_first_finalized_at_unix_secs, 0))
                    END,
                    settled_last_finalized_at = CASE
                        WHEN settled_last_finalized_at_unix_secs IS NULL THEN NULL
                        ELSE to_timestamp(GREATEST(settled_last_finalized_at_unix_secs, 0))
                    END',
            target_table
        );

        EXECUTE format(
            'ALTER TABLE public.%I
                 DROP COLUMN settled_first_finalized_at_unix_secs,
                 DROP COLUMN settled_last_finalized_at_unix_secs',
            target_table
        );
    END LOOP;
END
$mig$;
