//! Plan usage policy: the pure half.
//!
//! Everything here is a pure function of already-read inputs — entitlements in,
//! compiled rules and calendar windows out. Nothing in this module is `async`,
//! and nothing touches a cache, a gate, or a repository. That is deliberate:
//! the stateful half (single-flight policy loading, admission gates, the durable
//! request/cost ledgers) stays in the gateway, which is the imperative shell.
//!
//! Splitting it this way is the Rust reading of *Functional Core, Imperative
//! Shell*: "a pure core needs neither `async` nor `Send/Sync`". If this module
//! ever needs either, side effects have leaked back in.

use std::collections::BTreeMap;

use aether_data_contracts::repository::billing::{
    parse_usage_policy_entitlements, UsagePolicyMetric, UsagePolicyWindow,
    UserPlanEntitlementRecord,
};
use aether_data_contracts::repository::settlement::{
    UsagePolicyCostWindow, UsagePolicyRequestWindow,
};
use chrono::{DateTime, Datelike, TimeZone, Utc, Weekday};

/// Calendar windows with no configured timezone use the gateway's own default.
const DEFAULT_CALENDAR_TIMEZONE: &str = "Asia/Shanghai";

/// A rule compiler rejected its input.
///
/// Deliberately not the gateway's error type: the core must not know about the
/// app, and the app converts once at the boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanPolicyError(String);

impl PlanPolicyError {
    pub fn calendar_window_out_of_range() -> Self {
        Self("usage policy calendar window is out of range".to_string())
    }
}

impl From<String> for PlanPolicyError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for PlanPolicyError {
    fn from(message: &str) -> Self {
        Self(message.to_string())
    }
}

impl std::fmt::Display for PlanPolicyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for PlanPolicyError {}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct EffectivePlanUsagePolicy {
    pub request_rules: Vec<EffectiveRequestRule>,
    pub cost_rules: Vec<EffectiveCostRule>,
    pub concurrency_limit: Option<u64>,
    pub valid_until_unix_secs: Option<u64>,
}

impl aether_cache::CacheWeight for EffectivePlanUsagePolicy {
    fn cache_weight(&self) -> usize {
        let rules = self
            .request_rules
            .iter()
            .map(|rule| rule.identity.capacity())
            .sum::<usize>()
            + self
                .cost_rules
                .iter()
                .map(|rule| rule.identity.capacity())
                .sum::<usize>()
            + (self.request_rules.capacity() * std::mem::size_of::<EffectiveRequestRule>())
            + (self.cost_rules.capacity() * std::mem::size_of::<EffectiveCostRule>());
        aether_cache::value_weight::<Self>(rules)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectiveRequestRule {
    pub identity: String,
    pub window: UsagePolicyWindow,
    pub limit: u64,
    pub entitlement_period: Option<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectiveCostRule {
    pub identity: String,
    pub window: UsagePolicyWindow,
    pub limit_cost_units: u64,
    pub entitlement_period: Option<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeRequestRule {
    pub key: String,
    pub limit: u64,
    pub window_seconds: u64,
    pub retention_seconds: u64,
    pub retry_after: u64,
    pub window: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableRequestRule {
    pub window: UsagePolicyRequestWindow,
    pub retry_after: u64,
    pub label: &'static str,
    pub influence_ends_at_unix_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeCostRule {
    pub window: UsagePolicyCostWindow,
    pub retry_after: u64,
    pub label: &'static str,
    pub influence_ends_at_unix_secs: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanUsagePolicyRejection {
    pub metric: &'static str,
    pub limit: f64,
    pub retry_after: u64,
    pub window: &'static str,
}

pub fn request_rule_uses_runtime_state(rule: &&EffectiveRequestRule) -> bool {
    matches!(rule.window, UsagePolicyWindow::Rolling { seconds } if seconds <= 60)
}

/// Lift an injected "now" (unix seconds) into the instant domain so entitlement
/// staleness is decided by `DateTime`'s own ordering.
///
/// A count the calendar cannot represent means "as late as expressible", which
/// preserves the answers the integer comparison gave for such a sentinel.
fn policy_now(now_unix_secs: u64) -> DateTime<Utc> {
    i64::try_from(now_unix_secs)
        .ok()
        .and_then(|secs| DateTime::<Utc>::from_timestamp(secs, 0))
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

/// Narrow a stored instant back to unix seconds for the window machinery, whose
/// ledger and calendar arithmetic is scalar by design.
fn entitlement_unix_secs(at: DateTime<Utc>) -> u64 {
    at.timestamp().max(0) as u64
}

pub fn compile_effective_policy(
    entitlements: &[UserPlanEntitlementRecord],
    now_unix_secs: u64,
) -> Result<EffectivePlanUsagePolicy, PlanPolicyError> {
    let mut request_rules = BTreeMap::<String, EffectiveRequestRule>::new();
    let mut cost_rules = BTreeMap::<String, EffectiveCostRule>::new();
    let mut concurrency_limit = None::<u64>;
    let mut valid_until_unix_secs = None::<u64>;
    let now = policy_now(now_unix_secs);

    for entitlement in entitlements.iter().filter(|entitlement| {
        entitlement.status == "active"
            && entitlement.starts_at <= now
            && entitlement.expires_at > now
    }) {
        valid_until_unix_secs = Some(
            valid_until_unix_secs
                .map_or(entitlement_unix_secs(entitlement.expires_at), |current| {
                    current.min(entitlement_unix_secs(entitlement.expires_at))
                }),
        );
        let policies = parse_usage_policy_entitlements(&entitlement.entitlements_snapshot)
            .map_err(|error| PlanPolicyError::from(error.to_string()))?;
        for policy in policies {
            for rule in policy.rules {
                match rule.metric {
                    UsagePolicyMetric::Concurrency => {
                        let limit = rule.request_limit().ok_or_else(|| {
                            PlanPolicyError::from(
                                "validated concurrency usage policy lost its integer limit"
                                    .to_string(),
                            )
                        })?;
                        concurrency_limit =
                            Some(concurrency_limit.map_or(limit, |current| current.min(limit)));
                    }
                    UsagePolicyMetric::RequestCount => {
                        let limit = rule.request_limit().ok_or_else(|| {
                            PlanPolicyError::from(
                                "validated request-count usage policy lost its integer limit"
                                    .to_string(),
                            )
                        })?;
                        let (identity, entitlement_period) = match &rule.window {
                            UsagePolicyWindow::SubscriptionPeriod => (
                                format!("subscription:{}", entitlement.id),
                                Some((
                                    entitlement_unix_secs(entitlement.starts_at),
                                    entitlement_unix_secs(entitlement.expires_at),
                                )),
                            ),
                            window => (window_identity(window), None),
                        };
                        let candidate = EffectiveRequestRule {
                            identity: identity.clone(),
                            window: rule.window,
                            limit,
                            entitlement_period,
                        };
                        request_rules
                            .entry(identity)
                            .and_modify(|current| {
                                if candidate.limit < current.limit {
                                    *current = candidate.clone();
                                }
                            })
                            .or_insert(candidate);
                    }
                    UsagePolicyMetric::ActualCostUsd => {
                        let limit_cost_units = rule.cost_limit_units().ok_or_else(|| {
                            PlanPolicyError::from(
                                "validated cost usage policy lost its fixed-point limit"
                                    .to_string(),
                            )
                        })?;
                        let (identity, entitlement_period) = match &rule.window {
                            UsagePolicyWindow::SubscriptionPeriod => (
                                format!("subscription:{}", entitlement.id),
                                Some((
                                    entitlement_unix_secs(entitlement.starts_at),
                                    entitlement_unix_secs(entitlement.expires_at),
                                )),
                            ),
                            window => (window_identity(window), None),
                        };
                        let candidate = EffectiveCostRule {
                            identity: identity.clone(),
                            window: rule.window,
                            limit_cost_units,
                            entitlement_period,
                        };
                        cost_rules
                            .entry(identity)
                            .and_modify(|current| {
                                if candidate.limit_cost_units < current.limit_cost_units {
                                    *current = candidate.clone();
                                }
                            })
                            .or_insert(candidate);
                    }
                }
            }
        }
    }

    Ok(EffectivePlanUsagePolicy {
        request_rules: request_rules.into_values().collect(),
        cost_rules: cost_rules.into_values().collect(),
        concurrency_limit,
        valid_until_unix_secs,
    })
}

pub fn window_identity(window: &UsagePolicyWindow) -> String {
    match window {
        UsagePolicyWindow::Rolling { seconds } => format!("rolling:{seconds}"),
        UsagePolicyWindow::CalendarDay { timezone } => {
            format!(
                "calendar_day:{}",
                effective_timezone_name(timezone.as_deref())
            )
        }
        UsagePolicyWindow::CalendarWeek {
            timezone,
            week_start,
        } => format!(
            "calendar_week:{}:{week_start}",
            effective_timezone_name(timezone.as_deref())
        ),
        UsagePolicyWindow::CalendarMonth { timezone } => {
            format!(
                "calendar_month:{}",
                effective_timezone_name(timezone.as_deref())
            )
        }
        UsagePolicyWindow::SubscriptionPeriod => "subscription_period".to_string(),
        UsagePolicyWindow::Concurrent => "concurrent".to_string(),
    }
}

pub fn runtime_request_rule(
    user_id: &str,
    rule: &EffectiveRequestRule,
    now_unix_secs: u64,
) -> Result<RuntimeRequestRule, PlanPolicyError> {
    let (bucket, window_seconds, retry_after, window) = match &rule.window {
        UsagePolicyWindow::Rolling { seconds } => (
            "sliding".to_string(),
            *seconds,
            *seconds,
            rolling_label(*seconds),
        ),
        UsagePolicyWindow::CalendarDay { timezone } => {
            calendar_bucket(now_unix_secs, timezone.as_deref(), CalendarWindow::Day, 1)?
        }
        UsagePolicyWindow::CalendarWeek {
            timezone,
            week_start,
        } => calendar_bucket(
            now_unix_secs,
            timezone.as_deref(),
            CalendarWindow::Week,
            *week_start,
        )?,
        UsagePolicyWindow::CalendarMonth { timezone } => {
            calendar_bucket(now_unix_secs, timezone.as_deref(), CalendarWindow::Month, 1)?
        }
        UsagePolicyWindow::SubscriptionPeriod => {
            let (starts_at, expires_at) = rule.entitlement_period.ok_or_else(|| {
                PlanPolicyError::from(
                    "subscription period usage policy is missing its entitlement period"
                        .to_string(),
                )
            })?;
            let window_seconds = expires_at.saturating_sub(starts_at).max(1);
            let remaining = expires_at.saturating_sub(now_unix_secs).max(1);
            (
                starts_at.to_string(),
                window_seconds,
                remaining,
                "subscription_period",
            )
        }
        UsagePolicyWindow::Concurrent => {
            return Err(PlanPolicyError::from(
                "concurrent window reached request counter compiler".to_string(),
            ));
        }
    };
    Ok(RuntimeRequestRule {
        key: format!("plan-usage:user:{{{user_id}}}:{}:{bucket}", rule.identity),
        limit: rule.limit,
        window_seconds: window_seconds.max(1),
        retention_seconds: retry_after.max(1),
        retry_after: retry_after.max(1),
        window,
    })
}

pub fn durable_request_rule(
    rule: &EffectiveRequestRule,
    admitted_at_unix_secs: u64,
) -> Result<DurableRequestRule, PlanPolicyError> {
    let (starts_at, ends_at, retry_after, label) =
        usage_window_bounds(&rule.window, rule.entitlement_period, admitted_at_unix_secs)
            .map_err(|error| PlanPolicyError::from(error.to_string()))?;
    Ok(DurableRequestRule {
        window: UsagePolicyRequestWindow {
            starts_at_unix_secs: starts_at,
            ends_at_unix_secs: ends_at,
            limit_requests: rule.limit,
        },
        retry_after,
        label,
        influence_ends_at_unix_secs: match &rule.window {
            UsagePolicyWindow::Rolling { seconds } => admitted_at_unix_secs
                .saturating_add(*seconds)
                .saturating_add(1),
            _ => ends_at,
        },
    })
}

pub fn runtime_cost_rule(
    rule: &EffectiveCostRule,
    admitted_at_unix_secs: u64,
) -> Result<RuntimeCostRule, PlanPolicyError> {
    let (starts_at, ends_at, retry_after, label) =
        usage_window_bounds(&rule.window, rule.entitlement_period, admitted_at_unix_secs)?;
    Ok(RuntimeCostRule {
        window: UsagePolicyCostWindow {
            window_id: format!("{}:{starts_at}", rule.identity),
            starts_at_unix_secs: starts_at,
            ends_at_unix_secs: ends_at,
            limit_cost_units: rule.limit_cost_units,
        },
        retry_after,
        label,
        influence_ends_at_unix_secs: match &rule.window {
            UsagePolicyWindow::Rolling { seconds } => admitted_at_unix_secs
                .saturating_add(*seconds)
                .saturating_add(1),
            _ => ends_at,
        },
    })
}

pub fn usage_window_bounds(
    window: &UsagePolicyWindow,
    entitlement_period: Option<(u64, u64)>,
    now_unix_secs: u64,
) -> Result<(u64, u64, u64, &'static str), PlanPolicyError> {
    match window {
        UsagePolicyWindow::Rolling { seconds } => Ok((
            now_unix_secs.saturating_sub(*seconds),
            now_unix_secs.saturating_add(1),
            *seconds,
            rolling_label(*seconds),
        )),
        UsagePolicyWindow::CalendarDay { timezone } => {
            calendar_window_bounds(now_unix_secs, timezone.as_deref(), CalendarWindow::Day, 1)
        }
        UsagePolicyWindow::CalendarWeek {
            timezone,
            week_start,
        } => calendar_window_bounds(
            now_unix_secs,
            timezone.as_deref(),
            CalendarWindow::Week,
            *week_start,
        ),
        UsagePolicyWindow::CalendarMonth { timezone } => {
            calendar_window_bounds(now_unix_secs, timezone.as_deref(), CalendarWindow::Month, 1)
        }
        UsagePolicyWindow::SubscriptionPeriod => {
            let (starts_at, ends_at) = entitlement_period.ok_or_else(|| {
                PlanPolicyError::from(
                    "subscription period cost policy is missing its entitlement period".to_string(),
                )
            })?;
            Ok((
                starts_at,
                ends_at,
                ends_at.saturating_sub(now_unix_secs).max(1),
                "subscription_period",
            ))
        }
        UsagePolicyWindow::Concurrent => Err(PlanPolicyError::from(
            "concurrent window reached cost policy compiler".to_string(),
        )),
    }
}

pub fn rolling_label(seconds: u64) -> &'static str {
    match seconds {
        1 => "qps",
        60 => "rpm",
        _ => "rolling",
    }
}

#[derive(Clone, Copy)]
pub enum CalendarWindow {
    Day,
    Week,
    Month,
}

pub fn calendar_bucket(
    now_unix_secs: u64,
    timezone: Option<&str>,
    kind: CalendarWindow,
    week_start: u8,
) -> Result<(String, u64, u64, &'static str), PlanPolicyError> {
    let timezone = effective_timezone_name(timezone)
        .parse::<chrono_tz::Tz>()
        .map_err(|_| {
            PlanPolicyError::from("usage policy contains an invalid timezone".to_string())
        })?;
    let now = Utc
        .timestamp_opt(i64::try_from(now_unix_secs).unwrap_or(i64::MAX), 0)
        .single()
        .ok_or_else(|| PlanPolicyError::from("usage policy timestamp is out of range".to_string()))?
        .with_timezone(&timezone);
    let current_date = now.date_naive();
    let (start_date, end_date, label) = match kind {
        CalendarWindow::Day => (
            current_date,
            current_date
                .succ_opt()
                .ok_or_else(PlanPolicyError::calendar_window_out_of_range)?,
            "calendar_day",
        ),
        CalendarWindow::Week => {
            let current = weekday_number(current_date.weekday());
            let elapsed = (current + 7 - u32::from(week_start)) % 7;
            let start = current_date - chrono::Duration::days(i64::from(elapsed));
            (
                start,
                start
                    .checked_add_days(chrono::Days::new(7))
                    .ok_or_else(PlanPolicyError::calendar_window_out_of_range)?,
                "calendar_week",
            )
        }
        CalendarWindow::Month => {
            let start = current_date
                .with_day(1)
                .ok_or_else(PlanPolicyError::calendar_window_out_of_range)?;
            let (year, month) = if start.month() == 12 {
                (start.year() + 1, 1)
            } else {
                (start.year(), start.month() + 1)
            };
            (
                start,
                chrono::NaiveDate::from_ymd_opt(year, month, 1)
                    .ok_or_else(PlanPolicyError::calendar_window_out_of_range)?,
                "calendar_month",
            )
        }
    };
    let start = timezone
        .from_local_datetime(
            &start_date
                .and_hms_opt(0, 0, 0)
                .ok_or_else(PlanPolicyError::calendar_window_out_of_range)?,
        )
        .earliest()
        .ok_or_else(PlanPolicyError::calendar_window_out_of_range)?;
    let end = timezone
        .from_local_datetime(
            &end_date
                .and_hms_opt(0, 0, 0)
                .ok_or_else(PlanPolicyError::calendar_window_out_of_range)?,
        )
        .latest()
        .ok_or_else(PlanPolicyError::calendar_window_out_of_range)?;
    let end_unix = u64::try_from(end.timestamp())
        .map_err(|_| PlanPolicyError::calendar_window_out_of_range())?;
    let start_unix = u64::try_from(start.timestamp())
        .map_err(|_| PlanPolicyError::calendar_window_out_of_range())?;
    let window_seconds = end_unix.saturating_sub(start_unix).max(1);
    let remaining = end_unix.saturating_sub(now_unix_secs).max(1);
    Ok((
        start.timestamp().to_string(),
        window_seconds,
        remaining,
        label,
    ))
}

pub fn calendar_window_bounds(
    now_unix_secs: u64,
    timezone: Option<&str>,
    kind: CalendarWindow,
    week_start: u8,
) -> Result<(u64, u64, u64, &'static str), PlanPolicyError> {
    let (start, window_seconds, retry_after, label) =
        calendar_bucket(now_unix_secs, timezone, kind, week_start)?;
    let starts_at_unix_secs = start.parse::<u64>().map_err(|_| {
        PlanPolicyError::from("calendar usage policy produced an invalid epoch".to_string())
    })?;
    Ok((
        starts_at_unix_secs,
        starts_at_unix_secs.saturating_add(window_seconds),
        retry_after,
        label,
    ))
}

pub fn effective_timezone_name(explicit: Option<&str>) -> String {
    explicit
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            std::env::var("APP_TIMEZONE")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| value.parse::<chrono_tz::Tz>().is_ok())
        })
        .unwrap_or_else(|| DEFAULT_CALENDAR_TIMEZONE.to_string())
}

pub fn weekday_number(weekday: Weekday) -> u32 {
    weekday.num_days_from_monday() + 1
}
