-- Remove the provider key pool (号池) surface.
--
-- The pool is one table plus JSON-only configuration. Every statement is
-- idempotent so the migration stays harmless when replayed against a freshly
-- bootstrapped database, whose baseline still declares `pool_member_scores`
-- before this version runs.

DROP TABLE IF EXISTS public.pool_member_scores;

-- Per-provider pool configuration: scheduling presets, cooldowns, probes,
-- score weights and the automatic-removal flags. The key lives only inside
-- `providers.config`, so no column is dropped.
UPDATE public.providers
   SET config = config - 'pool_advanced'
 WHERE jsonb_typeof(config) = 'object'
   AND config ? 'pool_advanced';

-- Routing groups carried per-provider pool priority overrides and per-model
-- pool policy overrides. Historical versions are audit rows and stay as they
-- were written; only the live group config is cleaned.
UPDATE public.routing_groups AS groups
   SET config_json = jsonb_set(
         groups.config_json,
         '{model_policies}',
         (
             SELECT COALESCE(
                 jsonb_agg(
                     policy - 'pool_priority_overrides' - 'pool_policy_overrides'
                     ORDER BY ordinality
                 ),
                 '[]'::jsonb
             )
               FROM jsonb_array_elements(groups.config_json -> 'model_policies')
                    WITH ORDINALITY AS policies(policy, ordinality)
         )
       )
 WHERE jsonb_typeof(groups.config_json -> 'model_policies') = 'array'
   AND EXISTS (
       SELECT 1
         FROM jsonb_array_elements(groups.config_json -> 'model_policies') AS policy
        WHERE policy ? 'pool_priority_overrides'
           OR policy ? 'pool_policy_overrides'
   );

-- Management tokens lose the removed permission scope. A token that only held
-- pool permissions cannot be given a replacement scope on the operator's
-- behalf: granting a different permission silently widens what the token can
-- do. Such tokens are disabled and logged so they can be reissued explicitly.
DO $$
DECLARE
    affected text;
BEGIN
    SELECT string_agg(tokens.id || ' (' || tokens.name || ')', ', ' ORDER BY tokens.id)
      INTO affected
      FROM public.management_tokens AS tokens
     WHERE jsonb_typeof(tokens.permissions) = 'array'
       AND tokens.permissions ?| ARRAY[
           'admin:pool:read',
           'admin:pool:write',
           'admin:pool:admin'
       ]
       AND NOT EXISTS (
           SELECT 1
             FROM jsonb_array_elements_text(tokens.permissions) AS permission
            WHERE permission NOT LIKE 'admin:pool:%'
       );
    IF affected IS NOT NULL THEN
        RAISE NOTICE
            'provider key pool removal disabled management tokens that only held pool permissions: %',
            affected;
    END IF;
END
$$;

WITH filtered AS (
    SELECT
        id,
        COALESCE(
            (
                SELECT jsonb_agg(permission ORDER BY permission)
                FROM jsonb_array_elements_text(permissions) AS permission
                WHERE permission NOT LIKE 'admin:pool:%'
            ),
            '[]'::jsonb
        ) AS remaining
    FROM public.management_tokens
    WHERE jsonb_typeof(permissions) = 'array'
      AND permissions ?| ARRAY[
          'admin:pool:read',
          'admin:pool:write',
          'admin:pool:admin'
      ]
)
UPDATE public.management_tokens AS tokens
SET permissions = filtered.remaining,
    is_active = CASE
        WHEN jsonb_array_length(filtered.remaining) = 0 THEN false
        ELSE tokens.is_active
    END
FROM filtered
WHERE tokens.id = filtered.id;

-- The pool-abnormal notification item had no producer; drop it. The
-- provider-quota alert keeps its key but loses the stale 号池 wording.
UPDATE public.system_configs AS configs
   SET value = (
       SELECT COALESCE(jsonb_agg(
           CASE
               WHEN item ->> 'key' = 'provider_quota_alert'
                AND item ->> 'name' = '号池额度不足'
                   THEN jsonb_set(item, '{name}', '"额度不足"'::jsonb)
               ELSE item
           END
           ORDER BY ordinality
       ) FILTER (WHERE item ->> 'key' IS DISTINCT FROM 'provider_pool_abnormal'), '[]'::jsonb)
         FROM jsonb_array_elements(configs.value)
              WITH ORDINALITY AS items(item, ordinality)
   )
 WHERE configs.key = 'module.important_notification.items'
   AND jsonb_typeof(configs.value) = 'array'
   AND (
       configs.value @> '[{"key":"provider_pool_abnormal"}]'::jsonb
       OR configs.value @> '[{"key":"provider_quota_alert"}]'::jsonb
   );

-- Background-task history for the workers this removal deletes. The database
-- connection-pool monitor (`pool.monitor.worker`) is unrelated and stays.
DELETE FROM public.background_task_events
 WHERE run_id IN (
     SELECT id FROM public.background_task_runs
      WHERE task_key IN (
          'pool.score.rebuild.worker',
          'pool.quota.probe.worker',
          'account.self_check.worker'
      )
 );
DELETE FROM public.background_task_runs
 WHERE task_key IN (
     'pool.score.rebuild.worker',
     'pool.quota.probe.worker',
     'account.self_check.worker'
 );
