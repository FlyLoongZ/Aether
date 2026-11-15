-- Turn the two background-task tables' epoch-second columns into real instants.
--
-- `created_at_unix_secs` and friends were `bigint` epoch seconds, so every reader
-- and writer had to cross a `from_timestamp` / `.timestamp()` boundary and the
-- column names carried the unit that the type did not. The Rust contract has been
-- `DateTime<Utc>` for a while; this is the schema catching up.
--
-- Written as "add the new column, convert, drop the old one" rather than
-- `ALTER COLUMN ... TYPE timestamptz USING to_timestamp(...)` because renaming the
-- column is part of the change. Both tables are small control-plane tables, so the
-- rewrite is cheap.
--
-- The whole body is guarded on the presence of the retired column: a database
-- bootstrapped from the current baseline already has `created_at timestamptz`
-- (the baseline fragment and the two historical `CREATE TABLE` migrations were
-- rewritten in the same release), so there is nothing to convert there.
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

DO $mig$
BEGIN
    IF NOT EXISTS (
        SELECT 1
          FROM information_schema.columns
         WHERE table_schema = 'public'
           AND table_name = 'background_task_runs'
           AND column_name = 'created_at_unix_secs'
    ) THEN
        RETURN;
    END IF;

    ALTER TABLE public.background_task_runs
        ADD COLUMN IF NOT EXISTS created_at timestamp with time zone,
        ADD COLUMN IF NOT EXISTS started_at timestamp with time zone,
        ADD COLUMN IF NOT EXISTS finished_at timestamp with time zone,
        ADD COLUMN IF NOT EXISTS updated_at timestamp with time zone;

    -- The old reader clamped a negative epoch to 1970 (`u64::try_from(..)
    -- .unwrap_or_default()`), so `GREATEST(.., 0)` reproduces it exactly instead of
    -- producing a pre-epoch instant that the reader never could.
    UPDATE public.background_task_runs AS run
       SET created_at = to_timestamp(GREATEST(run.created_at_unix_secs, 0)),
           started_at = CASE
                          WHEN run.started_at_unix_secs IS NULL THEN NULL
                          ELSE to_timestamp(GREATEST(run.started_at_unix_secs, 0))
                        END,
           finished_at = CASE
                           WHEN run.finished_at_unix_secs IS NULL THEN NULL
                           ELSE to_timestamp(GREATEST(run.finished_at_unix_secs, 0))
                         END,
           updated_at = to_timestamp(GREATEST(run.updated_at_unix_secs, 0));

    ALTER TABLE public.background_task_runs
        ALTER COLUMN created_at SET NOT NULL,
        ALTER COLUMN updated_at SET NOT NULL;

    -- Dropping the old columns drops the indexes that reference them; recreate the
    -- same indexes on the equivalent instants so ordering stays index-backed.
    ALTER TABLE public.background_task_runs
        DROP COLUMN IF EXISTS created_at_unix_secs,
        DROP COLUMN IF EXISTS started_at_unix_secs,
        DROP COLUMN IF EXISTS finished_at_unix_secs,
        DROP COLUMN IF EXISTS updated_at_unix_secs;

    CREATE INDEX IF NOT EXISTS idx_background_task_runs_created_at
        ON public.background_task_runs USING btree (created_at DESC);
    CREATE INDEX IF NOT EXISTS idx_background_task_runs_status_created
        ON public.background_task_runs USING btree (status, created_at DESC, updated_at DESC);
    CREATE INDEX IF NOT EXISTS idx_background_task_runs_kind_created
        ON public.background_task_runs USING btree (kind, created_at DESC, updated_at DESC);

    ALTER TABLE public.background_task_events
        ADD COLUMN IF NOT EXISTS created_at timestamp with time zone;

    UPDATE public.background_task_events AS event
       SET created_at = to_timestamp(GREATEST(event.created_at_unix_secs, 0));

    ALTER TABLE public.background_task_events
        ALTER COLUMN created_at SET NOT NULL;

    ALTER TABLE public.background_task_events
        DROP COLUMN IF EXISTS created_at_unix_secs;

    CREATE INDEX IF NOT EXISTS idx_background_task_events_run_id
        ON public.background_task_events USING btree (run_id, created_at ASC);
END
$mig$;
