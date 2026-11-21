
-- Effects of retired migrations, consolidated into the baseline.
--
-- Every block below is the statement the retired migration used to run, in the
-- same version order. The baseline runs before every other migration, so a
-- database that has not applied the retired version still ends up with the
-- same shape, and a database that already carries these tables (an install
-- upgraded from the Python/alembic era) still receives the column additions,
-- nullability relaxations and type conversions those migrations provided, even
-- though `CREATE TABLE IF NOT EXISTS` skips its own definition for that table.
--
-- Rules for this fragment:
--   * only idempotent statements (`IF NOT EXISTS`, `DROP CONSTRAINT IF EXISTS`,
--     `ALTER COLUMN ... TYPE` on an already-converted column);
--   * the declared type is the *current* one, so the trimmed baseline and the
--     empty-database snapshot describe the same column;
--   * no data rewrites: data migrations stay in their own versioned file.
--
-- Retired versions folded here, in order:
--   20260406000000_add_provider_endpoints_health_score
--   20260505000000_sync_core_export_columns
--   20260507000000_cascade_announcement_reads_on_delete
--   20260507120000_add_management_token_permissions
--   20260508000000_add_proxy_node_metrics
--   20260510000000_normalize_management_token_jsonb
--   20260520000000_add_api_key_ip_rules
--   20260711000000_normalize_provider_upstream_metadata_jsonb
--   20260827040000_expand_proxy_password_ciphertext

--
-- 20260406000000_add_provider_endpoints_health_score
--

ALTER TABLE public.provider_endpoints
    ADD COLUMN IF NOT EXISTS health_score double precision DEFAULT 1.0 NOT NULL;


--
-- 20260505000000_sync_core_export_columns
--

ALTER TABLE public.users
    ADD COLUMN IF NOT EXISTS external_id character varying(255),
    ADD COLUMN IF NOT EXISTS metadata jsonb;

ALTER TABLE public.api_keys
    ADD COLUMN IF NOT EXISTS key_prefix character varying(64),
    ADD COLUMN IF NOT EXISTS status character varying(64) DEFAULT 'active'::character varying NOT NULL,
    ADD COLUMN IF NOT EXISTS metadata jsonb;

ALTER TABLE public.providers
    ADD COLUMN IF NOT EXISTS priority bigint DEFAULT 0 NOT NULL;

ALTER TABLE public.provider_api_keys
    ADD COLUMN IF NOT EXISTS status character varying(64) DEFAULT 'active'::character varying NOT NULL,
    ADD COLUMN IF NOT EXISTS weight bigint DEFAULT 1 NOT NULL,
    ADD COLUMN IF NOT EXISTS metadata jsonb;

ALTER TABLE public.provider_endpoints
    ADD COLUMN IF NOT EXISTS name character varying(255),
    ADD COLUMN IF NOT EXISTS weight bigint DEFAULT 1 NOT NULL,
    ADD COLUMN IF NOT EXISTS metadata jsonb;

ALTER TABLE public.provider_endpoints
    ALTER COLUMN api_format DROP NOT NULL;

ALTER TABLE public.global_models
    ADD COLUMN IF NOT EXISTS metadata jsonb;

ALTER TABLE public.global_models
    ALTER COLUMN display_name DROP NOT NULL,
    ALTER COLUMN default_tiered_pricing DROP NOT NULL;

ALTER TABLE public.models
    ADD COLUMN IF NOT EXISTS global_model_name character varying(255),
    ADD COLUMN IF NOT EXISTS api_format character varying(128),
    ADD COLUMN IF NOT EXISTS metadata jsonb;

ALTER TABLE public.models
    ALTER COLUMN global_model_id DROP NOT NULL;

ALTER TABLE public.usage
    ADD COLUMN IF NOT EXISTS cache_creation_ephemeral_5m_input_tokens integer DEFAULT 0 NOT NULL,
    ADD COLUMN IF NOT EXISTS cache_creation_ephemeral_1h_input_tokens integer DEFAULT 0 NOT NULL;


--
-- 20260507000000_cascade_announcement_reads_on_delete
--

ALTER TABLE public.announcement_reads
    DROP CONSTRAINT IF EXISTS announcement_reads_announcement_id_fkey;

ALTER TABLE public.announcement_reads
    ADD CONSTRAINT announcement_reads_announcement_id_fkey
    FOREIGN KEY (announcement_id)
    REFERENCES public.announcements(id)
    ON DELETE CASCADE;


--
-- 20260507120000_add_management_token_permissions
-- 20260510000000_normalize_management_token_jsonb
--

ALTER TABLE public.management_tokens
    DROP CONSTRAINT IF EXISTS check_allowed_ips_not_empty;

ALTER TABLE public.management_tokens
    ADD COLUMN IF NOT EXISTS permissions jsonb;

ALTER TABLE public.management_tokens
    ALTER COLUMN allowed_ips TYPE jsonb USING allowed_ips::jsonb,
    ALTER COLUMN permissions TYPE jsonb USING permissions::jsonb;

ALTER TABLE public.management_tokens
    ADD CONSTRAINT check_allowed_ips_not_empty CHECK (
        CASE
            WHEN allowed_ips IS NULL OR allowed_ips = 'null'::jsonb THEN TRUE
            WHEN jsonb_typeof(allowed_ips) = 'array' THEN jsonb_array_length(allowed_ips) > 0
            ELSE FALSE
        END
    );


--
-- 20260508000000_add_proxy_node_metrics
--
-- The metric tables this migration introduced were dropped again by
-- 20261019010000_remove_proxy_tunnel.sql, so only the event column survives.
-- It is declared as jsonb here because 20260923130000 converts it anyway.

ALTER TABLE public.proxy_node_events
    ADD COLUMN IF NOT EXISTS event_metadata jsonb;


--
-- 20260520000000_add_api_key_ip_rules
--

ALTER TABLE public.api_keys
    ADD COLUMN IF NOT EXISTS ip_rules jsonb;

ALTER TABLE public.api_keys
    ALTER COLUMN ip_rules TYPE jsonb USING ip_rules::jsonb;


--
-- 20260711000000_normalize_provider_upstream_metadata_jsonb
--

ALTER TABLE public.provider_api_keys
    ALTER COLUMN upstream_metadata TYPE jsonb USING upstream_metadata::jsonb;


--
-- 20260827040000_expand_proxy_password_ciphertext
--

ALTER TABLE public.proxy_nodes
    ALTER COLUMN proxy_password TYPE text;

