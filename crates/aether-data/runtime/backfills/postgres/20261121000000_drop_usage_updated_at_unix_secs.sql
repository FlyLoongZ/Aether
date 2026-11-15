-- Retire the `usage.updated_at_unix_secs` seconds mirror.
--
-- Nothing reads it and nothing writes it any more: the readers were moved to the
-- `timestamptz` column in the previous release, the writers stopped dual-writing
-- in this one, and `20261121000000_usage_updated_at_not_null.sql` made the
-- instant column NOT NULL. Keeping the mirror would leave a column that still
-- looks like a revision stamp but silently stops advancing, which is exactly the
-- "name promises something the value no longer carries" failure this migration
-- series exists to remove.
--
-- Retirement DDL touches a hot table; bound how long the upgrade can wait for the
-- table lock instead of inheriting the migration runner's unlimited wait.
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

-- Dropped without CASCADE on purpose. If a deployment added an object that still
-- depends on the column, this backfill must fail loudly instead of silently
-- removing that object.
ALTER TABLE public.usage
    DROP COLUMN IF EXISTS updated_at_unix_secs;
