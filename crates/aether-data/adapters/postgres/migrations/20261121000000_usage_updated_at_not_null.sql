-- Stage 3 of the usage revision-stamp migration: `usage.updated_at` becomes the
-- single, non-nullable revision stamp.
--
-- Stage 1 (20261120000000_add_usage_updated_at.sql) added the nullable column and
-- backfilled history. Stage 2 moved every reader over, so nothing reads
-- `usage.updated_at_unix_secs` any more. This stage finishes the write contract:
-- the column can no longer be NULL, and a writer that neglects to state a
-- revision gets the server clock instead of a hole.
--
-- Hot table: bound how long the upgrade may queue for a lock.
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

-- Idempotent: fills only rows that are still NULL. On a database that ran the
-- stage-1 backfill and the dual-writing release this touches nothing.
UPDATE public.usage
   SET updated_at = created_at
 WHERE updated_at IS NULL;

-- Setting a DEFAULT on a column that already exists is a catalog-only change, so
-- this does not rewrite the table. The application always supplies the event
-- time; the default covers hand-written inserts (fixtures, one-off repairs) so
-- they cannot leave the revision NULL.
ALTER TABLE public.usage
    ALTER COLUMN updated_at SET DEFAULT now();

-- Prove NOT NULL without an ACCESS EXCLUSIVE table scan: add the check as NOT
-- VALID (instant), validate it under SHARE UPDATE EXCLUSIVE (does not block
-- writers), then let SET NOT NULL reuse the validated constraint instead of
-- scanning, and finally drop the scaffolding constraint.
DO $mig$
BEGIN
    IF NOT EXISTS (
        SELECT 1
          FROM pg_constraint
         WHERE conname = 'usage_updated_at_not_null'
           AND conrelid = 'public.usage'::regclass
    ) THEN
        ALTER TABLE public.usage
            ADD CONSTRAINT usage_updated_at_not_null
            CHECK (updated_at IS NOT NULL) NOT VALID;
    END IF;
END
$mig$;

ALTER TABLE public.usage VALIDATE CONSTRAINT usage_updated_at_not_null;

ALTER TABLE public.usage ALTER COLUMN updated_at SET NOT NULL;

ALTER TABLE public.usage DROP CONSTRAINT IF EXISTS usage_updated_at_not_null;

-- The legacy seconds mirror is dropped by the paired runtime backfill
-- (20261121000000_drop_usage_updated_at_unix_secs.sql), not here: schema
-- migrations run before backfills, and a database upgrading from an older
-- release still needs the column to exist while the older migrations replay.
