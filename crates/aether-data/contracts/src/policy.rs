//! Pure policy vocabularies shared by the data layer and the admin views.
//!
//! A user's effective rate limit is the intersection of their group's policy and
//! their own override. The request path enforces it and the admin views display
//! it, so both sides have to agree on how "unlimited", "limited" and "not
//! configured" combine — including that a group-level "unlimited" widens rather
//! than narrows. The rules are pure and live here instead of in each caller; a
//! second copy drifts silently because nothing compares the two.
//!
//! `None` means "this source imposes no restriction"; `Some(Unlimited)` is an
//! explicit decision that anyone may pass.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RateLimitRestriction {
    Unlimited,
    Limited(i32),
}

/// Read the stored `rate_limit_mode` / `rate_limit` pair.
///
/// Only `custom` carries a restriction; every other mode leaves the decision to
/// the other source.
pub fn rate_limit_restriction_from_mode(
    mode: &str,
    rate_limit: Option<i32>,
) -> Option<RateLimitRestriction> {
    match mode {
        "custom" => {
            let rate_limit = rate_limit.unwrap_or(0).max(0);
            if rate_limit == 0 {
                Some(RateLimitRestriction::Unlimited)
            } else {
                Some(RateLimitRestriction::Limited(rate_limit))
            }
        }
        _ => None,
    }
}

/// Intersect two `PATCH`-style list policies: an unset side imposes nothing, and
/// two set sides keep only what both allow.
pub fn intersect_list_policies(
    left: Option<Vec<String>>,
    right: Option<Vec<String>>,
) -> Option<Vec<String>> {
    match (left, right) {
        (None, None) => None,
        (Some(values), None) | (None, Some(values)) => Some(values),
        (Some(left_values), Some(right_values)) => {
            let right_values = right_values
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>();
            Some(
                left_values
                    .into_iter()
                    .filter(|value| right_values.contains(value))
                    .collect(),
            )
        }
    }
}

/// Narrow two rate limits: the tighter finite limit wins over "unlimited".
pub fn intersect_rate_limit_policies(
    left: Option<RateLimitRestriction>,
    right: Option<RateLimitRestriction>,
) -> Option<RateLimitRestriction> {
    match (left, right) {
        (None, None) => None,
        (Some(value), None) | (None, Some(value)) => Some(value),
        (Some(RateLimitRestriction::Unlimited), Some(RateLimitRestriction::Unlimited)) => {
            Some(RateLimitRestriction::Unlimited)
        }
        (Some(RateLimitRestriction::Limited(value)), Some(RateLimitRestriction::Unlimited))
        | (Some(RateLimitRestriction::Unlimited), Some(RateLimitRestriction::Limited(value))) => {
            Some(RateLimitRestriction::Limited(value))
        }
        (Some(RateLimitRestriction::Limited(left)), Some(RateLimitRestriction::Limited(right))) => {
            Some(RateLimitRestriction::Limited(left.min(right)))
        }
    }
}

/// Widen two rate limits: used when several groups contribute to one user.
pub fn union_rate_limit_policies(
    left: Option<RateLimitRestriction>,
    right: Option<RateLimitRestriction>,
) -> Option<RateLimitRestriction> {
    match (left, right) {
        (None, None) => None,
        (Some(value), None) | (None, Some(value)) => Some(value),
        (Some(RateLimitRestriction::Unlimited), _) | (_, Some(RateLimitRestriction::Unlimited)) => {
            Some(RateLimitRestriction::Unlimited)
        }
        (Some(RateLimitRestriction::Limited(left)), Some(RateLimitRestriction::Limited(right))) => {
            Some(RateLimitRestriction::Limited(left.max(right)))
        }
    }
}

/// Render the policy back into the stored integer shape (`0` = unlimited).
pub fn rate_limit_policy_value(policy: Option<RateLimitRestriction>) -> Option<i32> {
    match policy {
        None => None,
        Some(RateLimitRestriction::Unlimited) => Some(0),
        Some(RateLimitRestriction::Limited(value)) => Some(value),
    }
}
