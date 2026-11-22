//! Strongly typed unix timestamps.
//!
//! **An instant is a value of [`UnixSecs`], or [`DateTime<Utc>`]. A raw `u64` in
//! a timestamp position is a bug**, even when a field name such as
//! `created_at_unix_ms` claims a unit. Field names are documentation that
//! nothing enforces; these two types are the enforcement.
//!
//! PostgreSQL's `EXTRACT(EPOCH FROM ts)` returns seconds, so a projection
//! written `EXTRACT(EPOCH FROM created_at)::bigint AS created_at_unix_ms`
//! stores seconds under a name that promises millis.
//! No blanket `From<u64>`, no implicit unit conversion, no `Sub` between two
//! instants, no `Default`, no `as i64`.

use std::fmt;
use std::ops::Add;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use serde::{Deserialize, Serialize};

/// Rendered by `Display` when the stored value cannot be represented as a
/// `DateTime<Utc>`.
/// Printing the raw integer would be indistinguishable from a real timestamp of that
/// magnitude. Callers that need the number use `get()`.
const INVALID_DISPLAY: &str = "<invalid unix time>";

/// An instant counted in whole seconds since the unix epoch.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnixSecs(u64);

impl UnixSecs {
    /// Wraps a count of seconds since the epoch.
    pub const fn new(unix_secs: u64) -> Self {
        Self(unix_secs)
    }

    /// Wraps a count of seconds since the epoch.
    /// Alias of [`UnixSecs::new`] for call sites taking over a raw stored integer, so
    /// "this number really is seconds" is visible where it is claimed.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Seconds since the epoch.
    ///
    /// The only way out of the type: the unit is visible on the binding, not
    /// inferred from the field name it was stored in.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Render as RFC 3339 UTC with second precision, e.g. `2023-11-14T22:13:20Z`.
    ///
    /// `None` when the value is outside the range `DateTime<Utc>` can represent,
    /// so a caller can omit the field instead of printing a sentinel.
    pub fn to_rfc3339(self) -> Option<String> {
        Some(
            self.try_to_datetime()?
                .to_rfc3339_opts(SecondsFormat::Secs, true),
        )
    }

    /// Convert to a calendar instant, or `None` when out of range.
    ///
    /// `i64::try_from` instead of `as i64`: that cast wraps `u64::MAX` to `-1`
    /// and would silently answer 1969.
    pub fn try_to_datetime(self) -> Option<DateTime<Utc>> {
        let unix_secs = i64::try_from(self.0).ok()?;
        DateTime::<Utc>::from_timestamp(unix_secs, 0)
    }

    /// Adds whole seconds, saturating at [`u64::MAX`].
    pub const fn saturating_add(self, delta_secs: u64) -> Self {
        Self(self.0.saturating_add(delta_secs))
    }

    /// Whole seconds elapsed from `other` to `self`, saturating at zero.
    ///
    /// Returns a scalar, not an instant: a duration must not be usable as a
    /// timestamp.
    pub const fn saturating_sub(self, other: Self) -> u64 {
        self.0.saturating_sub(other.0)
    }
}

impl Add<u64> for UnixSecs {
    type Output = Self;

    // Saturating rather than wrapping: an `Add` that panics in debug and
    // produces 1970 in release is the failure mode this module replaces.
    fn add(self, delta_secs: u64) -> Self {
        self.saturating_add(delta_secs)
    }
}

impl fmt::Display for UnixSecs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.try_to_datetime() {
            Some(datetime) => f.write_str(&datetime.to_rfc3339_opts(SecondsFormat::Secs, true)),
            None => f.write_str(INVALID_DISPLAY),
        }
    }
}

/// Render an instant as RFC 3339 in UTC with the `Z` suffix. This is the only
/// sanctioned boundary formatter: RFC 3339 § 5.1 guarantees string sorting only
/// when every producer spells the suffix the same way. `SecondsFormat::AutoSi`
/// keeps the fractional precision the value has instead of forcing a width.
pub fn rfc3339_utc(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

/// [`rfc3339_utc`] for an optional instant; `None` stays `None` so a caller can
/// omit the field rather than print a sentinel.
pub fn rfc3339_utc_opt(value: Option<DateTime<Utc>>) -> Option<String> {
    value.map(rfc3339_utc)
}

/// Render an instant as RFC 3339 **keeping its own UTC offset**. Use this only for a
/// calendar label in a caller-requested zone: a bucket end in `Asia/Shanghai` must
/// stay `2024-04-01T00:00:00+08:00`, while `Z` would move the date back a day.
/// Everything else uses [`rfc3339_utc`]; the zone stays generic.
pub fn rfc3339_with_offset<Tz>(value: DateTime<Tz>) -> String
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    value.to_rfc3339_opts(SecondsFormat::AutoSi, false)
}

// ---------------------------------------------------------------------------
// Clock readers
// ---------------------------------------------------------------------------
//
// The readers below are deliberately thin: no caching, no monotonic guard, no
// rounding and no remembered state, because a caller that needs any of those
// must own and inject the value. The `u64` they return is the edge of the type
// system: once a reading enters a struct field, a database column or a log
// field, it belongs in [`UnixSecs`], which names its unit. They exist so the
// two-line `SystemTime::now().duration_since(UNIX_EPOCH)` dance is written once.

/// Wall-clock time now, as whole seconds since the unix epoch.
pub fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// 把注入型整秒 `now` 折算成瞬时（`timestamptz` 列）。
///
/// 必须传入同一个 `now_unix_secs`，不得另取一次 `Utc::now()`：窗口边界由该值
/// 算出，记录时间若来自另一次读数，就会落在自己所属窗口之外。
pub fn instant_from_unix_secs(unix_secs: u64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(i64::try_from(unix_secs).unwrap_or(i64::MAX), 0)
        .unwrap_or(chrono::DateTime::<chrono::Utc>::MAX_UTC)
}

/// Like [`instant_from_unix_secs`], but falls back to the wall clock when the
/// injected value is outside `DateTime`'s range.
///
/// Use this only for timestamps that are defaults or display values. A value
/// that is about to be persisted must use [`UnixSecs::try_to_datetime`] and
/// reject the out-of-range case instead of inventing "now".
pub fn instant_from_unix_secs_or_now(unix_secs: u64) -> chrono::DateTime<chrono::Utc> {
    i64::try_from(unix_secs)
        .ok()
        .and_then(|secs| chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0))
        .unwrap_or_else(chrono::Utc::now)
}

/// Wall-clock time now, as whole milliseconds since the unix epoch.
pub fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::{rfc3339_utc, rfc3339_utc_opt, rfc3339_with_offset, UnixSecs};
    use chrono::{DateTime, TimeZone, Utc};

    /// A whole second, 2023-11-14T22:13:20Z, paired with a millis sibling that
    /// carries a non-zero sub-second part.
    const SAMPLE_SECS: u64 = 1_700_000_000;

    /// The one shape every timestamp string this service emits must have:
    /// `^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z$`
    /// Hand-rolled instead of a regex so a failure can name the byte that broke shape.
    fn assert_golden_rfc3339(value: &str) {
        let bytes = value.as_bytes();
        let fail = |why: String| -> ! {
            panic!("`{value}` is not the golden RFC 3339 shape: {why}");
        };

        if bytes.len() < 20 {
            fail(format!("only {} bytes, need at least 20", bytes.len()));
        }
        for offset in [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18] {
            if !bytes[offset].is_ascii_digit() {
                fail(format!("byte {offset} is not a digit"));
            }
        }
        for (offset, expected) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')] {
            if bytes[offset] != expected {
                fail(format!(
                    "byte {offset} is `{}`, expected `{}`",
                    bytes[offset] as char, expected as char
                ));
            }
        }

        // Either an immediate `Z`, or `.` + at least one digit + `Z`.
        let tail = &bytes[19..];
        match tail {
            [b'Z'] => {}
            [b'.', fraction @ .., b'Z'] => {
                if fraction.is_empty() || !fraction.iter().all(u8::is_ascii_digit) {
                    fail("the fractional part is empty or not all digits".to_string());
                }
            }
            _ => fail(
                "must end with `Z`, or `.<digits>Z` (no `+00:00`, no lowercase `z`, no missing suffix)"
                    .to_string(),
            ),
        }
    }

    /// Every instant a consumer might realistically hold, from the epoch to the
    /// last second of a year, at second through nanosecond precision.
    fn golden_samples() -> Vec<DateTime<Utc>> {
        let utc = Utc;
        vec![
            // The epoch is a valid instant, not a sentinel.
            utc.timestamp_opt(0, 0).unwrap(),
            // A whole second: no fractional part may be invented.
            utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            // Millisecond, microsecond and nanosecond precision.
            utc.timestamp_opt(1_700_000_000, 123_000_000).unwrap(),
            utc.timestamp_opt(1_700_000_000, 123_456_000).unwrap(),
            utc.timestamp_opt(1_700_000_000, 123_456_789).unwrap(),
            // Last second of 2024, so the year/month/day boundaries are exercised.
            utc.timestamp_opt(1_735_689_599, 999_999_999).unwrap(),
        ]
    }

    #[test]
    fn golden_shape_holds_for_the_z_renderers() {
        // Protects: the single output contract. Every sanctioned UTC renderer
        // produces exactly one shape, so two producers can never spell the same
        // instant differently and break string comparison or sorting.
        for sample in golden_samples() {
            assert_golden_rfc3339(&rfc3339_utc(sample));
            let optional = rfc3339_utc_opt(Some(sample)).expect("Some stays Some");
            assert_golden_rfc3339(&optional);
        }
        assert_eq!(rfc3339_utc_opt(None), None);
    }

    #[test]
    fn golden_shape_rejects_what_the_renderers_used_to_emit() {
        // Protects the *validator* itself: a shape check that accepts everything
        // would let the old spellings back in silently.
        for bad in [
            // chrono's plain `to_rfc3339()` spelling for UTC.
            "2023-11-14T22:13:20+00:00",
            // Lowercase designator (RFC 3339 allows it, we do not: it sorts
            // differently).
            "2023-11-14T22:13:20z",
            // `Display`-style space separator.
            "2023-11-14 22:13:20Z",
            // Empty fractional part.
            "2023-11-14T22:13:20.Z",
            // Missing suffix entirely (a naive local time).
            "2023-11-14T22:13:20",
            // Truncated.
            "2023-11-14T22:13:2Z",
        ] {
            let outcome = std::panic::catch_unwind(|| assert_golden_rfc3339(bad));
            assert!(outcome.is_err(), "`{bad}` should have been rejected");
        }
    }

    #[test]
    fn offset_renderer_keeps_its_offset_and_is_the_only_exception() {
        // Protects: `rfc3339_with_offset` exists for calendar labels in a
        // caller-requested zone, so it must NOT be forced to `Z` — and the
        // golden shape must therefore stay scoped to the two `Z` renderers.
        let shanghai = chrono::FixedOffset::east_opt(8 * 3600).expect("+08:00 is valid");
        let value = shanghai
            .with_ymd_and_hms(2024, 4, 1, 0, 0, 0)
            .single()
            .expect("2024-04-01T00:00:00+08:00 is valid");
        let rendered = rfc3339_with_offset(value);

        assert_eq!(rendered, "2024-04-01T00:00:00+08:00");
        assert!(!rendered.ends_with('Z'));
        assert!(
            rendered.ends_with("+08:00"),
            "the offset is the whole reason this renderer exists: {rendered}"
        );

        // And the same instant through the `Z` renderer moves the calendar date
        // back a day in UTC — which is exactly why the offset form is kept.
        let as_utc = rfc3339_utc(value.with_timezone(&Utc));
        assert_eq!(as_utc, "2024-03-31T16:00:00Z");
        assert_golden_rfc3339(&as_utc);
    }

    #[test]
    fn display_secs_is_rfc3339_utc_without_subseconds() {
        // Protects: the seconds rendering keeps the `Z` suffix and never
        // invents a fractional part.
        assert_eq!(
            UnixSecs::new(SAMPLE_SECS).to_string(),
            "2023-11-14T22:13:20Z"
        );
    }

    #[test]
    fn out_of_range_secs_is_none_and_does_not_wrap() {
        // Protects: `u64::MAX` seconds is out of range, reports `None`, and
        // renders the invalid marker instead of panicking.
        let value = UnixSecs::new(u64::MAX);
        assert!(value.try_to_datetime().is_none());
        assert_eq!(value.to_string(), "<invalid unix time>");
    }

    #[test]
    fn out_of_range_secs_does_not_render_1969() {
        // Protects: the removed `as i64` behaviour. `u64::MAX as i64 == -1`,
        // which formats as 1969-12-31T23:59:59Z; the type must never reproduce
        // that wrap.
        let rendered = UnixSecs::new(u64::MAX).to_string();
        assert_ne!(rendered, "1969-12-31T23:59:59Z");
        assert!(
            !rendered.contains("1969"),
            "wrapped to pre-epoch: {rendered}"
        );
    }

    #[test]
    fn far_future_in_range_display_does_not_panic() {
        // Protects: a value chrono can represent but a four-digit RFC 3339 year
        // cannot must still format (chrono emits an explicit year sign) instead
        // of unwinding inside `Display`.
        let value = UnixSecs::new(300_000_000_000);
        assert!(value.try_to_datetime().is_some());
        let rendered = value.to_string();
        assert!(!rendered.is_empty());
        assert_ne!(rendered, "<invalid unix time>");
    }
}
