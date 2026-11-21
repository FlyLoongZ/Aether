-- Retire the pre-`api_key` credential mirror.
--
-- Older releases stored provider credentials in `provider_api_keys.encrypted_key`.
-- The current writer only uses `api_key`; the legacy value is intentionally not
-- migrated, so drop the column directly.
ALTER TABLE public.provider_api_keys
    DROP COLUMN IF EXISTS encrypted_key;
