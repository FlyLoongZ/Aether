//! `/api/admin/provider-strategy` — the billing/quota/strategy views.
//!
//! `list_strategies` answers a canned list, since there is exactly one strategy.
//! `update_provider_billing` validates the billing fields, re-syncs `monthly_used_usd` from the
//! usage table whenever the request moves `quota_last_reset_at`, and writes. The figure is only
//! meaningful next to the instant the month started, so a reset that kept the old one would show
//! a fresh quota as spent; without a usage reader the stored figure is kept. `get_provider_stats`
//! summarizes usage for a window against the provider's quota, and `reset_provider_quota` zeroes
//! the figure without touching the reset instant, refusing any billing type but `monthly_quota`.
//!
//! Route dispatch stays in the app: it reads the control-plane decision, checks the family and
//! answers the `503 data unavailable` envelope, which is this binary's request lifecycle.

pub mod builders;
pub mod responses;
