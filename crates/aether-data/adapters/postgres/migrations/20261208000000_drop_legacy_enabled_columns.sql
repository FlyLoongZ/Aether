-- Retire the legacy boolean mirrors on provider catalog rows.
--
-- `enabled` predates `is_active` and has had no reader or writer in the Rust
-- gateway for several releases. The two historical backfills that kept the
-- copies in sync are guarded by `information_schema`, so they become no-ops
-- once these columns are gone.
ALTER TABLE public.providers
    DROP COLUMN IF EXISTS enabled;

ALTER TABLE public.provider_endpoints
    DROP COLUMN IF EXISTS enabled;

ALTER TABLE public.models
    DROP COLUMN IF EXISTS enabled;

ALTER TABLE public.global_models
    DROP COLUMN IF EXISTS enabled;
