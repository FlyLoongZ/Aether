-- `admin_user_wallet_balance_batches.created_at_unix_secs` / `updated_at_unix_secs`
-- become real instants.
--
-- The table is a small idempotency ledger for admin wallet balance batches: one row
-- per (admin user, idempotency key). Both columns are write-only bookkeeping — no
-- read path selects them, no index references them — so the conversion only has to
-- preserve the stored value.
--
-- The old columns held epoch seconds produced by `Utc::now().timestamp().max(0)`, so
-- the values are already whole seconds and non-negative; `to_timestamp` reproduces
-- them exactly. `GREATEST(.., 0)` keeps the conversion total even if a hand-inserted
-- row ever carried a negative value.
--
-- Guarded on the old columns still existing: `runtime/schema/drivers/postgres/baseline/
-- 001_types_and_tables.sql`, `migrations/20260403000000_baseline.sql`, the historical
-- `20260923000000_add_admin_wallet_batch_idempotency.sql` and
-- `runtime/schema/bootstrap/postgres/000_snapshot.sql` all create the table with
-- `timestamp with time zone` already, so a fresh database returns immediately.

SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

DO $mig$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND table_name = 'admin_user_wallet_balance_batches'
          AND column_name = 'created_at_unix_secs'
    ) THEN
        RETURN;
    END IF;

    ALTER TABLE public.admin_user_wallet_balance_batches
        ADD COLUMN IF NOT EXISTS created_at timestamp with time zone,
        ADD COLUMN IF NOT EXISTS updated_at timestamp with time zone;

    UPDATE public.admin_user_wallet_balance_batches
    SET created_at = to_timestamp(GREATEST(created_at_unix_secs, 0)),
        updated_at = to_timestamp(GREATEST(updated_at_unix_secs, 0));

    ALTER TABLE public.admin_user_wallet_balance_batches
        DROP COLUMN created_at_unix_secs,
        DROP COLUMN updated_at_unix_secs;

    ALTER TABLE public.admin_user_wallet_balance_batches
        ALTER COLUMN created_at SET NOT NULL,
        ALTER COLUMN updated_at SET NOT NULL;
END
$mig$;
