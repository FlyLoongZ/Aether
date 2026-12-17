-- Remove the retired expression billing-rule engine.
--
-- `billing_rules` stored formula rules and `dimension_collectors` configured the
-- per-format dimensions they consumed. No runtime path read either table: the
-- billing service generates its rules from pricing, and the admin API was the
-- only writer. Both tables retire together with that API.
--
-- Every statement is idempotent so the migration stays harmless when replayed
-- against a freshly bootstrapped database, whose baseline no longer declares
-- them.

DROP TABLE IF EXISTS public.billing_rules;
DROP TABLE IF EXISTS public.dimension_collectors;
