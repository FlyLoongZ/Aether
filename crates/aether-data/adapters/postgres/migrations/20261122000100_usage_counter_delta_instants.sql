-- Turn the usage counter outbox timestamps into real instants.
--
-- `usage_counter_deltas` is the queue that carries per-request counter deltas from
-- the report path to the flush worker. Four of its columns held epoch seconds, so
-- the writer flattened an instant to whole seconds and the reader rebuilt it —
-- both ends carrying a unit the column name had to promise.
--
-- `created_at` / `processed_at` on this table were already `timestamptz`; these
-- four are the remainder.
--
-- Guarded on the retired column so a database bootstrapped from the current
-- baseline (whose `CREATE TABLE` migration was rewritten in the same release)
-- skips the conversion entirely.
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

DO $mig$
BEGIN
    IF NOT EXISTS (
        SELECT 1
          FROM information_schema.columns
         WHERE table_schema = 'public'
           AND table_name = 'usage_counter_deltas'
           AND column_name = 'last_used_at_unix_secs'
    ) THEN
        RETURN;
    END IF;

    ALTER TABLE public.usage_counter_deltas
        ADD COLUMN IF NOT EXISTS last_used_at timestamp with time zone,
        ADD COLUMN IF NOT EXISTS candidate_last_used_at timestamp with time zone,
        ADD COLUMN IF NOT EXISTS removed_last_used_at timestamp with time zone,
        ADD COLUMN IF NOT EXISTS usage_created_at timestamp with time zone;

    -- Every one of these is nullable and NULL means "this row carries no such
    -- instant", so the conversion must keep NULL as NULL rather than inventing an
    -- epoch-zero instant.
    UPDATE public.usage_counter_deltas AS delta
       SET last_used_at = CASE
                            WHEN delta.last_used_at_unix_secs IS NULL THEN NULL
                            ELSE to_timestamp(GREATEST(delta.last_used_at_unix_secs, 0))
                          END,
           candidate_last_used_at = CASE
                                      WHEN delta.candidate_last_used_at_unix_secs IS NULL THEN NULL
                                      ELSE to_timestamp(GREATEST(delta.candidate_last_used_at_unix_secs, 0))
                                    END,
           removed_last_used_at = CASE
                                    WHEN delta.removed_last_used_at_unix_secs IS NULL THEN NULL
                                    ELSE to_timestamp(GREATEST(delta.removed_last_used_at_unix_secs, 0))
                                  END,
           usage_created_at = CASE
                                WHEN delta.usage_created_at_unix_secs IS NULL THEN NULL
                                ELSE to_timestamp(GREATEST(delta.usage_created_at_unix_secs, 0))
                              END;

    ALTER TABLE public.usage_counter_deltas
        DROP COLUMN IF EXISTS last_used_at_unix_secs,
        DROP COLUMN IF EXISTS candidate_last_used_at_unix_secs,
        DROP COLUMN IF EXISTS removed_last_used_at_unix_secs,
        DROP COLUMN IF EXISTS usage_created_at_unix_secs;
END
$mig$;
