-- Retire the external payment gateways and the referral programme.
--
-- `payment_orders` stays: manual wallet credits, redeem-code redemptions and
-- administrator-granted plans still write it, and `user_plan_entitlements`
-- references it.
--
-- Every statement is idempotent so the migration stays harmless when replayed
-- against a freshly bootstrapped database.

DROP TABLE IF EXISTS public.payment_callbacks;
DROP TABLE IF EXISTS public.refund_requests;
DROP TABLE IF EXISTS public.payment_gateway_configs;

DROP TABLE IF EXISTS public.referral_rewards;
DROP TABLE IF EXISTS public.user_referrals;
DROP TABLE IF EXISTS public.user_invite_codes;

DELETE FROM public.system_configs
 WHERE key IN (
   'referral_enabled',
   'referral_reward_mode',
   'referral_recharge_percent',
   'referral_headcount_amount_usd',
   'referral_headcount_trigger',
   'module.referral.enabled'
 );

UPDATE public.payment_orders
   SET gateway_response = gateway_response - '_aether_referral_v1'
 WHERE gateway_response ? '_aether_referral_v1';
