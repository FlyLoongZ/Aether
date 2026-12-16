-- Remove the retired LDAP authentication configuration.
--
-- Every statement is idempotent so the migration stays harmless when replayed
-- against a freshly bootstrapped database, whose baseline still declares
-- `ldap_configs` and the two user columns before this version runs.

DROP TABLE IF EXISTS public.ldap_configs;

ALTER TABLE public.users DROP COLUMN IF EXISTS ldap_dn;
ALTER TABLE public.users DROP COLUMN IF EXISTS ldap_username;

DELETE FROM public.system_configs
 WHERE key = 'module.ldap.enabled';
