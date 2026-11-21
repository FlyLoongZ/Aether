-- Retire the `usage.updated_at_unix_secs` seconds mirror.
--
-- The canonical revision stamp is `usage.updated_at` (timestamptz); the
-- seconds mirror is neither read nor written. It survived the earlier
-- retirement wave because its only DROP lived in this backfill and the file
-- was retired by mistake. Restore the DROP under a new version so databases
-- upgraded from a released schema do not keep a dead NOT NULL column.
--
-- Retirement DDL touches a hot table; bound how long the upgrade can wait for
-- the table lock instead of inheriting the migration runner's unlimited wait.
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

-- Dropped without CASCADE on purpose. If a deployment added an object that
-- still depends on the column, this backfill must fail loudly instead of
-- silently removing that object.
ALTER TABLE public.usage
    DROP COLUMN IF EXISTS updated_at_unix_secs;
